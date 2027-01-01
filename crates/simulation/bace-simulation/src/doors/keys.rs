//! Keep the admitted door and lock stable across the exact inventory receipt.
use super::*;
use bace_interactions::LockState;

impl Doors {
    pub(crate) fn lock_state(&self, door: EntityId) -> Option<LockState<'_>> {
        let entry = self.entries.get(&door)?;
        Some(LockState {
            code: entry.prepared.lock_code.as_deref(),
            open: entry.authority.requested_open() || !entry.authority.is_closed(),
            locked: entry.authority.locked(),
        })
    }

    pub(crate) fn key_in_range(&self, world: &World, actor: EntityId, target: EntityId) -> bool {
        self.entries.get(&target).is_some_and(|entry| {
            matches!(
                world.door_use_geometry(actor, target, entry.prepared.use_radius),
                Ok((true, true))
            )
        })
    }

    pub(crate) fn reserve_unlock(&mut self, target: EntityId, operation: u64) -> bool {
        let Some(entry) = self.entries.get_mut(&target) else {
            return false;
        };
        if entry.unlock.is_some()
            || entry.animation.is_some()
            || !entry.authority.locked()
            || !entry.authority.is_closed()
            || entry.authority.requested_open()
        {
            return false;
        }
        entry.unlock = Some(operation);
        true
    }

    pub(crate) fn holds_unlock(&self, target: EntityId, operation: u64) -> bool {
        self.entries
            .get(&target)
            .is_some_and(|entry| entry.unlock == Some(operation))
    }

    pub(crate) fn finish_unlock(&mut self, target: EntityId, operation: u64, committed: bool) {
        let entry = self
            .entries
            .get_mut(&target)
            .filter(|e| e.unlock == Some(operation))
            .expect("validated door unlock hold");
        if committed {
            // Projection belongs to the committed ticket. A later automatic
            // relock is emitted independently by Doors::step.
            entry.authority.set_locked(false);
        }
        entry.unlock = None;
    }
}
