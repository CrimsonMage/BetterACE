//! Paced, isolated full-runtime workload using real authenticated loopback UDP.
use super::*;
use actions::{ActionPeer, ItemExercise, ItemResult};
use bace_wire::{
    WirePosition, Writer,
    opcode::{GameActionType, GameMessageOpcode as Op},
};
use comparison::mixed::gameplay::MovementWitnesses;
use std::{collections::BTreeSet, future::Future, net::Ipv4Addr, time::Instant};

mod actions;
mod admission;
pub(super) mod layout;
mod loot;
mod metrics;
use metrics::Metrics;

const PACE: Duration = Duration::from_millis(5);
const REENTRY_SLOTS_PER_100_PLAYERS: usize = 4;
// Pinned ACE NetworkSession.ProcessOptionalHeaders records retail clients
// sending TimeSync at two- or four-second intervals per port.
const TRANSITION_TIME_SYNC_INTERVAL: Duration = Duration::from_secs(4);

#[tokio::test]
#[ignore = "paced load requires the approved DATs and accepted native pack"]
async fn authenticated_mixed_gameplay_load() {
    let players = setting("BACE_STRESS_PLAYERS", 100, 8..=1_000);
    let seconds = setting("BACE_STRESS_SECONDS", 600, 10..=3_600);
    let fixture = fixture_with_capacity(vec![], 0, false, false, false, None, None, players + 1);
    let EnteredFixture {
        runtime,
        key,
        binding,
        client,
        creation_color,
        _directory,
        _cluster,
    } = Box::pin(fixture).await;
    let mut load = Load {
        runtime,
        control: client,
        control_key: key,
        control_actor: binding.actor,
        peers: Vec::with_capacity(players),
        metrics: Metrics::default(),
        movement_witnesses: MovementWitnesses::default(),
        reentry_cursor: 0,
        reentry_slots: players.div_ceil(100) * REENTRY_SLOTS_PER_100_PLAYERS,
        next_dirty_sample: Duration::ZERO,
        wake_lifecycle_io: setting("BACE_STRESS_LIFECYCLE_WAKE", 0, 0..=1) == 1,
    };

    load.admit_players(players, creation_color).await;
    let movers = load.peers.iter().filter(|peer| peer.index % 4 == 2);
    load.movement_witnesses = MovementWitnesses::new(movers.clone().map(|peer| peer.actor.0));
    for peer in movers {
        if let Some(pose) = peer.trusted_pose {
            load.movement_witnesses.seed_position(peer.actor.0, pose);
        }
    }
    for peer in &mut load.peers {
        let role = peer.index % 4;
        let cohort = (players - 1 - role) / 4 + 1;
        let period_ms = [4_000, 2_000, 990, 4_000][role];
        peer.next_action = Duration::from_millis((period_ms * (peer.index / 4) / cohort) as u64);
    }
    let store = load.runtime.bootstrap.store.clone();

    let start = Instant::now();
    let duration = Duration::from_secs(seconds as u64);
    eprintln!(
        "mixed_load workload_start players={players} seconds={seconds} relog_slots={} lifecycle_io={}",
        load.reentry_slots,
        if load.wake_lifecycle_io {
            "waker"
        } else {
            "manual"
        },
    );
    let mut next_report = Duration::from_secs(15);
    let mut next_loot_check = Duration::ZERO;
    let mut action_failure = None;
    while start.elapsed() < duration {
        if let Err(error) = load.traffic(start.elapsed(), true) {
            action_failure = Some(error);
            break;
        }
        load.metrics.loot.collect_verified().await;
        if start.elapsed() >= next_loot_check {
            load.metrics.loot.schedule(&load.runtime, &store);
            next_loot_check = start.elapsed() + Duration::from_secs(1);
        }
        if start.elapsed() >= next_report {
            load.report(start.elapsed());
            next_report += Duration::from_secs(15);
        }
        load.wait_turn().await;
    }
    load.report(start.elapsed());
    while action_failure.is_none() {
        if let Err(error) = load.traffic(start.elapsed(), false) {
            action_failure = Some(error);
            break;
        }
        load.metrics.loot.collect_verified().await;
        let pending_loot = load.metrics.loot.schedule(&load.runtime, &store);
        let pending_actions = load
            .peers
            .iter()
            .filter(|peer| peer.phase != Phase::Active || peer.item_pending.is_some())
            .count();
        if !pending_loot && pending_actions == 0 {
            break;
        }
        if start.elapsed() >= duration + Duration::from_secs(45) {
            action_failure = Some(format!(
                "mixed workload drain timed out: pending_actions={pending_actions} pending_loot={pending_loot}"
            ));
            break;
        }
        load.wait_turn().await;
    }
    eprintln!("mixed_load final_action_receipts");
    load.report(start.elapsed());
    if let Some(error) = &action_failure {
        eprintln!("mixed_load action_failure {error}");
    }
    load.finish(action_failure).await;
    drop((_directory, _cluster));
}

fn setting(name: &str, default: usize, bounds: std::ops::RangeInclusive<usize>) -> usize {
    match std::env::var(name) {
        Ok(value) => {
            let value = value.parse().unwrap_or_else(|_| panic!("invalid {name}"));
            assert!(bounds.contains(&value), "{name} outside {bounds:?}");
            value
        }
        Err(std::env::VarError::NotPresent) => default,
        Err(error) => panic!("invalid {name}: {error}"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Authenticate,
    Dat,
    DatEnd,
    Provision,
    Create,
    Ready,
    Enter,
    Active,
    Logoff,
}

struct Peer {
    client: client::Client,
    index: usize,
    name: String,
    key: Option<SessionKey>,
    actor: EntityId,
    start_position: bace_content::Position,
    phase: Phase,
    changed: Instant,
    next_transition_time_sync: Instant,
    sequence: u32,
    next_action: Duration,
    movement: Option<WirePosition>,
    trusted_pose: Option<WirePosition>,
    forward: bool,
    item: Option<ItemExercise>,
    alternate_location: bool,
    item_pending: Option<Duration>,
    item_timed_out: bool,
    combat: bool,
    assigned_encounter: Option<layout::Encounter>,
    target: Option<EntityId>,
    candidates: Vec<EntityId>,
    last_keepalive: Instant,
    reentries: usize,
    reentry_started: Option<Duration>,
    displaced: bool,
    item_confirmed: bool,
    has_sent_attack: bool,
    has_attacked: bool,
}

impl Peer {
    fn new(
        runtime: &GameRuntime,
        index: usize,
        name: String,
        start_position: bace_content::Position,
        assigned_encounter: Option<layout::Encounter>,
    ) -> Self {
        let address = Ipv4Addr::new(127, 40, (index / 250) as u8, (index % 250 + 1) as u8);
        let changed = Instant::now();
        Self {
            client: client::Client::on_loopback(runtime, &name, address),
            index,
            name,
            key: None,
            actor: EntityId(0),
            start_position,
            phase: Phase::Authenticate,
            changed,
            next_transition_time_sync: changed + TRANSITION_TIME_SYNC_INTERVAL,
            sequence: 0,
            next_action: Duration::ZERO,
            movement: None,
            trusted_pose: None,
            forward: false,
            item: None,
            alternate_location: false,
            item_pending: None,
            item_timed_out: false,
            combat: false,
            assigned_encounter,
            target: None,
            candidates: Vec::new(),
            last_keepalive: Instant::now(),
            reentries: 0,
            reentry_started: None,
            displaced: false,
            item_confirmed: false,
            has_sent_attack: false,
            has_attacked: false,
        }
    }

    fn change(&mut self, phase: Phase) {
        self.phase = phase;
        self.changed = Instant::now();
        self.next_transition_time_sync = self.changed + TRANSITION_TIME_SYNC_INTERVAL;
        self.client.messages.clear();
    }

    fn key(&self) -> SessionKey {
        self.key.expect("authenticated peer")
    }

    fn wire(&self, queue: u16, op: Op) -> bool {
        self.client
            .messages
            .iter()
            .any(|message| message.queue == queue && message.bytes.starts_with(&op.0.to_le_bytes()))
    }

    fn send(&mut self, runtime: &GameRuntime, op: Op) {
        self.client
            .send_message(runtime, self.key(), &op.0.to_le_bytes());
    }

    fn select(&mut self, runtime: &GameRuntime) {
        let mut entry = Writer::new();
        entry.u32(Op::CharacterEnterWorld.0);
        entry.u32(self.actor.0);
        entry.string16(&self.name).unwrap();
        self.client
            .send_message(runtime, self.key(), &entry.into_bytes());
        self.change(Phase::Enter);
    }

    fn action_peer<'a>(&'a mut self, runtime: &'a mut GameRuntime) -> ActionPeer<'a> {
        let key = self.key();
        ActionPeer {
            runtime,
            client: &mut self.client,
            key,
            actor: self.actor,
        }
    }

    fn next_sequence(&mut self) -> u32 {
        self.sequence += 1;
        self.sequence
    }

    fn observe_golems(&mut self, runtime: &GameRuntime) {
        if !self.index.is_multiple_of(4) || self.client.messages.is_empty() {
            return;
        }
        self.trusted_pose =
            actions::observed_pose(&self.client, self.actor, 0).or(self.trusted_pose);
        if let Some(from) = self.trusted_pose {
            self.candidates.retain(|id| {
                runtime
                    .visibility
                    .service
                    .registered_object_name(*id)
                    .is_some()
            });
            for candidate in
                actions::golem_targets(runtime, &self.client, 0, from, self.assigned_encounter)
            {
                if !self.candidates.contains(&candidate) {
                    self.candidates.push(candidate);
                }
            }
        }
    }

    fn activate(&mut self, runtime: &mut GameRuntime) -> bool {
        if !runtime.players.entered(self.actor) || !self.client.has_entry_packets(self.actor.0, 0) {
            return false;
        }
        self.sequence = 0;
        self.trusted_pose = actions::accepted_pose(runtime, &self.client, self.actor, 0);
        self.observe_golems(runtime);
        self.item = actions::starter_item(runtime, self.key(), self.index % 8 == 5);
        let sequence = self.next_sequence();
        self.action_peer(runtime)
            .send_action(sequence, GameActionType::LoginComplete, &[]);
        self.change(Phase::Active);
        true
    }
}

struct Load {
    runtime: Box<GameRuntime>,
    control: client::Client,
    control_key: SessionKey,
    control_actor: EntityId,
    peers: Vec<Peer>,
    metrics: Metrics,
    movement_witnesses: MovementWitnesses,
    reentry_cursor: usize,
    reentry_slots: usize,
    next_dirty_sample: Duration,
    wake_lifecycle_io: bool,
}

impl Load {
    fn pump(&mut self) {
        let elapsed = self.runtime.clock.monotonic.elapsed();
        if let Err(error) = self.runtime.poll(elapsed) {
            eprintln!("mixed_load adapter failure: {error}");
            panic!("mixed workload failed to poll the game runtime");
        }
        if self.metrics.save_degraded.is_none()
            && let Some(reason) = self.runtime.saves().degraded()
        {
            eprintln!(
                "mixed_load first_save_degraded runtime_ms={} reason={reason:?}",
                elapsed.as_millis(),
            );
            self.metrics.save_degraded = Some(reason.to_owned());
        }
        self.control.drain(&self.runtime);
        self.control.messages.clear();
        for peer in &mut self.peers {
            peer.client.drain(&self.runtime);
            if peer.phase == Phase::Active
                && peer.last_keepalive.elapsed() >= Duration::from_secs(15)
            {
                peer.last_keepalive = Instant::now();
                let sequence = peer.next_sequence();
                peer.action_peer(&mut self.runtime).send_action(
                    sequence,
                    GameActionType::PingRequest,
                    &[],
                );
            } else if peer.reentry_started.is_some()
                && matches!(peer.phase, Phase::Logoff | Phase::Enter)
                && Instant::now() >= peer.next_transition_time_sync
            {
                let key = peer.key();
                peer.client.send_time_sync(&self.runtime, key);
                peer.next_transition_time_sync = Instant::now() + TRANSITION_TIME_SYNC_INTERVAL;
                self.metrics.transition_time_syncs += 1;
            }
        }
    }

    async fn during<F: Future>(&mut self, future: F) -> F::Output {
        tokio::pin!(future);
        loop {
            tokio::select! {
                result = &mut future => return result,
                () = self.wait_turn() => self.pump(),
            }
        }
    }

    async fn wait_turn(&mut self) {
        let turn = tokio::time::sleep(PACE);
        tokio::pin!(turn);
        if self.wake_lifecycle_io {
            // Like the standalone adapter, admit at most one lifecycle result
            // between turns without advancing the paced gameplay schedule.
            tokio::select! {
                biased;
                () = &mut turn => return,
                result = self.runtime.wait_for_lifecycle_io() => {
                    result.unwrap_or_else(|error| panic!("mixed workload lifecycle I/O: {error}"));
                }
            }
        }
        turn.await;
    }
}

impl Load {
    fn traffic(&mut self, elapsed: Duration, issue: bool) -> Result<(), String> {
        self.pump();
        self.metrics.max_retained_input = self
            .metrics
            .max_retained_input
            .max(self.runtime.input.len());
        self.metrics.max_retained_bytes = self
            .metrics
            .max_retained_bytes
            .max(self.runtime.input_bytes);
        self.metrics.max_queued_network_output = self
            .metrics
            .max_queued_network_output
            .max(self.runtime.network_output.len());
        let mut transitioning = self
            .peers
            .iter()
            .filter(|peer| matches!(peer.phase, Phase::Logoff | Phase::Enter))
            .count();
        let mut waiting_relogs = 0;
        let count = self.peers.len();
        for index in (self.reentry_cursor..count).chain(0..self.reentry_cursor) {
            let peer = &mut self.peers[index];
            let key = peer.key();
            for message in &peer.client.messages {
                self.movement_witnesses
                    .observe(peer.actor.0, &message.bytes);
            }
            if self
                .runtime
                .sessions
                .get(&key)
                .is_none_or(|session| session.closing || session.disconnected)
            {
                return Err(format!(
                    "peer {} lost its authenticated session during {:?}",
                    peer.name, peer.phase
                ));
            }
            match peer.phase {
                Phase::Logoff if peer.wire(9, Op::CharacterList) => {
                    assert!(
                        peer.wire(9, Op::CharacterLogOff)
                            || self.runtime.sessions[&key].loading.is_none()
                    );
                    peer.select(&self.runtime);
                }
                Phase::Enter => {
                    if peer.activate(&mut self.runtime) {
                        peer.reentries += 1;
                        self.metrics.reentries += 1;
                        self.metrics
                            .reentry_latency
                            .record(elapsed - peer.reentry_started.take().expect("sent a logoff"));
                        peer.next_action = elapsed + Duration::from_secs(9 + peer.index as u64 % 8);
                        transitioning -= 1;
                    }
                }
                Phase::Active => {
                    if issue && peer.index % 4 == 3 && elapsed >= peer.next_action {
                        let wait = elapsed - peer.next_action;
                        self.metrics.max_relog_wait = self.metrics.max_relog_wait.max(wait);
                        if transitioning < self.reentry_slots {
                            peer.send(&self.runtime, Op::CharacterLogOff);
                            peer.change(Phase::Logoff);
                            peer.reentry_started = Some(elapsed);
                            self.reentry_cursor = (index + 1) % count;
                            transitioning += 1;
                            self.metrics.logoff_requests += 1;
                            self.metrics.relog_admission_latency.record(wait);
                        } else {
                            waiting_relogs += 1;
                        }
                    } else {
                        active_traffic(&mut self.runtime, peer, &mut self.metrics, elapsed, issue);
                    }
                }
                _ => {}
            }
            if peer.phase == Phase::Active {
                peer.client.messages.clear();
            } else if peer.changed.elapsed() >= Duration::from_secs(45) {
                let retained_logoff = self.runtime.input.iter().any(|event| {
                    matches!(event, NetworkEvent::Message { key: owner, message }
                        if *owner == key && message.bytes.starts_with(&Op::CharacterLogOff.0.to_le_bytes()))
                });
                return Err(format!(
                    "peer {} stalled during {:?}: {:?} retained_logoff={} logoff_requested={} logout_owner={} retained_input={} retained_bytes={} network_output={}",
                    peer.name,
                    peer.phase,
                    self.runtime.player_failure(key),
                    retained_logoff,
                    self.runtime.logoff_requested.contains(&key),
                    self.runtime.logout.contains_key(&key),
                    self.runtime.input.len(),
                    self.runtime.input_bytes,
                    self.runtime.network_output.len(),
                ));
            }
        }
        let online = count - transitioning;
        self.metrics.latest_online = online;
        if issue {
            let minimum = self.metrics.minimum_online.get_or_insert(online);
            *minimum = (*minimum).min(online);
            self.metrics.waiting_relogs = waiting_relogs;
            self.metrics.peak_waiting_relogs = self.metrics.peak_waiting_relogs.max(waiting_relogs);
        }
        let save_service = self.runtime.saves();
        if elapsed >= self.next_dirty_sample {
            let sample = save_service.age_evidence(self.runtime.clock.monotonic.elapsed());
            self.metrics.max_dirty_age = self.metrics.max_dirty_age.max(sample.oldest_dirty_age());
            self.metrics.save_age.record_peaks(sample);
            self.next_dirty_sample = elapsed + Duration::from_millis(100);
        }
        Ok(())
    }

    async fn finish(mut self, action_failure: Option<String>) {
        let start = Instant::now();
        let ids: Vec<_> = std::iter::once(self.control_actor.0)
            .chain(self.peers.iter().map(|peer| peer.actor.0))
            .collect();
        let store = self.runtime.bootstrap.store.clone();
        for peer in &mut self.peers {
            peer.client.disconnect(&self.runtime, peer.key());
        }
        if self.runtime.sessions.contains_key(&self.control_key) {
            self.control.disconnect(&self.runtime, self.control_key);
        }
        self.runtime.quiesce_now().unwrap();
        while self.runtime.requires_drain() {
            self.pump();
            for peer in &mut self.peers {
                peer.client.messages.clear();
            }
            assert!(
                start.elapsed() < Duration::from_secs(120),
                "mixed workload durable drain timed out: {} {:?}",
                self.runtime.pending_drain_reason(),
                self.runtime.status(),
            );
            self.wait_turn().await;
        }
        let mut shutdown = self
            .runtime
            .into_shutdown()
            .unwrap_or_else(|(error, _)| panic!("{error}"));
        while !shutdown.poll().unwrap() {
            assert!(
                start.elapsed() < Duration::from_secs(120),
                "mixed workload worker shutdown timed out"
            );
            tokio::time::sleep(PACE).await;
        }
        let measurements = shutdown.measurements().unwrap();
        let simulation = measurements.simulation.as_ref().unwrap();
        let saves = measurements.saves.as_ref().unwrap();
        let leases = store.character_leases(&ids).await.unwrap();
        assert_eq!(leases.len(), ids.len());
        assert!(
            leases
                .iter()
                .all(|lease| lease.state == bace_persistence::OwnershipState::Offline)
        );
        eprintln!(
            concat!(
                "mixed_load drained_ms={} offline_leases={} ticks={} ",
                "missed_deadlines={} tick_p99_us={:?} tick_max_us={} rejected={} discarded={} ",
                "routine_saves={} valuable_saves={} offline_saves={} failed_saves={} first_save_worker_failure={:?}"
            ),
            start.elapsed().as_millis(),
            leases.len(),
            simulation.ticks,
            simulation.missed_deadlines,
            simulation.p99_upper_bound.map(|tick| tick.as_micros()),
            simulation.max_tick.as_micros(),
            simulation.rejected_commands,
            simulation.discarded_commands,
            saves.routine_completed,
            saves.valuable_completed,
            saves.offline_completed,
            saves.failed,
            saves.first_failure,
        );
        let mut checked_items = 0;
        for peer in &self.peers {
            if let Some(item) = peer
                .item
                .filter(|_| peer.item_confirmed && peer.item_pending.is_none())
            {
                let stored = store.load(item.item).await.unwrap().unwrap();
                let location = store.item_location(item.item).await.unwrap().unwrap();
                let expected = item.location(peer.actor, peer.alternate_location);
                assert_eq!(location.container, expected.0);
                let saved =
                    bace_storage_codec::ItemSaveV5::decode_or_migrate(&stored.bytes, None).unwrap();
                assert_eq!(saved.entity.object_id, item.item);
                assert!(
                    matches!(saved.placement, bace_storage_codec::ItemPlacementV2::Contained {
                    container, equipped, ..
                } if (container, equipped) == expected)
                );
                checked_items += 1;
            }
        }
        eprintln!("mixed_load verified_items={checked_items}");
        if let Some(error) = action_failure {
            panic!("{error}");
        }
        assert_eq!(
            self.metrics.inventory_offers,
            self.metrics.item_requests + self.metrics.inventory_skipped
        );
        assert_eq!(
            self.metrics.item_requests,
            self.metrics.item_receipts + self.metrics.item_rejections
        );
        assert_eq!(self.metrics.logoff_requests, self.metrics.reentries);
        assert_eq!(simulation.discarded_commands, 0);
        assert_eq!(saves.failed, 0);
        assert_eq!(self.metrics.save_degraded, None);
        assert_eq!(self.metrics.item_timeouts, 0);
        assert!(
            self.metrics.movement_updates > 0
                || self.movement_witnesses.summary().position_updates > 0,
            "no verified movement under load"
        );
        assert!(
            self.metrics.item_receipts > 0,
            "no verified item moves under load"
        );
        assert!(
            self.metrics.combat_targets.len() >= 2,
            "fewer than two monsters engaged"
        );
        assert!(
            self.metrics.attack_responses > 0 && self.metrics.retaliations > 0,
            "combat did not finish both ways"
        );
        assert!(
            self.metrics.loot.visible_corpses() >= 2 && self.metrics.loot.rows() >= 2,
            "fewer than two killed enemies produced visible, durably verified corpses or fewer than two loot rows persisted"
        );
        assert!(
            self.metrics.reentries > 0,
            "no same-session re-entry under load"
        );
    }
}

fn active_traffic(
    runtime: &mut GameRuntime,
    peer: &mut Peer,
    metrics: &mut Metrics,
    elapsed: Duration,
    issue: bool,
) {
    match peer.index % 4 {
        0 => {
            metrics.loot.observe(runtime, &peer.client);
            let combat = actions::combat_result(&peer.client, peer.actor, 0);
            if combat.hits + combat.evasions != 0 {
                peer.has_attacked = true;
                if let Some(target) = peer.target {
                    metrics.combat_targets.insert(target);
                }
            }
            metrics.attack_responses += (combat.hits + combat.evasions) as u64;
            metrics.retaliations += combat.retaliations as u64;
            peer.observe_golems(runtime);
            if !issue || elapsed < peer.next_action {
                return;
            }
            if !peer.combat {
                peer.combat = true;
                let sequence = peer.next_sequence();
                peer.action_peer(runtime).send_stance(sequence, true);
                peer.next_action = elapsed + Duration::from_millis(800);
                return;
            }
            let key = peer.key();
            let candidate = peer
                .candidates
                .iter()
                .copied()
                .find(|target| runtime.visibility.service.knows(key, *target));
            if let Some(target) = candidate {
                peer.target = Some(target);
                peer.has_sent_attack = true;
                let sequence = peer.next_sequence();
                peer.action_peer(runtime).send_melee(sequence, target);
                metrics.offered_combat_targets.insert(target);
                metrics.attack_requests += 1;
            } else {
                metrics.attacks_without_target += 1;
            }
            peer.next_action = elapsed + Duration::from_secs(4);
        }
        1 => {
            if let (Some(since), Some(item)) = (peer.item_pending, peer.item) {
                match actions::item_move_result(
                    &peer.client,
                    peer.actor,
                    item,
                    !peer.alternate_location,
                    0,
                ) {
                    Some(ItemResult::Moved) => {
                        peer.alternate_location = !peer.alternate_location;
                        peer.item_pending = None;
                        peer.item_confirmed = true;
                        metrics.item_receipts += 1;
                        metrics.item_latency.record(elapsed - since);
                        metrics.late_item_receipts += u64::from(peer.item_timed_out);
                    }
                    Some(ItemResult::Rejected) => {
                        peer.item_pending = None;
                        metrics.item_rejections += 1;
                        metrics.item_latency.record(elapsed - since);
                        metrics.late_item_receipts += u64::from(peer.item_timed_out);
                    }
                    None if !peer.item_timed_out && elapsed - since > Duration::from_secs(12) => {
                        metrics.item_timeouts += 1;
                        // Continue listening for the receipt, with new mutations suspended.
                        peer.item_timed_out = true;
                        eprintln!(
                            "mixed_load item timeout peer={} failure={:?}",
                            peer.name,
                            runtime.inventory_failure(peer.key())
                        );
                    }
                    None => {}
                }
            }
            if issue && elapsed >= peer.next_action {
                let offers = ((elapsed - peer.next_action).as_millis() / 2_000 + 1) as u64;
                peer.next_action += Duration::from_secs(2 * offers);
                metrics.inventory_offers += offers;
                metrics.inventory_skipped += offers;
                if let Some(item) = peer.item
                    && peer.item_pending.is_none()
                    && !peer.item_timed_out
                {
                    let sequence = peer.next_sequence();
                    let alternate = !peer.alternate_location;
                    peer.action_peer(runtime)
                        .move_item(sequence, item, alternate);
                    peer.item_pending = Some(elapsed);
                    metrics.item_requests += 1;
                    metrics.inventory_skipped -= 1;
                }
            }
        }
        2 => {
            if let Some(from) = peer.movement
                && actions::movement_displaced(&peer.client, peer.actor, 0, from)
            {
                peer.displaced = true;
                peer.movement = None;
                metrics.movement_updates += 1;
            }
            if let Some(pose) = actions::observed_pose(&peer.client, peer.actor, 0) {
                peer.trusted_pose = Some(pose);
            }
            if issue
                && elapsed >= peer.next_action
                && let Some(pose) = peer.trusted_pose
            {
                peer.forward = !peer.forward;
                peer.movement = Some(pose);
                let sequence = peer.next_sequence();
                let forward = peer.forward;
                peer.action_peer(runtime)
                    .send_movement(sequence, pose, 0x8000_003d, forward);
                metrics.movement_requests += 1;
                // Walking backward uses 65 percent of forward speed. Keep
                // both legs short so each peer stays active in its hall.
                peer.next_action = elapsed + Duration::from_millis(if forward { 390 } else { 600 });
            }
        }
        _ => {}
    }
}
