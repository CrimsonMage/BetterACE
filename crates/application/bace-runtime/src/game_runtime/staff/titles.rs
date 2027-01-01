//! ACE AddTitle sends an update and transient notice only for a newly earned
//! title. Keep a bounded cursor so addalltitles fits even the 4 KiB queue.
use super::*;
use crate::game_runtime::npc::reward_output::append_title;
use bace_gameplay_api::{CharacterBinding, staff::StaffTitleTicket};
use bace_replication::{EventSequencer, SessionBatch};
const PER_BATCH: usize = 16;

pub(super) struct Delivery {
    binding: CharacterBinding,
    granted: Vec<u32>,
    cursor: usize,
    next_batch: Duration,
}
impl Delivery {
    pub(super) fn new(ticket: &StaffTitleTicket) -> Self {
        Self {
            binding: CharacterBinding {
                session: ticket.context.session,
                actor: ticket.context.actor,
                account: ticket.context.account,
            },
            granted: ticket
                .after
                .iter()
                .copied()
                .filter(|id| ticket.before.binary_search(id).is_err())
                .collect(),
            cursor: 0,
            next_batch: Duration::ZERO,
        }
    }
    fn next(&mut self, events: &mut EventSequencer, bytes: usize) -> Result<SessionBatch, String> {
        let end = (self.cursor + PER_BATCH).min(self.granted.len());
        let mut steps = Vec::with_capacity((end - self.cursor) * 2);
        for &title in &self.granted[self.cursor..end] {
            append_title(title, &mut steps);
        }
        let limits = crate::game_runtime::entry::entry_limits(bytes);
        let batch = events
            .project_inventory(
                self.binding,
                &steps,
                &mut BTreeMap::new(),
                limits.objects,
                limits.batch,
            )
            .map_err(|e| format!("staff title projection: {e:?}"))?;
        self.cursor = end;
        Ok(batch)
    }
}
impl GameRuntime {
    pub(super) fn poll_staff_titles(&mut self) -> Result<bool, String> {
        let Some(delivery) = self.staff.titles.as_mut() else {
            return Ok(false);
        };
        if self.last_elapsed < delivery.next_batch {
            return Ok(false);
        }
        let binding = delivery.binding;
        let Some(replica) = self.players.replication(binding.actor).filter(|r| {
            r.binding == binding
                && self
                    .sessions
                    .get(&r.key)
                    .is_some_and(|s| !s.disconnected && !s.terminated)
        }) else {
            // The durable book is sent at next login. Never send a stale
            // command's notifications to a later incarnation of this session.
            self.staff.titles = None;
            return Ok(true);
        };
        let batch = delivery.next(&mut replica.events, self.limits.message_bytes)?;
        // Pace reliable UDP delivery across network drains, even during a fast host poll.
        delivery.next_batch = self.last_elapsed.saturating_add(Duration::from_millis(50));
        self.staff
            .output
            .push_back(NetworkCommand::SendOrderedBatch {
                key: replica.key,
                messages: batch
                    .messages
                    .into_iter()
                    .map(|m| (m.queue, m.bytes))
                    .collect(),
            });
        if delivery.cursor == delivery.granted.len() {
            self.staff.titles = None;
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn title_batches_preserve_acquisition_order_and_retry_under_pressure() {
        let ticket = StaffTitleTicket {
            context: ActionContext {
                account: bace_types::AccountId(1),
                session: bace_gameplay_api::SessionId(7),
                actor: bace_types::EntityId(1),
                sequence: 9,
            },
            operation: 1,
            before_revision: 7,
            after_revision: 8,
            title: None,
            before: vec![1, 33, 893],
            after: (1..=894).collect(),
        };
        let mut delivery = Delivery::new(&ticket);
        let mut events = EventSequencer::new(delivery.binding, 7);
        assert!(delivery.next(&mut events, 128).is_err());
        assert_eq!(delivery.cursor, 0);
        let mut titles = Vec::new();
        let mut seq = 7u32;
        while delivery.cursor < delivery.granted.len() {
            let batch = delivery.next(&mut events, 4096).unwrap();
            assert!(batch.messages.len() <= 64);
            for pair in batch.messages.chunks_exact(2) {
                for msg in pair {
                    assert_eq!(msg.queue, 9);
                    assert_eq!(&msg.bytes[8..12], &seq.to_le_bytes());
                    seq += 1;
                }
                let update = &pair[0].bytes;
                assert_eq!(&update[12..16], &0x2bu32.to_le_bytes());
                assert_eq!(&update[20..24], &0u32.to_le_bytes());
                titles.push(u32::from_le_bytes(update[16..20].try_into().unwrap()));
                assert_eq!(&pair[1].bytes[12..16], &0x2ebu32.to_le_bytes());
                assert_eq!(
                    &pair[1].bytes[18..52],
                    b"You have been granted a new title."
                );
            }
        }
        assert_eq!(
            titles,
            (2..=894)
                .filter(|x| !matches!(x, 33 | 893))
                .collect::<Vec<_>>()
        );
    }
}
