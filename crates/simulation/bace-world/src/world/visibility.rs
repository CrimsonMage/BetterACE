//! Pinned ACE ObjectMaint PVS rules. Spatial indexes retain identities/cells only;
//! all distances read the single accepted actor/projectile owner at query time.
use super::*;
use bace_gameplay_api::visibility::VisibilityCandidate;
use std::{collections::BTreeSet, sync::Arc};
const MAX_ENTITIES: usize = 65536;
const MAX_CELLS: usize = 65536;
const MAX_REFERENCES: usize = 1_048_576;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreparedCellVisibility {
    pub cell: CellId,
    pub seen_outside: bool,
    pub visible_cells: Arc<[CellId]>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum VisibilityError {
    #[error("visibility geometry metadata is missing")]
    MissingCell,
    #[error("invalid visibility geometry metadata")]
    InvalidMetadata,
    #[error("visibility capacity exceeded")]
    Capacity,
    #[error("visibility observer is missing")]
    MissingActor,
    #[error("accepted visibility position is invalid")]
    InvalidPosition,
}
// Share only the sorted union of cell buckets between nearby observers.
// Keep at most 128 KiB of IDs, preserving storage across invalidations.
const CACHE_KEYS: usize = 16;
const CACHE_IDS: usize = 32768;
#[derive(Default)]
struct MembershipCache {
    keys: Vec<(CellId, std::ops::Range<usize>)>,
    ids: Vec<EntityId>,
}
impl MembershipCache {
    fn clear(&mut self) {
        self.keys.clear();
        self.ids.clear();
    }
    fn remember(&mut self, key: CellId, ids: &[EntityId]) {
        if ids.len() > CACHE_IDS {
            return;
        }
        if self.keys.len() == CACHE_KEYS || self.ids.len() + ids.len() > CACHE_IDS {
            self.clear();
        }
        let start = self.ids.len();
        if start + ids.len() > self.ids.capacity() {
            let capacity = (start + ids.len()).next_power_of_two();
            self.ids.reserve_exact(capacity - start);
        }
        self.ids.extend_from_slice(ids);
        self.keys.push((key, start..self.ids.len()));
    }
}
pub(super) struct VisibilityState {
    membership: MembershipCache,
    cells: BTreeMap<CellId, PreparedCellVisibility>,
    by_cell: BTreeMap<CellId, BTreeSet<EntityId>>,
    by_entity: BTreeMap<EntityId, CellId>,
    scratch: Vec<EntityId>,
    targets: Vec<Target>,
    dirty: bool,
}
impl Default for VisibilityState {
    fn default() -> Self {
        Self {
            membership: MembershipCache::default(),
            cells: BTreeMap::new(),
            by_cell: BTreeMap::new(),
            by_entity: BTreeMap::new(),
            scratch: Vec::new(),
            targets: Vec::new(),
            dirty: true,
        }
    }
}
impl VisibilityState {
    pub(super) fn invalidate(&mut self) {
        self.membership.clear();
        self.dirty = true;
    }
    pub(super) fn track(&mut self, id: EntityId, cell: CellId) {
        if self.by_entity.get(&id) == Some(&cell) {
            return;
        }
        self.membership.clear();
        if let Some(old) = self.by_entity.insert(id, cell)
            && let Some(bucket) = self.by_cell.get_mut(&old)
        {
            bucket.remove(&id);
            if bucket.is_empty() {
                self.by_cell.remove(&old);
            }
        }
        self.by_cell.entry(cell).or_default().insert(id);
    }
    pub(super) fn untrack(&mut self, id: EntityId) {
        self.membership.clear();
        if let Some(old) = self.by_entity.remove(&id)
            && let Some(bucket) = self.by_cell.get_mut(&old)
        {
            bucket.remove(&id);
            if bucket.is_empty() {
                self.by_cell.remove(&old);
            }
        }
    }
    fn refresh(
        &mut self,
        actors: &BTreeMap<EntityId, Actor>,
        projectiles: &BTreeMap<EntityId, OwnedProjectile>,
    ) -> Result<(), VisibilityError> {
        if !self.dirty {
            return Ok(());
        }
        if actors.len().saturating_add(projectiles.len()) > MAX_ENTITIES {
            return Err(VisibilityError::Capacity);
        }
        self.scratch.clear();
        self.scratch.extend(
            self.by_entity
                .keys()
                .copied()
                .filter(|id| !actors.contains_key(id) && !projectiles.contains_key(id)),
        );
        while let Some(id) = self.scratch.pop() {
            self.untrack(id);
        }
        for (&id, actor) in actors {
            self.track(id, actor.cell);
        }
        for (&id, projectile) in projectiles {
            self.track(id, projectile.cell);
        }
        self.dirty = false;
        Ok(())
    }
    fn collect_members(
        &self,
        cell: CellId,
        scratch: &mut Vec<EntityId>,
    ) -> Result<(), VisibilityError> {
        let mut append = |ids: &BTreeSet<EntityId>| -> Result<(), VisibilityError> {
            if scratch.len().saturating_add(ids.len()) > MAX_ENTITIES * 2 {
                return Err(VisibilityError::Capacity);
            }
            scratch.extend(ids.iter().copied());
            Ok(())
        };
        if let Some(metadata) = self.cells.get(&cell) {
            if let Some(ids) = self.by_cell.get(&cell) {
                append(ids)?;
            }
            for visible in metadata.visible_cells.iter().filter(|c| **c != cell) {
                if !self.cells.contains_key(visible) {
                    return Err(VisibilityError::MissingCell);
                }
                if let Some(ids) = self.by_cell.get(visible) {
                    append(ids)?;
                }
            }
        }
        if self.outside(cell)? {
            // BTree ranges skip all non-neighbor landblocks; membership
            // retains only IDs, and accepted positions are read below.
            let x = (cell.0 >> 24) as i32;
            let y = ((cell.0 >> 16) & 255) as i32;
            for nx in (x - 1).max(0)..=(x + 1).min(255) {
                for ny in (y - 1).max(0)..=(y + 1).min(255) {
                    let start = CellId(((nx as u32) << 24) | ((ny as u32) << 16));
                    let end = CellId(start.0 | 0xffff);
                    for (target_cell, ids) in self.by_cell.range(start..=end) {
                        if self.outside(*target_cell)? {
                            append(ids)?;
                        }
                    }
                }
            }
        }
        scratch.sort_unstable();
        scratch.dedup();
        Ok(())
    }
    fn outside(&self, cell: CellId) -> Result<bool, VisibilityError> {
        if outdoor(cell) {
            Ok(true)
        } else {
            self.cells
                .get(&cell)
                .map(|v| v.seen_outside)
                .ok_or(VisibilityError::MissingCell)
        }
    }
}
fn outdoor(cell: CellId) -> bool {
    (1..=64).contains(&(cell.0 & 0xffff))
}
fn indoor(cell: CellId) -> bool {
    (0x100..=0xfffd).contains(&(cell.0 & 0xffff))
}
fn adjacent(a: CellId, b: CellId) -> bool {
    let ax = (a.0 >> 24) as i32;
    let ay = ((a.0 >> 16) & 255) as i32;
    let bx = (b.0 >> 24) as i32;
    let by = ((b.0 >> 16) & 255) as i32;
    (ax - bx).abs() <= 1 && (ay - by).abs() <= 1
}
/// Exact scalar ACE Position.Distance2DSquared operation order. Height is ignored.
pub fn visibility_distance_squared(
    a: CellId,
    p: Vec3,
    b: CellId,
    q: Vec3,
) -> Result<f32, VisibilityError> {
    if !p.is_finite() || !q.is_finite() {
        return Err(VisibilityError::InvalidPosition);
    }
    let (dx, dy) = if a.0 >> 16 == b.0 >> 16 {
        (p.x - q.x, p.y - q.y)
    } else {
        (
            (((a.0 >> 24) as i32 - (b.0 >> 24) as i32) * 192) as f32 + p.x - q.x,
            ((((a.0 >> 16) & 255) as i32 - ((b.0 >> 16) & 255) as i32) * 192) as f32 + p.y - q.y,
        )
    };
    let value = dx * dx + dy * dy;
    if value.is_finite() {
        Ok(value)
    } else {
        Err(VisibilityError::InvalidPosition)
    }
}
impl World {
    pub fn validate_cell_visibility(
        &self,
        rows: &[PreparedCellVisibility],
    ) -> Result<(), VisibilityError> {
        if rows.len() > MAX_CELLS {
            return Err(VisibilityError::Capacity);
        }
        let mut ids = BTreeSet::new();
        let mut refs = self
            .visibility
            .cells
            .values()
            .map(|c| c.visible_cells.len())
            .sum::<usize>();
        let mut additions = 0;
        for row in rows {
            if !indoor(row.cell)
                || !ids.insert(row.cell)
                || row.visible_cells.len() > 4096
                || row.visible_cells.windows(2).any(|p| p[0] >= p[1])
                || row
                    .visible_cells
                    .iter()
                    .any(|c| !indoor(*c) || c.0 >> 16 != row.cell.0 >> 16)
            {
                return Err(VisibilityError::InvalidMetadata);
            }
            if let Some(old) = self.visibility.cells.get(&row.cell) {
                refs -= old.visible_cells.len();
            } else {
                additions += 1;
            }
            refs = refs
                .checked_add(row.visible_cells.len())
                .ok_or(VisibilityError::Capacity)?;
            if refs > MAX_REFERENCES {
                return Err(VisibilityError::Capacity);
            }
        }
        if refs > MAX_REFERENCES
            || self.visibility.cells.len().saturating_add(additions) > MAX_CELLS
        {
            return Err(VisibilityError::Capacity);
        }
        if rows
            .iter()
            .flat_map(|r| r.visible_cells.iter())
            .any(|cell| !ids.contains(cell) && !self.visibility.cells.contains_key(cell))
        {
            return Err(VisibilityError::MissingCell);
        }
        Ok(())
    }
    pub fn install_cell_visibility(
        &mut self,
        rows: Vec<PreparedCellVisibility>,
    ) -> Result<(), VisibilityError> {
        self.validate_cell_visibility(&rows)?;
        for row in rows {
            self.visibility.cells.insert(row.cell, row);
        }
        self.visibility.invalidate();
        Ok(())
    }
    pub fn remove_visibility_region(&mut self, landblock: u16) {
        self.visibility
            .cells
            .retain(|cell, _| cell.0 >> 16 != u32::from(landblock));
        self.visibility.invalidate();
    }
    pub fn cell_visibility(&self, cell: CellId) -> Option<&PreparedCellVisibility> {
        self.visibility.cells.get(&cell)
    }
    /// A pass exclusively borrows the world. Only consecutive reads can
    /// share the same accepted positions and entry decisions. Dropping the
    /// pass before another command prevents same-tick movement going stale.
    pub fn visibility_pass<'a>(
        &'a mut self,
        entered: &'a dyn Fn(EntityId) -> bool,
    ) -> VisibilityPass<'a> {
        let targets = std::mem::take(&mut self.visibility.targets);
        VisibilityPass {
            world: self,
            entered,
            key: None,
            targets,
        }
    }

    /// Caller supplies reusable output storage. Errors clear it and do not alter
    /// per-observer knowledge or authorize any partial create/remove publication.
    pub fn visibility_candidates(
        &mut self,
        observer: EntityId,
        output: &mut Vec<VisibilityCandidate>,
        limit: usize,
    ) -> Result<(), VisibilityError> {
        output.clear();
        let (cell, state) = self.visibility_observer(observer, limit)?;
        if self.is_in_portal_transit(observer) {
            return Ok(());
        }
        let mut view = View {
            observer,
            cell,
            position: state.position(),
            output,
            limit,
            count: 0,
        };
        let result = self.visit_targets(cell, |_, target| view.push(target));
        if result.is_err() {
            output.clear();
        }
        result
    }

    fn visibility_observer(
        &mut self,
        observer: EntityId,
        limit: usize,
    ) -> Result<(CellId, AcceptedState), VisibilityError> {
        if !(1..=MAX_ENTITIES).contains(&limit) {
            return Err(VisibilityError::Capacity);
        }
        self.visibility.refresh(&self.actors, &self.projectiles)?;
        let actor = self
            .actors
            .get(&observer)
            .ok_or(VisibilityError::MissingActor)?;
        if !outdoor(actor.cell) && !self.visibility.cells.contains_key(&actor.cell) {
            return Err(VisibilityError::MissingCell);
        }
        Ok((actor.cell, actor.body.accepted()))
    }

    fn visit_targets(
        &mut self,
        cell: CellId,
        mut visit: impl FnMut(&World, Target) -> Result<(), VisibilityError>,
    ) -> Result<(), VisibilityError> {
        let mut scratch = std::mem::take(&mut self.visibility.scratch);
        scratch.clear();
        let result = (|| {
            let key = membership_key(cell);
            let membership = &self.visibility.membership;
            let members = if let Some((_, range)) = membership.keys.iter().find(|(k, _)| *k == key)
            {
                &membership.ids[range.clone()]
            } else {
                self.visibility.collect_members(cell, &mut scratch)?;
                self.visibility.membership.remember(key, &scratch);
                scratch.as_slice()
            };
            for &id in members {
                if self.is_in_portal_transit(id) {
                    continue;
                }
                let (target_cell, position) = if let Some(actor) = self.actors.get(&id) {
                    (actor.cell, actor.body.accepted().position())
                } else if let Some(p) = self.projectiles.get(&id) {
                    (p.cell, p.body.position())
                } else {
                    return Err(VisibilityError::MissingActor);
                };
                if self
                    .dormant_landblocks
                    .contains(&((target_cell.0 >> 16) as u16))
                {
                    continue;
                }
                visit(
                    self,
                    Target {
                        id,
                        cell: target_cell,
                        position,
                        visible: true,
                    },
                )?;
            }
            Ok(())
        })();
        scratch.clear();
        self.visibility.scratch = scratch;
        result
    }
    /// Pure source-cell predicate used by tests and bounded policy consumers.
    pub fn cells_share_visibility(
        &self,
        observer: CellId,
        target: CellId,
    ) -> Result<bool, VisibilityError> {
        if outdoor(observer) {
            return Ok(adjacent(observer, target) && self.visibility.outside(target)?);
        }
        let row = self
            .visibility
            .cells
            .get(&observer)
            .ok_or(VisibilityError::MissingCell)?;
        Ok(observer == target
            || row.visible_cells.binary_search(&target).is_ok()
            || row.seen_outside && adjacent(observer, target) && self.visibility.outside(target)?)
    }
}

mod launches;

// Outdoor membership depends on the landblock. An indoor cell has its
// own authored visible-cell list even if it can also see outside.
fn membership_key(cell: CellId) -> CellId {
    if outdoor(cell) {
        CellId((cell.0 & 0xffff0000) | 1)
    } else {
        cell
    }
}

#[derive(Clone, Copy)]
struct Target {
    id: EntityId,
    cell: CellId,
    position: Vec3,
    visible: bool,
}

struct View<'a> {
    observer: EntityId,
    cell: CellId,
    position: Vec3,
    output: &'a mut Vec<VisibilityCandidate>,
    limit: usize,
    count: usize,
}

impl View<'_> {
    fn push(&mut self, target: Target) -> Result<(), VisibilityError> {
        if target.id == self.observer {
            return Ok(());
        }
        // Capacity and position validation precede the player-entry filter.
        if self.count == self.limit {
            return Err(VisibilityError::Capacity);
        }
        self.count += 1;
        let distance_squared =
            visibility_distance_squared(self.cell, self.position, target.cell, target.position)?;
        if target.visible {
            self.output.push(VisibilityCandidate {
                entity: target.id,
                distance_squared,
            });
        }
        Ok(())
    }
}

const PASS_TARGETS: usize = 4096;
/// Read-only visibility queries sharing one immutable player-entry predicate.
/// Only the last queried membership is retained. Larger sets stream directly.
pub struct VisibilityPass<'a> {
    world: &'a mut World,
    entered: &'a dyn Fn(EntityId) -> bool,
    key: Option<CellId>,
    targets: Vec<Target>,
}

impl VisibilityPass<'_> {
    pub fn candidates(
        &mut self,
        observer: EntityId,
        output: &mut Vec<VisibilityCandidate>,
        limit: usize,
    ) -> Result<u16, VisibilityError> {
        output.clear();
        let (cell, state) = self.world.visibility_observer(observer, limit)?;
        if self.world.is_in_portal_transit(observer) {
            return Ok(state.epoch());
        }
        let mut view = View {
            observer,
            cell,
            position: state.position(),
            output,
            limit,
            count: 0,
        };
        let key = membership_key(cell);
        let result = if self.key == Some(key) {
            self.targets
                .iter()
                .try_for_each(|&target| view.push(target))
        } else {
            self.key = None;
            self.targets.clear();
            let mut fits = true;
            let result = self.world.visit_targets(cell, |world, mut target| {
                target.visible = !world
                    .combatant(target.id)
                    .is_some_and(|c| c.profile().player)
                    || (self.entered)(target.id);
                if self.targets.len() < PASS_TARGETS {
                    self.targets.push(target);
                } else {
                    fits = false;
                }
                view.push(target)
            });
            if fits && result.is_ok() {
                self.key = Some(key);
            }
            result
        };
        if result.is_err() {
            output.clear();
        }
        result.map(|()| state.epoch())
    }
}

impl Drop for VisibilityPass<'_> {
    fn drop(&mut self) {
        self.targets.clear();
        self.world.visibility.targets = std::mem::take(&mut self.targets);
    }
}
