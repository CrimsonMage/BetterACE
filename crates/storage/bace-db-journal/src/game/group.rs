//! Disjoint routine replacements share one durable frame. The journal
//! handles the full or compact encoding after per-owner validation.
use super::{Changes, Error, GameHandle, Transaction};
use bace_persistence::{OwnedSaveBatch, SaveAck};
use std::collections::HashSet;

pub const MAX_ROUTINE_GROUP: usize = 16;
const GROUP_BYTES: usize = 1 << 20;
const GROUP_PARTICIPANTS: usize = 1024;

/// Longest eligible prefix in deadline order. Oversize requests still use
/// the original single-batch path. Include clean ancestors in overlap checks.
pub fn routine_prefix<'a>(batches: impl Iterator<Item = &'a OwnedSaveBatch>) -> usize {
    let mut participants = HashSet::new();
    let mut bytes = 0;
    let mut count = 0;
    for batch in batches.take(MAX_ROUTINE_GROUP) {
        if batch.participants.is_empty()
            || batch.participants.len() > GROUP_PARTICIPANTS - participants.len()
            || batch.snapshots.is_empty()
            || batch.snapshots.len() > batch.participants.len()
            || batch.leases.len() > batch.participants.len()
            || batch.item_identities.len() > batch.participants.len()
            || batch
                .participants
                .iter()
                .any(|id| !participants.insert(*id))
        {
            break;
        }
        for snapshot in &batch.snapshots {
            if snapshot.bytes.len() > GROUP_BYTES - bytes {
                return count;
            }
            bytes += snapshot.bytes.len();
        }
        count += 1;
    }
    count
}

type Outcomes = Vec<Result<Vec<SaveAck>, Error>>;

impl GameHandle {
    /// The outer error applies to every member. Only definitive per-owner
    /// validation failures can be returned alongside successful saves.
    pub async fn save_routine_group(
        &self,
        batches: Vec<OwnedSaveBatch>,
    ) -> Result<Outcomes, Error> {
        self.call(move |tx| tx.routine_group(&batches)).await
    }
}

impl Transaction<'_> {
    pub(super) fn routine_group(&mut self, batches: &[OwnedSaveBatch]) -> Result<Outcomes, Error> {
        if batches.is_empty()
            || batches.len() > self.routine_limit
            || routine_prefix(batches.iter()) != batches.len()
            || !self.changes.is_empty()
            || self.pending != 0
        {
            return Err(Error::Invalid("routine group bounds or overlap"));
        }
        self.stage(|tx| {
            let mut results = Vec::with_capacity(batches.len());
            for batch in batches {
                // Guards prohibit creation and require all snapshot IDs in
                // participants. Each private stage sees the same committed
                // base. Never merge a partial batch, even on its last row.
                let mut owner = Transaction {
                    state: tx.state,
                    changes: Changes::new(),
                    pending: 0,
                    routine_limit: tx.routine_limit,
                };
                match owner.save_owned_batch(batch) {
                    Ok(acks) => {
                        if owner.pending != 0
                            || owner.changes.len() != acks.len()
                            || acks
                                .iter()
                                .any(|a| !owner.changes.contains_key(&super::Key::Row(a.object_id)))
                        {
                            return Err(Error::Invalid("non-replacement routine save"));
                        }
                        tx.changes.extend(owner.changes);
                        results.push(Ok(acks));
                    }
                    Err(
                        e @ (Error::Conflict(_) | Error::OwnershipConflict | Error::Invalid(_)),
                    ) => results.push(Err(e)),
                    Err(e) => return Err(e),
                }
            }
            Ok(results)
        })
    }
}
