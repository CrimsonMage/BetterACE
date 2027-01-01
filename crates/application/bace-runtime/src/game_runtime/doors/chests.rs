//! ACE 47edade3 Container.SendInventory sends the ViewContents tree before
//! the child descriptions, using the same sequence owners as dwelling storage.
use super::*;
use bace_gameplay_api::CharacterBinding;
impl GameRuntime {
    pub(super) fn publish_chest_view(
        &mut self,
        key: SessionKey,
        binding: CharacterBinding,
        id: EntityId,
        open: bool,
        close_only: bool,
    ) -> Result<(), String> {
        let panel = if open {
            if self.world.is_none() {
                return Ok(());
            }
            if self.doors.panel.is_none() {
                let panel = Panel::capture(self, id)?;
                let assets = self.bootstrap.assets.clone();
                self.doors.panel = Some(Box::pin(panel.prepare(assets)));
            }
            let job = self
                .doors
                .panel
                .as_mut()
                .expect("retained chest preparation");
            let Poll::Ready(result) = job.as_mut().poll(&mut Context::from_waker(Waker::noop()))
            else {
                return Ok(());
            };
            self.doors.panel = None;
            Some(result?)
        } else {
            None
        };
        let replica = self
            .players
            .replication(binding.actor)
            .ok_or("missing chest viewer")?;
        let mut events =
            bace_replication::EventSequencer::new(binding, replica.events.next_sequence());
        let mut properties = replica.properties.proposal_copy();
        let mut items = replica
            .item_properties
            .iter()
            .map(|(&id, v)| (id, v.proposal_copy()))
            .collect();
        let batch = ContainerOutput {
            activation_talk: self
                .world
                .as_ref()
                .and_then(|world| world.regions.appraisal_source(id))
                .and_then(emotes::activation_talk),
            id,
            close_only,
            binding,
            open: Some(open),
            panel: panel.as_ref(),
        }
        .render(
            &mut events,
            &mut properties,
            &mut items,
            self.character_assets.as_ref().map(|a| a.char_gen()),
            self.limits.message_bytes,
        )?;
        replica.events = events;
        replica.properties = properties;
        replica.item_properties = items;
        self.network_output
            .push_back(NetworkCommand::SendOrderedBatch {
                key,
                messages: batch
                    .messages
                    .into_iter()
                    .map(|m| (m.queue, m.bytes))
                    .collect(),
            });
        self.doors.outcome = None;
        Ok(())
    }
}

// ACE 47edade3 QuestManager.HandleSolveError, TimeSpanExtensions.GetFriendlyString.
pub(super) fn remaining_message(seconds: u32) -> String {
    let parts = [
        (seconds / 86400, "d"),
        (seconds / 3600 % 24, "h"),
        (seconds / 60 % 60, "m"),
        (seconds % 60, "s"),
    ];
    let time = parts
        .into_iter()
        .filter(|(n, _)| *n != 0)
        .map(|(n, suffix)| format!("{n}{suffix}"))
        .collect::<Vec<_>>()
        .join(" ");
    format!("You may complete this quest again in {time}.")
}

pub(super) fn quest_feedback<'a>(
    steps: &mut Vec<bace_replication::InventoryProjection<'a>>,
    remaining: Option<&'a str>,
) {
    use bace_replication::InventoryProjection as P;
    let broadcast = |text| P::System {
        text,
        chat_type: bace_wire::ChatMessageType::Broadcast as u32,
    };
    let error = if let Some(remaining) = remaining {
        steps.push(broadcast("You have solved this quest too recently!"));
        steps.push(broadcast(remaining));
        0x043e
    } else {
        steps.push(broadcast("You have solved this quest too many times!"));
        0x043f
    };
    steps.push(P::Event(bace_wire::InventoryEvent::SaveFailed {
        item_id: 0,
        error,
    }));
}
