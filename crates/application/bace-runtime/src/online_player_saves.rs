//! Online routine save ownership. Capture, queued write and uncertain outcome
//! remain distinct; no database acknowledgment is inferred from queue admission.
use crate::{
    saves::{SaveFailure, SaveHandle, SaveTicket, WriteOutcome},
    simulation::SimulationInput,
};
use bace_gameplay_api::CharacterBinding;
use bace_persistence::{
    CharacterLease, DirtySaves, OwnershipState, SAVE_INTERVAL, SaveAck, SaveSnapshot,
};
use bace_simulation::{Command, PlayerSnapshotOutcome, PlayerSnapshotRequest};
use bace_storage_codec::PlayerSaveV6;
use bace_types::ObjectIdentity;
use std::{collections::BTreeMap, sync::mpsc::TrySendError, time::Duration};
use tokio::time::Instant;
#[cfg(test)]
pub(crate) mod age_evidence;
mod identities;
mod inventory;
mod lifespans;
mod resolution;
pub use resolution::{RoutineResolutionOutcome, RoutineResolutionRequest};
mod writes;
use bace_persistence::OwnedSaveBatch;
use bace_storage_codec::ItemSaveV4;
struct Item {
    owner: u32,
    identity: Option<ObjectIdentity>,
    saved: ItemSaveV4,
    source_destination: Option<u8>,
    version: i64,
}
struct Player {
    detached: bool,
    detach_pending: bool,
    binding: CharacterBinding,
    identity: Option<ObjectIdentity>,
    lease: CharacterLease,
    saved: PlayerSaveV6,
    version: i64,
    last_capture: Duration,
    first_dirty: Option<Duration>,
    reserved: bool,
    next_attempt: Duration,
    notice: u64,
    captured_notice: u64,
    requested_notice: u64,
    critical_notice: u64,
    drain_at: Option<Duration>,
}
const MIN_ROUTINE_CAPTURES: usize = 3;
const MAX_ROUTINE_CAPTURES: usize = bace_simulation::PLAYER_SNAPSHOT_BATCH - 3;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct PendingCapture {
    correlation: u64,
    actor: u32,
    requested: Duration,
}
struct PendingWrite {
    batch: OwnedSaveBatch,
    ticket: Option<SaveTicket>,
    uncertain: bool,
    #[cfg(test)]
    submitted_at: Instant,
}
/// One application owner; methods never run on the simulation thread. Retain this
/// value through shutdown until `requires_drain` is false.
pub struct OnlinePlayerSaveService {
    players: BTreeMap<u32, Player>,
    dirty: DirtySaves,
    items: BTreeMap<u32, Item>,
    lifespans: lifespans::Deadlines,
    acquisitions: identities::Acquisitions,
    writes: BTreeMap<u32, PendingWrite>,
    captures: Vec<PendingCapture>,
    next: u64,
    origin: Instant,
    capacity: usize,
    byte_limit: usize,
    degraded: Option<String>,
    #[cfg(test)]
    routine_write_evidence: age_evidence::RoutineWriteEvidence,
    drain_at: Option<Duration>,
    poll_cursor: u32,
}
impl OnlinePlayerSaveService {
    pub fn new(capacity: usize, byte_limit: usize, origin: Instant) -> Result<Self, String> {
        if !(1..=4096).contains(&capacity) || !(1..=64 * 1024 * 1024).contains(&byte_limit) {
            return Err("online save capacity".into());
        }
        Ok(Self {
            players: BTreeMap::new(),
            dirty: DirtySaves::with_byte_limit(65536, byte_limit),
            items: BTreeMap::new(),
            lifespans: Default::default(),
            acquisitions: Default::default(),
            writes: BTreeMap::new(),
            captures: Vec::with_capacity(MIN_ROUTINE_CAPTURES),
            next: 0,
            origin,
            capacity,
            byte_limit,
            degraded: None,
            #[cfg(test)]
            routine_write_evidence: Default::default(),
            drain_at: None,
            poll_cursor: 0,
        })
    }
    pub fn register(
        &mut self,
        binding: CharacterBinding,
        lease: CharacterLease,
        saved: PlayerSaveV6,
        version: i64,
        now: Duration,
    ) -> Result<(), String> {
        let id = binding.actor.0;
        let bytes = saved.encode().map_err(|e| e.to_string())?;
        if self.drain_at.is_some()
            || self.players.len() >= self.capacity
            || self.players.contains_key(&id)
            || self.items.contains_key(&id)
            || id != lease.character_id
            || id != saved.player.entity.object_id
            || binding.account.0 != saved.player.account_id
            || lease.state != OwnershipState::Online
            || version <= 0
        {
            return Err("online save registration identity/capacity".into());
        }
        self.dirty
            .register_clean(SaveSnapshot {
                object_id: id,
                mutation_revision: saved.player.entity.mutation_revision,
                expected_version: version,
                bytes,
            })
            .map_err(|e| e.to_string())?;
        self.players.insert(
            id,
            Player {
                detached: false,
                detach_pending: false,
                binding,
                identity: None,
                lease,
                saved,
                version,
                last_capture: now,
                first_dirty: None,
                reserved: false,
                next_attempt: now,
                notice: 0,
                captured_notice: 0,
                requested_notice: 0,
                critical_notice: 0,
                drain_at: None,
            },
        );
        Ok(())
    }
    /// Optional early mutation notice. Periodic captures also detect changes; repeated
    /// notices preserve the earliest unsaved age.
    pub fn mark_dirty(&mut self, actor: u32, now: Duration) -> Result<(), String> {
        let player = self
            .players
            .get_mut(&actor)
            .ok_or("unknown online save actor")?;
        player.notice = player
            .notice
            .checked_add(1)
            .ok_or("dirty notice exhausted")?;
        player.first_dirty.get_or_insert(now);
        Ok(())
    }
    pub fn baseline(&self, actor: u32) -> Option<(&PlayerSaveV6, i64, CharacterLease)> {
        self.players
            .get(&actor)
            .map(|p| (&p.saved, p.version, p.lease))
    }
    pub(crate) fn routine_capture_limit(&self) -> usize {
        // Five seconds offer 150 simulation turns. Plan at 120 captures per
        // slot with an extra slot for delayed turns and retries, and keep
        // three shared slots available for operation and entry snapshots.
        (self.players.len().div_ceil(120) + 1).clamp(MIN_ROUTINE_CAPTURES, MAX_ROUTINE_CAPTURES)
    }
    /// Oldest eligible actor first, with at most one capture per actor.
    /// Caller stops refilling on the first full slot or blocked submission.
    pub fn request_capture(
        &mut self,
        input: &SimulationInput,
        correlation: u64,
        now: Duration,
        draining: bool,
    ) -> Result<bool, String> {
        if self.captures.len() >= self.routine_capture_limit() {
            return Ok(false);
        }
        if draining {
            self.drain_at.get_or_insert(now);
        }
        let selected = self
            .players
            .iter()
            .filter(|(id, p)| {
                !p.detached && !p.detach_pending && !p.reserved && !self.routine_work_pending(**id)
            })
            .filter(|(_, p)| {
                now >= p.next_attempt
                    && (self
                        .drain_at
                        .or(p.drain_at)
                        .is_some_and(|target| p.last_capture < target)
                        || now
                            >= p.first_dirty
                                .unwrap_or(p.last_capture)
                                .saturating_add(SAVE_INTERVAL))
            })
            .min_by_key(|(id, p)| (p.first_dirty.unwrap_or(p.last_capture), **id))
            .map(|(&id, p)| (id, p.binding));
        let Some((id, binding)) = selected else {
            return Ok(false);
        };
        if correlation <= self.next {
            return Err("snapshot correlation is stale".into());
        }
        match input.try_submit(Command::PlayerSnapshot(PlayerSnapshotRequest {
            correlation,
            binding,
            operation: None,
        })) {
            Ok(()) => {
                let p = self.players.get_mut(&id).expect("selected player");
                p.requested_notice = p.notice;
                self.next = correlation;
                self.captures.push(PendingCapture {
                    correlation,
                    actor: id,
                    requested: now,
                });
                Ok(true)
            }
            Err(TrySendError::Full(_)) => Ok(false),
            Err(TrySendError::Disconnected(_)) => Err("simulation snapshot ingress closed".into()),
        }
    }
    /// Unrelated critical captures are returned intact to their owning operation.
    pub fn accept_capture(
        &mut self,
        outcome: PlayerSnapshotOutcome,
        elapsed: Duration,
        unix_millis: u64,
    ) -> Result<(), (String, PlayerSnapshotOutcome)> {
        let Some(index) = self
            .captures
            .iter()
            .position(|capture| capture.correlation == outcome.correlation)
        else {
            return Err(("unrelated snapshot correlation".into(), outcome));
        };
        let PendingCapture {
            actor: id,
            requested,
            ..
        } = self.captures.swap_remove(index);
        let player = self.players.get_mut(&id).expect("pending player");
        // A delayed rejection must still leave a turn for the other due actors.
        player.next_attempt = elapsed.saturating_add(Duration::from_millis(100));
        if matches!(
            &outcome.result,
            Err(bace_simulation::CharacterRegistrationError::DurabilityPending)
        ) {
            // A valuable operation holds the actor. No snapshot or write was
            // accepted. Keep the original age and retry without a DB alarm.
            player.first_dirty.get_or_insert(player.last_capture);
            return Ok(());
        }
        let result = (|| -> Result<(), String> {
            let snapshot = outcome
                .result
                .as_ref()
                .map_err(|e| format!("routine capture deferred: {e:?}"))?;
            self.stage_capture(id, snapshot, requested, unix_millis)
        })();
        if let Err(error) = result {
            let p = self.players.get_mut(&id).expect("pending player");
            p.first_dirty.get_or_insert(p.last_capture);
            self.degraded = Some(error.clone());
            return Err((error, outcome));
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn stage_test_capture(
        &mut self,
        snapshot: &bace_simulation::PlayerReadSnapshot,
        now: Duration,
        unix_millis: u64,
    ) {
        let actor = snapshot.binding().actor.0;
        let player = self.players.get_mut(&actor).unwrap();
        player.requested_notice = player.notice;
        self.stage_capture(actor, snapshot, now, unix_millis)
            .unwrap();
    }

    fn stage_capture(
        &mut self,
        id: u32,
        snapshot: &bace_simulation::PlayerReadSnapshot,
        now: Duration,
        unix_millis: u64,
    ) -> Result<(), String> {
        let p = self.players.get_mut(&id).ok_or("capture actor missing")?;
        if snapshot.binding() != p.binding
            || snapshot.operation().is_some()
            || (p.identity.is_some() && snapshot.identity() != p.identity)
        {
            return Err("routine capture identity".into());
        }
        let mut requests = Vec::new();
        let revision = snapshot.character().progression().revision();
        if let Some(queued) = self
            .dirty
            .pending_snapshot(id)
            .filter(|queued| queued.mutation_revision == revision)
        {
            // Recovery clocks can advance between two captures of one
            // revision. Check that history and gameplay state still match
            // the queued payload, then keep the exact original write.
            let saved = PlayerSaveV6::decode(&queued.bytes).map_err(|e| e.to_string())?;
            crate::player_saves::freeze_player_snapshot(&saved, snapshot, unix_millis)
                .map_err(|e| e.to_string())?;
        } else if revision != p.saved.player.entity.mutation_revision {
            let next = crate::player_saves::freeze_player_snapshot(&p.saved, snapshot, unix_millis)
                .map_err(|e| e.to_string())?;
            requests.push(SaveSnapshot {
                object_id: id,
                mutation_revision: next.player.entity.mutation_revision,
                expected_version: p.version,
                bytes: next.encode().map_err(|e| e.to_string())?,
            });
        }
        requests.extend(inventory::freeze_items(id, &self.items, snapshot)?);
        let since = p.first_dirty.unwrap_or(p.last_capture);
        let unchanged = requests.is_empty() && p.notice == p.requested_notice;
        // The capture is immutable and all rows are validated before admission.
        self.dirty
            .mark_batch_at(requests, since)
            .map_err(|e| e.to_string())?;
        if unchanged {
            p.first_dirty = None;
        }
        p.last_capture = now;
        p.captured_notice = p.requested_notice;
        Ok(())
    }
    /// Reserve all participants together only after previous routine outcomes are known.
    /// Dirty baselines are allowed: the critical operation must capture its complete
    /// current-before state and persist it together with its after patch.
    pub fn critical_ready(&self, actors: &[u32]) -> Result<bool, String> {
        self.check_participants(actors, false)
    }

    /// Inventory and kill rewards can legitimately overlap. Only the operation
    /// still waiting at its barrier may defer behind an existing reservation.
    pub(crate) fn try_begin_critical(&mut self, actors: &[u32]) -> Result<bool, String> {
        if !self.check_participants(actors, true)? {
            return Ok(false);
        }
        self.reserve_participants(actors)?;
        Ok(true)
    }

    fn check_participants(&self, actors: &[u32], wait_for_owner: bool) -> Result<bool, String> {
        if actors.is_empty()
            || actors
                .iter()
                .copied()
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                != actors.len()
        {
            return Err("critical participant bounds".into());
        }
        let mut reserved = false;
        for id in actors {
            let p = self.players.get(id).ok_or("unknown critical player")?;
            reserved |= p.reserved;
        }
        if reserved {
            if wait_for_owner {
                return Ok(false);
            }
            return Err("player already reserved for critical operation".into());
        }
        Ok(!actors
            .iter()
            .any(|id| self.players[id].detach_pending || self.routine_work_pending(*id)))
    }

    fn routine_work_pending(&self, actor: u32) -> bool {
        self.writes.contains_key(&actor)
            || self.captures.iter().any(|capture| capture.actor == actor)
    }
    pub fn begin_critical(&mut self, actors: &[u32]) -> Result<(), String> {
        if !self.critical_ready(actors)? {
            return Err("preceding routine save unresolved".into());
        }
        self.reserve_participants(actors)
    }
    fn reserve_participants(&mut self, actors: &[u32]) -> Result<(), String> {
        let ids: Vec<_> = actors
            .iter()
            .copied()
            .chain(
                self.items
                    .iter()
                    .filter(|(_, i)| actors.contains(&i.owner))
                    .map(|(&id, _)| id),
            )
            .collect();
        self.dirty.reserve(&ids).map_err(|e| e.to_string())?;
        for id in actors {
            let p = self.players.get_mut(id).expect("validated player");
            p.reserved = true;
            p.critical_notice = p.notice;
        }
        Ok(())
    }
    /// Supply exact committed snapshots with their NEW durable versions.
    pub fn finish_critical(&mut self, committed: &[SaveSnapshot]) -> Result<(), String> {
        self.finish_critical_rows(committed)
    }
    /// Explicit reserved player roots permit item-only operations to complete
    /// without rewriting an unchanged player or inventing a dirty revision.
    pub fn finish_critical_for(
        &mut self,
        actors: &[u32],
        committed: &[SaveSnapshot],
    ) -> Result<(), String> {
        self.finish_critical_owner_rows(actors, committed)
    }
    pub fn cancel_critical(&mut self, actors: &[u32]) -> Result<(), String> {
        if actors.is_empty()
            || actors
                .iter()
                .copied()
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                != actors.len()
        {
            return Err("critical participant bounds".into());
        }
        if actors
            .iter()
            .any(|id| !self.players.get(id).is_some_and(|p| p.reserved))
        {
            return Err("unknown critical player reservation".into());
        }
        let ids: Vec<_> = actors
            .iter()
            .copied()
            .chain(
                self.items
                    .iter()
                    .filter(|(_, i)| actors.contains(&i.owner))
                    .map(|(&id, _)| id),
            )
            .collect();
        self.dirty
            .cancel_reserved(&ids)
            .map_err(|e| e.to_string())?;
        for id in actors {
            self.players.get_mut(id).expect("validated player").reserved = false;
        }
        Ok(())
    }
    /// Called after accepted gameplay is quiesced for this character; other
    /// players and new admissions keep running while this actor drains.
    pub fn drain_player(&mut self, actor: u32, now: Duration) -> Result<(), String> {
        self.players
            .get_mut(&actor)
            .ok_or("unknown online player")?
            .drain_at
            .get_or_insert(now);
        Ok(())
    }
    pub fn player_clean(&self, actor: u32) -> bool {
        self.players.get(&actor).is_some_and(|p| {
            p.first_dirty.is_none()
                && !p.reserved
                && !self.routine_work_pending(actor)
                && p.drain_at
                    .or(self.drain_at)
                    .is_none_or(|target| p.last_capture >= target)
                && self.dirty.is_object_clean(actor)
                && self
                    .items
                    .iter()
                    .filter(|(_, i)| i.owner == actor)
                    .all(|(&id, _)| self.dirty.is_object_clean(id))
        })
    }
    pub fn forget_clean(&mut self, actor: u32) -> Result<(), String> {
        if !self.player_clean(actor) {
            return Err("online player drain required".into());
        }
        let mut ids: Vec<_> = self
            .items
            .iter()
            .filter(|(_, i)| i.owner == actor)
            .map(|(&id, _)| id)
            .collect();
        ids.push(actor);
        self.dirty
            .forget_clean_batch(&ids)
            .map_err(|e| e.to_string())?;
        for id in ids {
            self.items.remove(&id);
            self.lifespans.remove(id);
            self.acquisitions.pending.remove(&id);
        }
        self.players.remove(&actor);
        Ok(())
    }
    pub fn requires_drain(&self) -> bool {
        !self.captures.is_empty()
            || !self.writes.is_empty()
            || !self.dirty.is_clean()
            || self.players.values().any(|p| {
                p.first_dirty.is_some()
                    || p.reserved
                    || self
                        .drain_at
                        .or(p.drain_at)
                        .is_some_and(|target| p.last_capture < target)
            })
    }
    pub fn degraded(&self) -> Option<&str> {
        self.degraded.as_deref()
    }
    pub fn oldest_dirty_age(&self, now: Duration) -> Duration {
        self.players
            .values()
            .filter_map(|p| p.first_dirty)
            .chain(
                self.players
                    .keys()
                    .chain(self.items.keys())
                    .filter_map(|id| self.dirty.dirty_since(*id)),
            )
            .map(|since| now.saturating_sub(since))
            .max()
            .unwrap_or_default()
    }
}
#[cfg(test)]
mod tests;

mod detached;
