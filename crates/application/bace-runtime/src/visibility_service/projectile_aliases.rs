//! Exposure outlives PVS, Delete admission, teleport and roster return. Only
//! final session retirement and drained work let the old client stop naming it.
use super::*;
use bace_db_sqlite::{ProjectileLease, RetiredProjectile};
use bace_types::ObjectGuid;
use std::time::Duration;

// ACE GuidManager estimates 10M dynamic requests/day. Three hours at that
// rate would be 1.25M retirements if every request were a projectile. Grow
// on demand and bound both the number of aliases and extra audience storage.
const MAX_QUARANTINED: usize = 2_097_152;
const MAX_EXPOSURES: usize = 4_194_304;
const RECHECK_LIMIT: usize = 256;

#[derive(Default)]
enum Audience {
    #[default]
    Empty,
    One(u64),
    Many(Vec<u64>),
    // Under pressure wait for every generation through this point.
    Through(u64),
}

impl Audience {
    fn links(&self) -> usize {
        match self {
            Self::Many(peers) => peers.len(),
            _ => 0,
        }
    }

    fn exposed(&mut self, generation: u64, links: &mut usize) {
        match self {
            Self::Empty => *self = Self::One(generation),
            Self::One(first) if *first == generation => {}
            Self::One(first) if *links + 2 <= MAX_EXPOSURES => {
                *self = Self::Many(vec![*first, generation]);
                *links += 2;
            }
            Self::One(first) | Self::Through(first) => {
                *self = Self::Through((*first).max(generation))
            }
            Self::Many(peers) if peers.contains(&generation) => {}
            Self::Many(peers) if *links < MAX_EXPOSURES && peers.len() < 4096 => {
                peers.push(generation);
                *links += 1;
            }
            Self::Many(peers) => {
                *links -= peers.len();
                *self = Self::Through(peers.iter().copied().fold(generation, u64::max));
            }
        }
    }

    fn held(&self, pending: &BTreeSet<u64>) -> bool {
        match self {
            Self::Empty => false,
            Self::One(peer) => pending.contains(peer),
            Self::Many(peers) => peers.iter().any(|g| pending.contains(g)),
            Self::Through(max) => pending.first().is_some_and(|g| g <= max),
        }
    }
}

struct Issued {
    lease: ProjectileLease,
    guid: Option<ObjectGuid>,
    audience: Audience,
}

struct Quarantined {
    lease: RetiredProjectile,
    audience: Audience,
    barrier: u64,
}

#[derive(Default)]
pub(super) struct ProjectileAliases {
    issued: BTreeMap<EntityId, Issued>,
    waiting: VecDeque<Quarantined>,
    blocked: VecDeque<Quarantined>,
    links: usize,
    pinned: u64,
    reissued: u64,
}

impl VisibilityService {
    pub(crate) fn projectile_refill_room(&self, count: u16) -> bool {
        // At most one physical and one spell job can overlap. Reserve space
        // for the other lane before either advances SQLite's high-water mark.
        self.aliases.issued.len() + usize::from(count) + 64 <= self.limits.objects
    }

    pub(crate) fn projectile_quarantine_len(&self) -> usize {
        self.aliases.waiting.len() + self.aliases.blocked.len()
    }

    pub(crate) fn projectile_pinned(&self) -> u64 {
        self.aliases.pinned
    }

    pub(crate) fn projectile_reissued(&self) -> u64 {
        self.aliases.reissued
    }

    pub(crate) fn issue_projectiles(
        &mut self,
        leases: Vec<ProjectileLease>,
    ) -> Result<Vec<EntityId>, String> {
        if leases.is_empty()
            || leases.len() > 64
            || self.aliases.issued.len() + leases.len() > self.limits.objects
            || leases.windows(2).any(|w| w[0].alias() >= w[1].alias())
            || leases.iter().any(|l| {
                self.aliases.issued.contains_key(&l.alias())
                    || self.objects.contains_key(&l.alias())
            })
        {
            return Err("projectile lease capacity or conflict".into());
        }
        let mut ids = Vec::with_capacity(leases.len());
        for lease in leases {
            let id = lease.alias();
            if lease.instance() != 0 {
                self.aliases.reissued += 1;
            }
            ids.push(id);
            self.aliases.issued.insert(
                id,
                Issued {
                    lease,
                    guid: None,
                    audience: Audience::default(),
                },
            );
        }
        Ok(ids)
    }

    pub(crate) fn projectile_instance(&self, id: EntityId) -> Result<u16, String> {
        self.aliases
            .issued
            .get(&id)
            .map(|s| s.lease.instance())
            .ok_or_else(|| "unleased projectile appearance".into())
    }

    /// Called before any Create, including an exact retry. The old instance
    /// cannot be staged again even during the interval before the next launch.
    pub(crate) fn begin_projectile(
        &mut self,
        id: EntityId,
        guid: ObjectGuid,
    ) -> Result<u16, String> {
        let shot = self
            .aliases
            .issued
            .get_mut(&id)
            .ok_or("missing projectile lease")?;
        if !shot.lease.accepts(guid) || shot.guid.is_some_and(|current| current != guid) {
            return Err("stale projectile lease".into());
        }
        shot.guid = Some(guid);
        Ok(shot.lease.instance())
    }

    pub(super) fn record_exposures(&mut self, key: SessionKey, sent: &BTreeMap<EntityId, Sent>) {
        for id in sent.keys() {
            if let Some(shot) = self.aliases.issued.get_mut(id) {
                shot.audience
                    .exposed(key.generation, &mut self.aliases.links);
            }
        }
    }

    // A rejected ammunition reservation never received a world incarnation.
    // Keep the SQLite claim exclusive until a later execution epoch.
    pub(crate) fn abandon_projectile(&mut self, id: EntityId) -> Result<(), String> {
        if self
            .aliases
            .issued
            .get(&id)
            .is_some_and(|s| s.guid.is_some())
        {
            return Err("cannot abandon a live projectile".into());
        }
        if let Some(shot) = self.aliases.issued.remove(&id) {
            self.aliases.links -= shot.audience.links();
        }
        Ok(())
    }

    pub(crate) fn retire_projectile(
        &mut self,
        id: EntityId,
        guid: ObjectGuid,
        tick: u64,
        now: Duration,
    ) -> Result<(), String> {
        if self.aliases.issued.get(&id).and_then(|s| s.guid) != Some(guid)
            || self
                .objects
                .get(&id)
                .is_none_or(|o| o.blueprint.incarnation != guid.0)
        {
            return Err("stale projectile retirement".into());
        }
        self.retire_object(id, tick)
            .map_err(|e| format!("projectile retirement retained: {e:?}"))?;
        let pool = &mut self.aliases;
        let shot = pool.issued.remove(&id).expect("validated lease");
        if pool.waiting.len() + pool.blocked.len() < MAX_QUARANTINED
            && let Some(lease) = shot.lease.retire(guid, now)
        {
            pool.waiting.push_back(Quarantined {
                lease,
                audience: shot.audience,
                barrier: self.next,
            });
        } else {
            // No wrap. Overflow stays pinned in SQLite until a future epoch.
            pool.pinned += 1;
            pool.links -= shot.audience.links();
        }
        Ok(())
    }

    pub(crate) fn reusable_projectiles(
        &mut self,
        now: Duration,
        limit: usize,
        generations: impl Iterator<Item = u64>,
    ) -> Vec<RetiredProjectile> {
        let pool = &mut self.aliases;
        if pool.blocked.is_empty() && !pool.waiting.front().is_some_and(|s| s.lease.mature(now)) {
            return vec![];
        }
        let pending: BTreeSet<_> = generations
            .chain(self.retired_admissions.values().map(|k| k.generation))
            .chain(self.observers.keys().map(|k| k.generation))
            .collect();
        // Every pre-removal PVS/view request must finish or be cancelled
        // before its observer can pass this FIFO retirement. Submitted deletes
        // also have an exposure witness until their exact generation drains.
        let oldest = self
            .observers
            .values()
            .filter_map(|o| o.retirements.front().map(|r| r.barrier))
            .min();
        let mut ready = Vec::new();
        let mut retries = pool.blocked.len().min(RECHECK_LIMIT / 2);
        for _ in 0..RECHECK_LIMIT {
            if ready.len() == limit {
                break;
            }
            let row = if retries > 0 {
                retries -= 1;
                pool.blocked.pop_front().expect("bounded retries")
            } else if pool.waiting.front().is_some_and(|s| s.lease.mature(now)) {
                pool.waiting.pop_front().expect("mature")
            } else {
                break;
            };
            if oldest.is_some_and(|seq| seq <= row.barrier) || row.audience.held(&pending) {
                pool.blocked.push_back(row);
            } else {
                pool.links -= row.audience.links();
                ready.push(row.lease);
            }
        }
        ready
    }
}

#[cfg(test)]
mod tests;
