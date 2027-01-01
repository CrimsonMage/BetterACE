use crate::{SaveAck, SaveSnapshot};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

pub const SAVE_INTERVAL: Duration = Duration::from_secs(5);
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum DirtyError {
    #[error("dirty-save capacity reached")]
    Capacity,
    #[error("unknown object")]
    Unknown,
    #[error("object is reserved or already in flight")]
    Busy,
    #[error("revision is stale or acknowledgment does not match the in-flight save")]
    Stale,
}
#[derive(Debug)]
struct InFlight {
    mutation_revision: u64,
    expected_version: i64,
    bytes: usize,
}
#[derive(Debug)]
struct Entry {
    snapshot: SaveSnapshot,
    in_flight: Option<InFlight>,
    reserved: bool,
    dirty: Option<(Duration, u64)>,
    after_dispatch: Option<(Duration, u64)>,
}
/// A simulation-owned bounded coordinator. Time is supplied by the caller.
/// Reservation of valuable operations is deliberately outside routine batching.
#[derive(Debug)]
pub struct DirtySaves {
    entries: BTreeMap<u32, Entry>,
    schedule: BTreeSet<(Duration, u64, u32)>,
    capacity: usize,
    byte_limit: usize,
    retained_bytes: usize,
    in_flight_bytes: usize,
    last_now: Duration,
    next_order: u64,
}
impl DirtySaves {
    pub fn new(capacity: usize) -> Self {
        Self::with_byte_limit(capacity, 64 * 1024 * 1024)
    }
    /// Independently bounds retained latest state and outstanding routine request bytes.
    pub fn with_byte_limit(capacity: usize, byte_limit: usize) -> Self {
        Self {
            entries: BTreeMap::new(),
            schedule: BTreeSet::new(),
            capacity,
            byte_limit,
            retained_bytes: 0,
            in_flight_bytes: 0,
            last_now: Duration::ZERO,
            next_order: 0,
        }
    }
    /// Seed an already durable aggregate without fabricating a save acknowledgment.
    pub fn register_clean(&mut self, snapshot: SaveSnapshot) -> Result<(), DirtyError> {
        if self.entries.contains_key(&snapshot.object_id) || snapshot.expected_version <= 0 {
            return Err(DirtyError::Stale);
        }
        let id = snapshot.object_id;
        self.mark_at(snapshot, self.last_now)?;
        let entry = self.entries.get_mut(&id).ok_or(DirtyError::Unknown)?;
        if let Some((since, order)) = entry.dirty.take() {
            self.schedule.remove(&(since, order, id));
        }
        Ok(())
    }
    /// Coalesce a newer immutable state. Caller maintains monotonic mutation revisions.
    pub fn mark(&mut self, snapshot: SaveSnapshot) -> Result<(), DirtyError> {
        self.mark_at(snapshot, self.last_now)
    }
    /// Explicit monotonic simulation time; coalescing never postpones the first unsaved deadline.
    pub fn mark_at(&mut self, snapshot: SaveSnapshot, now: Duration) -> Result<(), DirtyError> {
        self.last_now = self.last_now.max(now);
        let order = self.next_order;
        self.next_order = self.next_order.checked_add(1).ok_or(DirtyError::Stale)?;
        if snapshot.bytes.len() > 17 * 1024 * 1024 || snapshot.expected_version < 0 {
            return Err(DirtyError::Capacity);
        }
        let replaced = self
            .entries
            .get(&snapshot.object_id)
            .map_or(0, |e| e.snapshot.bytes.len());
        let projected = self
            .retained_bytes()
            .saturating_sub(replaced)
            .saturating_add(snapshot.bytes.len());
        if projected > self.byte_limit {
            return Err(DirtyError::Capacity);
        }
        let id = snapshot.object_id;
        if let Some(entry) = self.entries.get_mut(&id) {
            if entry.reserved {
                return Err(DirtyError::Busy);
            }
            if snapshot.mutation_revision <= entry.snapshot.mutation_revision {
                return Err(DirtyError::Stale);
            }
            // Only acknowledgments may change the tracked durable version.
            if snapshot.expected_version != entry.snapshot.expected_version {
                return Err(DirtyError::Stale);
            }
            if entry.dirty.is_none() {
                entry.dirty = Some((now, order));
                self.schedule.insert((now, order, id));
            }
            if entry.in_flight.is_some() && entry.after_dispatch.is_none() {
                entry.after_dispatch = Some((now, order));
            }
            entry.snapshot = snapshot;
        } else {
            if self.entries.len() >= self.capacity {
                return Err(DirtyError::Capacity);
            }
            self.entries.insert(
                id,
                Entry {
                    snapshot,
                    in_flight: None,
                    reserved: false,
                    dirty: Some((now, order)),
                    after_dispatch: None,
                },
            );
            self.schedule.insert((now, order, id));
        }
        self.retained_bytes = projected;
        Ok(())
    }
    /// Admit one immutable capture atomically, retaining first-dirty ordering.
    pub fn mark_batch_at(
        &mut self,
        mut snapshots: Vec<SaveSnapshot>,
        now: Duration,
    ) -> Result<(), DirtyError> {
        snapshots.retain(|s| {
            !self
                .entries
                .get(&s.object_id)
                .is_some_and(|e| e.snapshot == *s)
        });
        let mut ids = std::collections::BTreeSet::new();
        let mut bytes = self.retained_bytes();
        let mut fresh = 0usize;
        if self
            .next_order
            .checked_add(snapshots.len() as u64)
            .is_none()
        {
            return Err(DirtyError::Stale);
        }
        for s in &snapshots {
            if !ids.insert(s.object_id)
                || s.expected_version < 0
                || s.bytes.len() > 17 * 1024 * 1024
            {
                return Err(DirtyError::Stale);
            }
            if let Some(e) = self.entries.get(&s.object_id) {
                if e.reserved {
                    return Err(DirtyError::Busy);
                }
                if s.mutation_revision <= e.snapshot.mutation_revision
                    || s.expected_version != e.snapshot.expected_version
                {
                    return Err(DirtyError::Stale);
                }
                bytes = bytes.saturating_sub(e.snapshot.bytes.len());
            } else {
                fresh += 1;
            }
            bytes = bytes
                .checked_add(s.bytes.len())
                .ok_or(DirtyError::Capacity)?;
            if bytes > self.byte_limit {
                return Err(DirtyError::Capacity);
            }
        }
        if bytes > self.byte_limit || self.entries.len() + fresh > self.capacity {
            return Err(DirtyError::Capacity);
        }
        for s in snapshots {
            self.mark_at(s, now)?;
        }
        Ok(())
    }
    pub fn due(&mut self, now: Duration) -> Vec<SaveSnapshot> {
        self.ready_where(Some(now), |_| true)
    }
    /// Oldest-deadline first, with admission-order ties. Shutdown ignores deadlines.
    pub fn drain_ready(&mut self) -> Vec<SaveSnapshot> {
        self.ready_where(None, |_| true)
    }
    /// Apply ownership prerequisites before consuming count or byte capacity.
    /// Excluded rows keep their original age and remain eligible for a later pass.
    /// None drains without the five-second delay. The predicate must not do I/O.
    pub fn ready_where(
        &mut self,
        now: Option<Duration>,
        eligible: impl Fn(u32) -> bool,
    ) -> Vec<SaveSnapshot> {
        self.ready_by_age(now, |id, _| eligible(id))
    }

    /// Visit dirty rows in deadline order, allowing a bounded owner to
    /// select groups before cloning payloads. With no cutoff the caller can
    /// expedite a detached owner while still enforcing other rows' deadlines.
    pub fn ready_by_age(
        &mut self,
        now: Option<Duration>,
        mut eligible: impl FnMut(u32, Duration) -> bool,
    ) -> Vec<SaveSnapshot> {
        if let Some(now) = now {
            self.last_now = self.last_now.max(now);
        }
        let mut batch = Vec::new();
        for &(since, _, id) in &self.schedule {
            if batch.len() == 1024
                || now.is_some_and(|now| now < since.saturating_add(SAVE_INTERVAL))
            {
                break;
            }
            let entry = self.entries.get_mut(&id).expect("selected existing entry");
            if entry.in_flight.is_some() || entry.reserved || !eligible(id, since) {
                continue;
            }
            // Do not backfill with small/new requests while the oldest waits for byte capacity.
            if self
                .in_flight_bytes
                .saturating_add(entry.snapshot.bytes.len())
                > self.byte_limit
            {
                break;
            }
            let snapshot = entry.snapshot.clone();
            self.in_flight_bytes += snapshot.bytes.len();
            entry.in_flight = Some(InFlight {
                mutation_revision: snapshot.mutation_revision,
                expected_version: snapshot.expected_version,
                bytes: snapshot.bytes.len(),
            });
            entry.after_dispatch = None;
            batch.push(snapshot);
        }
        batch
    }
    pub fn dirty_since(&self, object_id: u32) -> Option<Duration> {
        self.entries.get(&object_id)?.dirty.map(|(since, _)| since)
    }
    pub fn acknowledge(&mut self, ack: &SaveAck) -> Result<(), DirtyError> {
        let entry = self
            .entries
            .get_mut(&ack.object_id)
            .ok_or(DirtyError::Unknown)?;
        let sent = entry.in_flight.as_ref().ok_or(DirtyError::Stale)?;
        if sent.mutation_revision != ack.mutation_revision
            || sent.expected_version.checked_add(1) != Some(ack.persisted_version)
        {
            return Err(DirtyError::Stale);
        }
        let (since, order) = entry.dirty.ok_or(DirtyError::Stale)?;
        let next = if entry.snapshot.mutation_revision != ack.mutation_revision {
            Some(entry.after_dispatch.ok_or(DirtyError::Stale)?)
        } else {
            None
        };
        self.schedule.remove(&(since, order, ack.object_id));
        if let Some((since, order)) = next {
            self.schedule.insert((since, order, ack.object_id));
        }
        entry.snapshot.expected_version = ack.persisted_version;
        entry.dirty = next;
        entry.after_dispatch = None;
        self.in_flight_bytes -= sent.bytes;
        entry.in_flight = None;
        Ok(())
    }
    /// A confirmed rollback/failure releases work for retry; ambiguous commits need resolution first.
    pub fn failed(&mut self, request: &SaveSnapshot) -> Result<(), DirtyError> {
        let entry = self
            .entries
            .get_mut(&request.object_id)
            .ok_or(DirtyError::Unknown)?;
        let sent = entry
            .in_flight
            .as_ref()
            .filter(|sent| {
                sent.mutation_revision == request.mutation_revision
                    && sent.expected_version == request.expected_version
            })
            .ok_or(DirtyError::Stale)?;
        self.in_flight_bytes -= sent.bytes;
        entry.in_flight = None;
        Ok(())
    }
    /// Atomically reserve all participants after preceding routine writes complete.
    /// Conflicting mutation remains blocked until finish_reserved or cancel_reserved.
    pub fn reserve(&mut self, ids: &[u32]) -> Result<Vec<SaveSnapshot>, DirtyError> {
        let unique: std::collections::BTreeSet<_> = ids.iter().copied().collect();
        if unique.len() != ids.len() || ids.is_empty() {
            return Err(DirtyError::Stale);
        }
        for id in ids {
            let entry = self.entries.get(id).ok_or(DirtyError::Unknown)?;
            if entry.in_flight.is_some() || entry.reserved {
                return Err(DirtyError::Busy);
            }
        }
        let mut snapshots = Vec::with_capacity(ids.len());
        for id in ids {
            let entry = self.entries.get_mut(id).ok_or(DirtyError::Unknown)?;
            entry.reserved = true;
            snapshots.push(entry.snapshot.clone());
        }
        Ok(snapshots)
    }
    /// Call only after the valuable transaction is confirmed committed. Each snapshot carries
    /// the committed database version, rather than the transaction's expected old version.
    pub fn finish_reserved(&mut self, committed: &[SaveSnapshot]) -> Result<(), DirtyError> {
        let unique: std::collections::BTreeSet<_> = committed.iter().map(|s| s.object_id).collect();
        if unique.len() != committed.len() || committed.is_empty() {
            return Err(DirtyError::Stale);
        }
        let mut projected = self.retained_bytes();
        for snapshot in committed {
            let entry = self
                .entries
                .get(&snapshot.object_id)
                .ok_or(DirtyError::Unknown)?;
            if snapshot.bytes.len() > 17 * 1024 * 1024 {
                return Err(DirtyError::Capacity);
            }
            projected = projected
                .saturating_sub(entry.snapshot.bytes.len())
                .saturating_add(snapshot.bytes.len());
            if !entry.reserved
                || snapshot.mutation_revision <= entry.snapshot.mutation_revision
                || entry.snapshot.expected_version.checked_add(1) != Some(snapshot.expected_version)
            {
                return Err(DirtyError::Stale);
            }
        }
        if projected > self.byte_limit {
            return Err(DirtyError::Capacity);
        }
        for snapshot in committed {
            let entry = self
                .entries
                .get_mut(&snapshot.object_id)
                .ok_or(DirtyError::Unknown)?;
            entry.snapshot = snapshot.clone();
            if let Some((since, order)) = entry.dirty.take() {
                self.schedule.remove(&(since, order, snapshot.object_id));
            }
            entry.after_dispatch = None;
            entry.reserved = false;
        }
        self.retained_bytes = projected;
        Ok(())
    }
    /// Confirm a hierarchy transaction, including newly acquired aggregates and
    /// retired ownership. All checks precede mutation; unchanged reserved entries
    /// retain their dirty revisions and original age.
    pub fn finish_reserved_hierarchy(
        &mut self,
        reserved: &[u32],
        changed: &[SaveSnapshot],
        acquired: &[SaveSnapshot],
        retired: &[u32],
    ) -> Result<(), DirtyError> {
        let reserved_ids: std::collections::BTreeSet<_> = reserved.iter().copied().collect();
        let retired_ids: std::collections::BTreeSet<_> = retired.iter().copied().collect();
        if reserved_ids.len() != reserved.len()
            || retired_ids.len() != retired.len()
            || !retired_ids.is_subset(&reserved_ids)
        {
            return Err(DirtyError::Stale);
        }
        for id in reserved {
            if !self
                .entries
                .get(id)
                .is_some_and(|e| e.reserved && e.in_flight.is_none())
            {
                return Err(DirtyError::Busy);
            }
        }
        let mut seen = std::collections::BTreeSet::new();
        let mut bytes = self.retained_bytes();
        for id in retired {
            bytes = bytes.saturating_sub(self.entries[id].snapshot.bytes.len());
        }
        for s in changed {
            if !reserved_ids.contains(&s.object_id) || !seen.insert(s.object_id) {
                return Err(DirtyError::Stale);
            }
            let e = &self.entries[&s.object_id];
            if s.mutation_revision <= e.snapshot.mutation_revision
                || e.snapshot.expected_version.checked_add(1) != Some(s.expected_version)
                || s.bytes.len() > 17 * 1024 * 1024
            {
                return Err(DirtyError::Stale);
            }
            if !retired_ids.contains(&s.object_id) {
                bytes = bytes
                    .saturating_sub(e.snapshot.bytes.len())
                    .checked_add(s.bytes.len())
                    .ok_or(DirtyError::Capacity)?;
            }
        }
        for s in acquired {
            if self.entries.contains_key(&s.object_id)
                || !seen.insert(s.object_id)
                || s.expected_version <= 0
                || s.bytes.len() > 17 * 1024 * 1024
            {
                return Err(DirtyError::Stale);
            }
            bytes = bytes
                .checked_add(s.bytes.len())
                .ok_or(DirtyError::Capacity)?;
        }
        if bytes > self.byte_limit
            || self.entries.len() - retired.len() + acquired.len() > self.capacity
        {
            return Err(DirtyError::Capacity);
        }
        for id in reserved {
            self.entries
                .get_mut(id)
                .expect("validated reservation")
                .reserved = false;
        }
        for s in changed
            .iter()
            .filter(|s| !retired_ids.contains(&s.object_id))
        {
            let e = self
                .entries
                .get_mut(&s.object_id)
                .expect("validated changed row");
            e.snapshot = s.clone();
            if let Some((since, order)) = e.dirty.take() {
                self.schedule.remove(&(since, order, s.object_id));
            }
            e.after_dispatch = None;
        }
        for id in retired {
            let e = self.entries.remove(id).expect("validated retired row");
            if let Some((since, order)) = e.dirty {
                self.schedule.remove(&(since, order, *id));
            }
        }
        for s in acquired {
            self.entries.insert(
                s.object_id,
                Entry {
                    snapshot: s.clone(),
                    in_flight: None,
                    reserved: false,
                    dirty: None,
                    after_dispatch: None,
                },
            );
        }
        self.retained_bytes = bytes;
        Ok(())
    }
    /// Confirm rollback before cancellation; uncertain commits must be resolved first.
    pub fn cancel_reserved(&mut self, ids: &[u32]) -> Result<(), DirtyError> {
        for id in ids {
            if !self.entries.get(id).ok_or(DirtyError::Unknown)?.reserved {
                return Err(DirtyError::Stale);
            }
        }
        for id in ids {
            self.entries
                .get_mut(id)
                .ok_or(DirtyError::Unknown)?
                .reserved = false;
        }
        Ok(())
    }
    pub fn retained_bytes(&self) -> usize {
        self.retained_bytes
    }
    pub fn in_flight_bytes(&self) -> usize {
        self.in_flight_bytes
    }
    pub fn is_clean(&self) -> bool {
        self.schedule.is_empty() && self.entries.values().all(|e| !e.reserved)
    }
    pub fn is_object_clean(&self, object_id: u32) -> bool {
        self.entries
            .get(&object_id)
            .is_some_and(|e| e.dirty.is_none() && e.in_flight.is_none() && !e.reserved)
    }
    /// Latest retained dirty state, including an in-flight revision.
    pub fn pending_snapshot(&self, object_id: u32) -> Option<&SaveSnapshot> {
        let entry = self.entries.get(&object_id)?;
        entry.dirty.map(|_| &entry.snapshot)
    }
    pub fn forget_clean_batch(&mut self, ids: &[u32]) -> Result<(), DirtyError> {
        let unique: std::collections::BTreeSet<_> = ids.iter().copied().collect();
        if ids.is_empty() || unique.len() != ids.len() {
            return Err(DirtyError::Stale);
        }
        for id in ids {
            let e = self.entries.get(id).ok_or(DirtyError::Unknown)?;
            if e.dirty.is_some() || e.in_flight.is_some() || e.reserved {
                return Err(DirtyError::Busy);
            }
        }
        for id in ids {
            let e = self.entries.remove(id).expect("validated clean row");
            self.retained_bytes -= e.snapshot.bytes.len();
        }
        Ok(())
    }
    pub fn forget_clean(&mut self, object_id: u32) -> Result<(), DirtyError> {
        let entry = self.entries.get(&object_id).ok_or(DirtyError::Unknown)?;
        if entry.dirty.is_some() || entry.in_flight.is_some() || entry.reserved {
            return Err(DirtyError::Busy);
        }
        self.retained_bytes -= entry.snapshot.bytes.len();
        self.entries.remove(&object_id);
        Ok(())
    }
}
