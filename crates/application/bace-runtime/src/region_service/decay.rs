//! The region cache contains at most 4096 frozen world sources. Walk a bounded
//! slice in ID order. An overdue but busy tree cannot starve its neighbors.
use super::*;
use crate::game_inventory::{FrozenInventoryItem, ground};
use bace_storage_codec::ItemPlacementV2;
use std::ops::Bound::{Excluded, Unbounded};

impl RegionService {
    pub(crate) fn due_ground(&self, cursor: &mut u32, now: u64) -> Option<(EntityId, u64, u64)> {
        if self.source_publication_pending() {
            return None;
        }
        let mut entries = self.sources.range((Excluded(*cursor), Unbounded));
        for _ in 0..128 {
            let Some((&id, source)) = entries.next() else {
                *cursor = 0;
                break;
            };
            *cursor = id;
            let row = &source.item;
            if source.corpse.is_some()
                || row.persisted_version <= 0
                || row.construction.is_some()
                || !matches!(row.placement, Some(ItemPlacementV2::World(_)))
            {
                continue;
            }
            if let Some(due) = ground::deadline(id, &row.entity.state)
                && due <= now
            {
                return Some((EntityId(id), row.entity.mutation_revision, due));
            }
        }
        None
    }

    pub(crate) fn ground_retirement_sources(
        &self,
        ticket: &bace_simulation::InventoryTicket,
        due: u64,
    ) -> Result<Vec<FrozenInventoryItem>, String> {
        use bace_inventory::ItemPlace;
        let root = ticket.actor;
        let changes = &ticket.proposal.changes;
        if changes.is_empty() || changes.len() > 1024 || !changes.iter().any(|c| c.after.id == root)
        {
            return Err("invalid ground expiry participants".into());
        }
        let mut sources = Vec::with_capacity(changes.len());
        for change in changes {
            let before = change
                .before
                .as_ref()
                .ok_or("missing ground expiry baseline")?;
            let id = before.id;
            let row = &self
                .sources
                .get(&id.0)
                .ok_or("ground expiry source absent")?
                .item;
            if change.after.id != id
                || change.after.place != ItemPlace::Removed
                || row.persisted_version <= 0
                || row.corpse.is_some()
                || row.construction.is_some()
                || row.entity.mutation_revision != before.revision
                || before.revision.checked_add(1) != Some(change.after.revision)
                || (before.place == ItemPlace::World) != (id == root)
                || id == root && ground::deadline(id.0, &row.entity.state) != Some(due)
            {
                return Err("stale ground expiry source".into());
            }
            sources.push(row.clone());
        }
        Ok(sources)
    }
}
