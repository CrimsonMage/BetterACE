//! A server-initiated unwield can retire its source without a packet move.
//! Ordinary player moves must continue to conserve every stack.
use super::*;
use bace_simulation::InventoryOperation;

/// Accept exactly one full-stack tombstone, preserving every other field.
/// The owner still validates the complete resulting gear and pack roster.
pub(super) fn retirement(operation: &InventoryOperation) -> Option<(EntityId, u64)> {
    let actor = operation.binding.actor;
    let InventoryRequest::Move {
        item, container, ..
    } = operation.request
    else {
        return None;
    };
    let proposal = &operation.ticket.proposal;
    let [change] = proposal.changes.as_slice() else {
        return None;
    };
    let before = change.before.as_ref()?;
    if container != actor
        || operation.ticket.actor != actor
        || operation.equipment.is_none()
        || operation.storage_fence.is_some()
        || proposal.requires_pickup_motion
        || before.id != item
        || before.is_container
        || before.stack == 0
        || !matches!(before.place, ItemPlace::Contained { container, equipped, .. }
            if container == actor && equipped != 0)
        || !proposal.participants.contains(&(item, before.revision))
        || !proposal.participants.iter().any(|(id, _)| *id == actor)
    {
        return None;
    }
    let mut retired = before.clone();
    retired.place = ItemPlace::Removed;
    retired.stack = 0;
    retired.revision = before.revision.checked_add(1)?;
    (change.after == retired).then_some((item, before.revision))
}

impl EquipmentRuntime {
    pub(in crate::game_runtime::inventory) fn accepts_expiry(
        &self,
        operation: &InventoryOperation,
    ) -> Option<bool> {
        let (revision, lifespan, unix) = self.expiry?;
        Some(
            self.context.sequence == 0
                && self.request == operation.request
                && lifespan.spent(unix)
                && retirement(operation) == Some((item_id(self.request), revision)),
        )
    }

    pub(in crate::game_runtime::inventory) fn expiry_notice(
        &self,
        completion: &InventoryCompletion,
    ) -> Option<String> {
        if !completion.committed || self.accepts_expiry(&completion.work.operation) != Some(true) {
            return None;
        }
        let item = item_id(self.request);
        let source = self
            .evidence
            .as_ref()?
            .items
            .iter()
            .find(|row| row.entity.object_id == item.0)?;
        let name = source
            .entity
            .state
            .properties
            .strings
            .iter()
            .find(|p| p.id == 1 && p.value.len() <= 1024)
            .map_or("item", |p| p.value.as_str());
        Some(format!(
            "Its lifespan finished, your {name} crumbles to dust."
        ))
    }
}
