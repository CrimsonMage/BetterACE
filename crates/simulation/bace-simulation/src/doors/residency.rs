//! Door timers are transient; immutable outputs drain before owner eviction.
use super::*;
impl Doors {
    pub(crate) fn can_retire_region(&self, block: u16) -> bool {
        let in_region = |id| {
            self.entries
                .get(&id)
                .is_some_and(|entry| entry.prepared.collider.cell.0 >> 16 == u32::from(block))
                || self
                    .switches
                    .get(&id)
                    .is_some_and(|entry| entry.prepared.cell.0 >> 16 == u32::from(block))
        };
        !self
            .entries
            .values()
            .any(|e| e.unlock.is_some() && e.prepared.collider.cell.0 >> 16 == u32::from(block))
            && !self.approaches.values().any(|use_| in_region(use_.door))
            && !self.events.iter().any(|event| in_region(event.door))
    }
    pub(crate) fn retire_region(&mut self, block: u16) -> Result<(), DoorRejection> {
        if !self.can_retire_region(block) {
            return Err(DoorRejection::InvalidState);
        }
        self.entries
            .retain(|_, entry| entry.prepared.collider.cell.0 >> 16 != u32::from(block));
        self.switches
            .retain(|_, entry| entry.prepared.cell.0 >> 16 != u32::from(block));
        Ok(())
    }
}
