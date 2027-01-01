//! Initial item acceptance and scheduled Give continuation commit atomically.
//! This is its own durable stage; later rewards are independent source stages.
#[cfg(test)]
mod tests;
use super::{NpcCheckpointBinding, freeze_checkpoint, stage::stage_id};
use crate::{
    game_inventory::{InventoryFreezeError, InventoryFreezeInput, freeze_inventory},
    saves::{SaveFailure, SaveHandle, SaveSubmitError, SaveTicket, WriteOutcome},
};
use bace_persistence::{
    NpcStageOperation, NpcWorkflowUpdate, OperationOutcome, OwnershipState, SaveAck,
};
use bace_simulation::{InventoryReceipt, NpcHandInTicket};
pub struct NpcHandInStageInput<'a> {
    pub binding: NpcCheckpointBinding,
    pub world_epoch: u64,
    pub ticket: &'a NpcHandInTicket,
    pub inventory: InventoryFreezeInput<'a>,
}
pub struct PendingNpcHandIn {
    operation: NpcStageOperation,
    ticket: NpcHandInTicket,
    receiver: Option<SaveTicket>,
    uncertain: bool,
    terminal: bool,
}
#[derive(Debug)]
pub enum NpcHandInResolution {
    Committed {
        ticket: NpcHandInTicket,
        receipt: InventoryReceipt,
        acknowledgments: Vec<SaveAck>,
    },
    Rejected {
        ticket: NpcHandInTicket,
        failure: SaveFailure,
    },
    Uncertain(String),
}
impl PendingNpcHandIn {
    pub(crate) fn attach_source_inventory(
        &mut self,
        source: &super::FrozenNpcSourceInventory,
    ) -> Result<(), bace_storage_codec::SaveCodecError> {
        if self.receiver.is_some() || self.terminal || self.uncertain {
            return Err(bace_storage_codec::SaveCodecError::Invalid(
                "NPC source join after submission",
            ));
        }
        source.attach(&mut self.operation)
    }
    pub fn operation(&self) -> &NpcStageOperation {
        &self.operation
    }
    pub fn submit(&mut self, saves: &SaveHandle) -> Result<(), SaveSubmitError> {
        if self.terminal || self.receiver.is_some() {
            return Err(SaveSubmitError::Invalid);
        }
        self.receiver = Some(saves.try_npc_stage(&self.operation)?);
        Ok(())
    }
    pub fn poll(&mut self) -> Option<NpcHandInResolution> {
        let report = match self.receiver.as_mut()?.try_recv() {
            Ok(report) => report,
            Err(tokio::sync::oneshot::error::TryRecvError::Empty) => return None,
            Err(tokio::sync::oneshot::error::TryRecvError::Closed) => {
                self.receiver = None;
                self.uncertain = true;
                return Some(NpcHandInResolution::Uncertain(
                    "NPC hand-in reply closed".into(),
                ));
            }
        };
        self.receiver = None;
        let mut expected: Vec<_> = self
            .operation
            .inventory
            .snapshots
            .iter()
            .map(|s| SaveAck {
                object_id: s.object_id,
                mutation_revision: s.mutation_revision,
                persisted_version: s.expected_version + 1,
            })
            .collect();
        expected.sort_by_key(|a| a.object_id);
        let acknowledgments = match report.result {
            Ok(WriteOutcome::Valuable(OperationOutcome::AlreadyCommitted)) => expected,
            Ok(WriteOutcome::Valuable(OperationOutcome::Committed(mut actual))) => {
                actual.sort_by_key(|a| a.object_id);
                if actual != expected {
                    self.uncertain = true;
                    return Some(NpcHandInResolution::Uncertain(
                        "NPC hand-in receipt mismatch".into(),
                    ));
                }
                actual
            }
            Err(
                failure @ SaveFailure::Storage {
                    uncertain: false, ..
                },
            ) if !self.uncertain => {
                self.terminal = true;
                return Some(NpcHandInResolution::Rejected {
                    ticket: self.ticket.clone(),
                    failure,
                });
            }
            Err(failure) => {
                self.uncertain = true;
                return Some(NpcHandInResolution::Uncertain(failure.to_string()));
            }
            Ok(_) => {
                self.uncertain = true;
                return Some(NpcHandInResolution::Uncertain(
                    "unexpected NPC hand-in receipt".into(),
                ));
            }
        };
        self.terminal = true;
        Some(NpcHandInResolution::Committed {
            ticket: self.ticket.clone(),
            receipt: InventoryReceipt {
                operation: self.ticket.inventory.operation,
                revisions: self
                    .ticket
                    .inventory
                    .proposal
                    .changes
                    .iter()
                    .map(|c| (c.after.id, c.after.revision))
                    .collect(),
            },
            acknowledgments,
        })
    }
}
pub(crate) fn handin_attunement(entity: &bace_storage_codec::EntitySaveV1) -> (u64, i32) {
    let level = entity
        .state
        .properties
        .ints
        .iter()
        .find(|property| property.id == 114)
        .map_or(0, |property| property.value);
    (entity.mutation_revision, level)
}

/// Resolve the actor's saved graph both at admission and again under the
/// inventory hold. The simulation independently checks its live graph.
pub(crate) fn handin_contents<'a>(
    root: u32,
    rows: impl Iterator<
        Item = (
            &'a bace_storage_codec::EntitySaveV1,
            &'a bace_storage_codec::ItemPlacementV2,
        ),
    >,
) -> Result<Vec<(bace_types::EntityId, u64, i32)>, InventoryFreezeError> {
    use bace_storage_codec::ItemPlacementV2;
    use std::collections::BTreeMap;
    let mut children = BTreeMap::<_, Vec<_>>::new();
    for (entity, place) in rows {
        if let ItemPlacementV2::Contained { container, .. } = place {
            children.entry(*container).or_default().push(entity);
        }
    }
    let mut contents = BTreeMap::new();
    let mut pending = vec![(root, 0)];
    while let Some((parent, depth)) = pending.pop() {
        let Some(items) = children.remove(&parent) else {
            continue;
        };
        for entity in items {
            // Stage participant limit includes the actor, NPC, and bag.
            if depth >= 64 || contents.len() >= 1021 {
                return Err(InventoryFreezeError::Capacity);
            }
            let id = entity.object_id;
            if id == root || contents.insert(id, handin_attunement(entity)).is_some() {
                return Err(InventoryFreezeError::Identity);
            }
            pending.push((id, depth + 1));
        }
    }
    Ok(contents
        .into_iter()
        .map(|(id, (revision, level))| (bace_types::EntityId(id), revision, level))
        .collect())
}

fn validate_contents(
    ticket: &NpcHandInTicket,
    items: &[crate::game_inventory::FrozenInventoryItem],
) -> Result<(), InventoryFreezeError> {
    use bace_inventory::ItemPlace;
    let request = &ticket.request;
    let contents = handin_contents(
        request.item.0,
        items
            .iter()
            .filter_map(|saved| Some((&saved.entity, saved.placement.as_ref()?))),
    )?;
    let proposal = &ticket.inventory.proposal;
    if request.contents.as_ref() != contents
        || contents
            .iter()
            .any(|&(id, revision, _)| !proposal.participants.contains(&(id, revision)))
    {
        return Err(InventoryFreezeError::Identity);
    }
    if ticket.accepted_count == 0 {
        return Ok(());
    }
    // Shifted siblings can be in this proposal but must never be consumed.
    let mut consumed = 0;
    for change in &proposal.changes {
        let before = change
            .before
            .as_ref()
            .ok_or(InventoryFreezeError::Identity)?;
        if before.id != change.after.id {
            return Err(InventoryFreezeError::Identity);
        }
        if before.id == request.item && contents.is_empty() {
            continue;
        }
        if before.id == request.item
            || contents
                .binary_search_by_key(&before.id, |row| row.0)
                .is_ok()
        {
            if change.after.place != ItemPlace::Removed
                || change.after.stack != 0
                || before.stack == 0
            {
                return Err(InventoryFreezeError::Identity);
            }
            consumed += 1;
        } else if change.after.place == ItemPlace::Removed || before.stack != change.after.stack {
            return Err(InventoryFreezeError::Identity);
        }
    }
    if !contents.is_empty() && consumed != contents.len() + 1 {
        return Err(InventoryFreezeError::Identity);
    }
    Ok(())
}

pub fn freeze_handin_stage(
    input: NpcHandInStageInput<'_>,
) -> Result<PendingNpcHandIn, InventoryFreezeError> {
    let ticket = input.ticket;
    validate_contents(ticket, input.inventory.items)?;
    let source = input
        .inventory
        .items
        .iter()
        .find(|saved| saved.entity.object_id == ticket.request.item.0)
        .ok_or(InventoryFreezeError::Identity)?;
    if ticket.request.item_attunement != Some(handin_attunement(&source.entity))
        || input.binding.invocation != ticket.request.event
        || input.binding.source != ticket.request.source.0
        || input.world_epoch == 0
        || input.world_epoch > i64::MAX as u64
        || ticket.inventory.operation == 0
        || !matches!(ticket.category, 1 | 6)
        || (ticket.accepted_count == 0
            && (ticket.category != 1 || !ticket.inventory.proposal.changes.is_empty()))
        || !ticket
            .inventory
            .proposal
            .participants
            .contains(&(ticket.request.item, source.entity.mutation_revision))
        || ticket.accepted_count > ticket.request.count
        || ticket.inventory.actor != ticket.request.context.actor
        || input.inventory.proposal != &ticket.inventory.proposal
        || (ticket.accepted_count > 0
            && !ticket.inventory.proposal.changes.iter().any(|c| {
                c.after.id == ticket.request.item
                    && c.before.as_ref().is_some_and(|before| {
                        before.stack.checked_sub(c.after.stack) == Some(ticket.accepted_count)
                    })
            }))
        || ticket
            .inventory
            .proposal
            .changes
            .iter()
            .any(|c| c.before.is_none())
        || !ticket.checkpoint.pending.is_empty()
        || !ticket.checkpoint.vm.pending.is_empty()
        || !ticket.checkpoint.vm.detached.is_empty()
        || ticket.checkpoint.vm.work.len() > 1
        || ticket.checkpoint.active_operation != ticket.request.operation
        || ticket.checkpoint.vm.work.first().is_some_and(|row| {
            row.context.source != ticket.request.source
                || row.context.target != Some(ticket.request.context.actor)
        })
        || !input.inventory.leases.iter().any(|l| {
            l.character_id == ticket.request.context.actor.0
                && l.state == OwnershipState::Online
                && l.epoch > 0
        })
    {
        return Err(InventoryFreezeError::Identity);
    }
    let checkpoint = freeze_checkpoint(input.binding, 0, ticket.checkpoint.clone())?;
    let operation_id = stage_id(input.binding, 0);
    let mut inventory = freeze_inventory(InventoryFreezeInput {
        operation_id: &operation_id,
        ..input.inventory
    })?;
    inventory.participants.push(ticket.request.source.0);
    inventory.participants.sort_unstable();
    inventory.participants.dedup();
    if inventory.participants.len() > 1024 {
        return Err(InventoryFreezeError::Capacity);
    }
    Ok(PendingNpcHandIn {
        operation: NpcStageOperation {
            inventory,
            workflow: NpcWorkflowUpdate {
                invocation: input.binding.invocation,
                world_epoch: input.world_epoch,
                expected_version: 0,
                checkpoint: checkpoint.encode()?,
            },
        },
        ticket: ticket.clone(),
        receiver: None,
        uncertain: false,
        terminal: false,
    })
}
