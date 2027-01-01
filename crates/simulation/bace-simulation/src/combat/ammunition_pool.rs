//! Atomic admission of allocator-owned projectile identity batches.
use super::*;
impl Combat {
    pub(crate) fn available_missile_ids(&self) -> usize {
        self.missile_ids.len()
    }
    pub(crate) fn preflight_missile_ids(
        &self,
        ids: &[EntityId],
        world: &World,
    ) -> Result<(), CombatRejection> {
        if ids.len() > self.capacity.saturating_sub(self.missile_ids.len()) {
            return Err(CombatRejection::Capacity);
        }
        if ids.windows(2).any(|p| p[0] >= p[1])
            || ids.iter().any(|id| {
                id.0 == 0 || world.contains_identity(*id) || self.reserves_projectile(*id)
            })
        {
            return Err(CombatRejection::InvalidRequest);
        }
        Ok(())
    }
}

/// Consume the unique operation removed from Combat's map. A windup has
/// never entered a launch queue, valuable ammunition operation, world, or
/// client projection. Submission is irreversible, even on definite rejection.
/// A concurrent refill can exhaust local capacity. In that case the ID stays
/// spent in SQLite, as it does on restart. No global release is attempted.
pub(super) fn return_windup(
    ids: &mut VecDeque<EntityId>,
    capacity: usize,
    state: missile::MissileAttackState,
) {
    if !state.submitted && !state.launched && ids.len() < capacity {
        ids.push_back(EntityId(state.proposal.projectile));
    }
}
