//! Live state for physically admitted chest roots. Pinned ACE Chest.cs
//! SetEphemeralValues and Unlock set a closed chest's lock independently of
//! opening the container. Only a matching, committed key operation unlocks it.
use super::*;
mod access;
use bace_interactions::LockState;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(crate) struct Chests {
    roots: BTreeMap<EntityId, Chest>,
    draining: BTreeSet<u16>,
    // Only active chests require work each tick. Allocation is reused.
    active: BTreeSet<EntityId>,
    scratch: Vec<EntityId>,
}

struct Chest {
    block: u16,
    prepared: crate::PreparedChest,
    operation: Option<u64>,
    unlocked_by: Option<(EntityId, u64)>,
    viewer: Option<ActionContext>,
    reset_at: Option<u64>,
    close_pending: bool,
}

impl Chests {
    pub(super) fn validate(&self, region: &crate::PreparedGeneratorRegion) -> bool {
        region.roots.iter().all(|root| {
            let Some(chest) = &root.chest else {
                return true;
            };
            !self.roots.contains_key(&root.entity)
                && !self.draining.contains(&region.landblock)
                && root.entity.0 != 0
                && root.location.cell >> 16 == u32::from(region.landblock)
                && !root.authored_static
                && root.creature.is_none()
                && root.portal.is_none()
                && root.loadout.is_none()
                && (0.0..=192.0).contains(&chest.use_radius)
                && chest
                    .code
                    .as_ref()
                    .is_none_or(|s| s.len() <= 256 && !s.contains('\0'))
                && region.containers.iter().any(|c| {
                    c.id == root.entity
                        && !c.open
                        && c.root_owner.is_none()
                        && c.generation == region.epoch
                })
        })
    }

    pub(super) fn adopt(&mut self, region: &crate::PreparedGeneratorRegion) {
        for root in &region.roots {
            if let Some(prepared) = &root.chest {
                self.roots.insert(
                    root.entity,
                    Chest {
                        block: region.landblock,
                        prepared: prepared.clone(),
                        operation: None,
                        unlocked_by: None,
                        viewer: None,
                        reset_at: None,
                        close_pending: false,
                    },
                );
            }
        }
    }

    pub(crate) fn lock_state(&self, target: EntityId) -> Option<LockState<'_>> {
        let entry = self.roots.get(&target)?;
        Some(LockState {
            code: entry.prepared.code.as_deref(),
            locked: entry.prepared.locked && entry.unlocked_by.is_none(),
            open: entry.viewer.is_some(),
        })
    }

    pub(crate) fn in_range(&self, world: &World, actor: EntityId, target: EntityId) -> bool {
        let Some(entry) = self.roots.get(&target) else {
            return false;
        };
        if actor == target
            || self.draining.contains(&entry.block)
            || world.actor_region_dormant(target)
            || world.actor_region_dormant(actor)
            || world.is_in_portal_transit(actor)
            || world.is_in_portal_transit(target)
        {
            return false;
        }
        let (Ok((cell, state)), Ok((other, _))) =
            (world.actor_state(actor), world.actor_state(target))
        else {
            return false;
        };
        let Ok((to, _)) = world.actor_in_frame(target, cell) else {
            return false;
        };
        if other.0 >> 16 != u32::from(entry.block)
            || (cell != other && world.cells_share_visibility(cell, other) != Ok(true))
        {
            return false;
        }
        let shape = |id| world.body(id).ok()?.collision_shape();
        let (Some(a), Some(b)) = (shape(actor), shape(target)) else {
            return false;
        };
        let from = state.position();
        let distance = (to - from).length_squared().sqrt();
        let radius = |s: &bace_physics::CollisionShape| {
            s.nominal_radius().unwrap_or_else(|| s.horizontal_radius())
        };
        let mid = |height| bace_geometry::Vec3::new(0., 0., height * 0.5);
        distance - radius(a) - radius(b) <= entry.prepared.use_radius + f32::EPSILON
            && matches!(
                world.segment_clear(
                    cell,
                    from + mid(a.height()),
                    to + mid(b.height()),
                    Some(target.0)
                ),
                Ok(true)
            )
    }

    pub(crate) fn reserve_unlock(&mut self, target: EntityId, operation: u64) -> bool {
        let Some(entry) = self.roots.get_mut(&target) else {
            return false;
        };
        if operation == 0
            || self.draining.contains(&entry.block)
            || entry.operation.is_some()
            || entry.viewer.is_some()
            || entry.prepared.quest_required
            || !entry.prepared.locked
            || entry.unlocked_by.is_some()
        {
            return false;
        }
        entry.operation = Some(operation);
        true
    }

    pub(crate) fn holds_unlock(&self, target: EntityId, operation: u64) -> bool {
        self.roots
            .get(&target)
            .is_some_and(|entry| entry.operation == Some(operation))
    }

    pub(crate) fn finish_unlock(
        &mut self,
        target: EntityId,
        operation: u64,
        actor: Option<EntityId>,
        tick: u64,
    ) {
        if let Some(entry) = self.roots.get_mut(&target)
            && entry.operation == Some(operation)
        {
            entry.operation = None;
            entry.unlocked_by = actor.map(|id| (id, tick));
        }
    }

    pub(super) fn begin_drain(&mut self, block: u16) -> bool {
        self.draining.insert(block);
        !self
            .roots
            .values()
            .any(|e| e.block == block && e.operation.is_some())
    }

    pub(super) fn retire_region(&mut self, block: u16) {
        self.active
            .retain(|id| self.roots.get(id).is_some_and(|e| e.block != block));
        self.roots.retain(|_, entry| entry.block != block);
        self.draining.remove(&block);
    }
}
