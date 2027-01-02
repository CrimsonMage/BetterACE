//! Fixed-offer retail wire traffic against either isolated server.
pub(in crate::game_runtime::tests::entered) mod gameplay;
mod minute;
mod object_header;
mod plan;
mod seed_export;

use super::*;
use bace_wire::{
    GameActionEnvelope, GameEventEnvelope,
    opcode::{GameActionType, GameEventType},
};
use gameplay::{Gameplay, MovementWitnesses, Stats};
use std::{collections::BTreeSet, path::PathBuf};

const STARTER_WAND: u32 = 12748;
const STARTER_SACK: u32 = 166;
const PACE: Duration = Duration::from_millis(5);
const RESPONSE_LIMIT: Duration = Duration::from_secs(5);
const WAVE: Duration = Duration::from_secs(6);
const SESSIONS_PER_100: usize = 4;
const TRANSITION_TIME_SYNC_INTERVAL: Duration = Duration::from_secs(4);

pub(in crate::game_runtime::tests::entered) fn created_name(bytes: &[u8]) -> Option<String> {
    object_header::created(bytes).map(|object| object.name)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Workload {
    Entry,
    Carried,
    Gameplay,
}

#[tokio::test]
#[ignore = "requires preseeded synthetic characters on an isolated comparison server"]
async fn compare_preseeded_initial_entry_over_udp() {
    run(Workload::Entry).await;
}

#[tokio::test]
#[ignore = "requires preseeded synthetic characters on an isolated comparison server"]
async fn compare_carried_inventory_over_udp() {
    run(Workload::Carried).await;
}

#[tokio::test]
#[ignore = "requires preseeded synthetic characters on an isolated comparison server"]
async fn compare_mixed_retail_gameplay_over_udp() {
    run(Workload::Gameplay).await;
}

async fn run(workload: Workload) {
    let with_gameplay = workload == Workload::Gameplay;
    let with_occupancy = workload != Workload::Carried;
    let target = ComparisonTarget::from_env();
    let count = comparison_count();
    assert!(count >= 4);
    let seed = with_gameplay.then(minute::seed).flatten();
    let encounter_plan = (with_gameplay && count > 100).then(|| {
        let path = PathBuf::from(
            std::env::var_os("BACE_COMPARE_ENCOUNTER_PLAN")
                .expect("approved encounter plan for a scaled mixed cohort"),
        );
        plan::EncounterPlan::read(&path, count, seed.is_some())
            .expect("validated synthetic encounter plan")
    });
    let hundreds = count.div_ceil(100);
    let stage_slots = SESSIONS_PER_100 * hundreds;
    let selection_burst = std::env::var_os("BACE_COMPARE_INITIAL_SELECTION_BURST").is_some();
    assert!(!selection_burst || workload == Workload::Entry);
    let entry_offer_limit = if selection_burst { count } else { stage_slots };
    let warmup_limit = Duration::from_secs(240 + 60 * (hundreds - 1) as u64);
    let roster_start = Instant::now();
    let mut peers: Vec<_> = comparison_rosters(target, count, None)
        .await
        .into_iter()
        .enumerate()
        .map(|peer| Peer::new(peer, workload, count, encounter_plan.as_ref()))
        .collect();
    eprintln!(
        "comparison inventory roster_ready players={count} authentication_roster_ms={} entry_offer_limit={entry_offer_limit} selection_burst={selection_burst}",
        roster_start.elapsed().as_millis(),
    );
    if let Some(seed) = seed {
        minute::schedule(&mut peers, seed);
    }
    let mut witnesses = MovementWitnesses::new(
        peers
            .iter()
            .filter(|peer| with_gameplay && peer.index % 4 == 2)
            .map(Peer::actor),
    );
    let warmup = Instant::now();
    let mut metrics = Results::default();
    let mut world_ready_at = None;
    let world_ready = loop {
        let mut entering = peers
            .iter()
            .filter(|peer| matches!(peer.phase, Phase::Ready | Phase::SelectReady | Phase::Enter))
            .count();
        let elapsed = warmup.elapsed();
        for peer in &mut peers {
            if peer.phase == Phase::Waiting && entering < entry_offer_limit {
                peer.send_opcode(target, Op::CharacterEnterWorldRequest);
                peer.begin_transition(Phase::Ready);
                entering += 1;
            }
            peer.receive(target, &mut metrics, &mut witnesses);
            if !selection_burst && peer.phase == Phase::SelectReady {
                peer.select(target, &mut metrics);
            }
            if with_gameplay && peer.phase == Phase::Active {
                peer.ping_due(target, elapsed, PingKind::Warmup);
            }
        }
        if selection_burst && peers.iter().all(|peer| peer.phase == Phase::SelectReady) {
            eprintln!(
                "comparison initial_selection_burst players={count} all_server_ready_ms={}",
                warmup.elapsed().as_millis(),
            );
            for peer in &mut peers {
                peer.select(target, &mut metrics);
            }
        }
        if !metrics.entry_reported && metrics.entries.latencies.len() == count {
            metrics.entries.report(warmup, entry_offer_limit);
            eprintln!(
                "comparison initial_world_occupants={} players={count}",
                world_occupants(&peers)
            );
            metrics.entry_reported = true;
        }
        if peers.iter().all(Peer::ready) {
            let ready_at = *world_ready_at.get_or_insert_with(|| {
                eprintln!(
                    "comparison inventory entry_ready players={count} world_ready_ms={}",
                    elapsed.as_millis(),
                );
                elapsed
            });
            if peers.iter().all(Peer::encounter_ready)
                || (seed.is_some() && elapsed.saturating_sub(ready_at) >= Duration::from_secs(15))
            {
                // The timed traffic test measures the encounters the world
                // actually supplies. Keep the strict comparator gate above
                // for the original fixed-seat workload.
                break ready_at;
            }
        }
        if elapsed >= warmup_limit {
            report_encounter_readiness(&peers);
        }
        assert!(
            elapsed < warmup_limit,
            "comparison entry or encounter readiness timed out at {:?}",
            peers
                .iter()
                .find(|peer| !peer.ready() || !peer.encounter_ready())
                .map(|peer| (peer.index, peer.phase, peer.wand, peer.sack))
        );
        tokio::time::sleep(PACE).await;
    };
    if with_gameplay {
        report_encounter_readiness(&peers);
        if seed.is_some() {
            let seats = plan::assigned_roles(count, encounter_plan.as_ref());
            let missing = peers.iter().filter(|peer| !peer.encounter_ready()).count();
            eprintln!("comparison combat_readiness assigned={seats} missing={missing}");
            assert!(missing < seats, "no live combat targets after warmup");
        }
    }
    if with_occupancy {
        for peer in &mut peers {
            peer.reset_ping_schedule();
        }
    }
    witnesses.reset_counts();
    let window = match workload {
        Workload::Entry => Duration::from_secs(15),
        Workload::Carried => WAVE * 3,
        Workload::Gameplay if seed.is_some() => Duration::from_secs(60),
        Workload::Gameplay => Duration::from_secs(45),
    };
    let start = Instant::now();
    let warmup_duration = start.duration_since(warmup);
    eprintln!(
        "comparison inventory world_start players={count} warmup_ms={} world_ready_ms={} encounter_wait_ms={}",
        warmup_duration.as_millis(),
        world_ready.as_millis(),
        warmup_duration.saturating_sub(world_ready).as_millis(),
    );
    let cleanup_limit = window + Duration::from_secs(18);
    let steady_window = match workload {
        Workload::Entry => window,
        _ => steady_before_relog(count),
    };
    let mut steady_occupancy = Occupancy::default();
    let mut mixed_occupancy = Occupancy::default();
    let mut steady_ping_responders = 0;
    let mut cohort_ping_confirmed = false;
    let mut workload_end_logged = false;
    let mut minute_coverage = None;
    while start.elapsed() < cleanup_limit {
        let elapsed = start.elapsed();
        if elapsed >= window && !workload_end_logged {
            eprintln!(
                "comparison inventory workload_end elapsed_ms={}",
                elapsed.as_millis()
            );
            if with_gameplay {
                let witness = witnesses.summary();
                eprintln!(
                    "comparison movement_witness_result motion_actors={} motion_updates={} position_actors={} position_updates={}",
                    witness.motion_actors,
                    witness.motion_updates,
                    witness.position_actors,
                    witness.position_updates,
                );
            }
            if seed.is_some() {
                minute_coverage = Some(minute::report(&peers, &metrics));
                report_gameplay(&peers);
            }
            workload_end_logged = true;
        }
        for peer in &mut peers {
            peer.receive(target, &mut metrics, &mut witnesses);
            peer.offer(target, elapsed, window, count >= 100, &mut metrics);
        }
        if with_occupancy && elapsed < window {
            let occupants = world_occupants(&peers);
            mixed_occupancy.observe(occupants);
            if elapsed < steady_window {
                steady_occupancy.observe(occupants);
                steady_ping_responders = peers.iter().filter(|peer| peer.saw_ping_response).count();
                if !cohort_ping_confirmed && steady_ping_responders == count {
                    eprintln!(
                        "comparison cohort_ping_confirmed responders={count} elapsed_ms={}",
                        elapsed.as_millis(),
                    );
                    cohort_ping_confirmed = true;
                }
            }
        }
        if elapsed >= window && !peers.iter().any(Peer::has_pending) {
            break;
        }
        tokio::time::sleep(PACE).await;
    }
    eprintln!(
        "comparison inventory reply_drain elapsed_ms={} remaining={}",
        start.elapsed().as_millis(),
        peers.iter().filter(|peer| peer.has_pending()).count()
    );
    if with_occupancy {
        eprintln!(
            "comparison world_occupants source=entry_and_logoff_receipts steady_ms={} steady_min={} steady_peak={} steady_ping_responders={steady_ping_responders} mixed_min={} mixed_peak={}",
            steady_window.as_millis(),
            steady_occupancy.minimum(),
            steady_occupancy.peak,
            mixed_occupancy.minimum(),
            mixed_occupancy.peak,
        );
    }
    if with_gameplay {
        report_gameplay(&peers);
    }
    for peer in &peers {
        if !peer.moves() {
            continue;
        }
        eprintln!(
            "comparison inventory_owner index={} actor={} item={} sack={} expected_container={} receipts={}",
            peer.index,
            peer.actor(),
            peer.wand.unwrap(),
            peer.sack.unwrap(),
            if peer.in_sack {
                peer.sack.unwrap()
            } else {
                peer.actor()
            },
            peer.receipts,
        );
    }
    if workload != Workload::Entry {
        let p95 = metrics.p95();
        eprintln!(
            "comparison inventory_result players={count} offered={} sent={} bag_receipts={} main_receipts={} rejected={} timed_out={} late_receipts={} skipped={} receipt_p95_ms={}",
            metrics.offered,
            metrics.sent,
            metrics.bag_receipts,
            metrics.main_receipts,
            metrics.rejected,
            metrics.timed_out,
            metrics.late_receipts,
            metrics.skipped,
            p95,
        );
    }
    let drain = Instant::now();
    // Final stock LogOff is outside the gameplay window. The pinned ACE
    // logout animation takes about six seconds for each admitted wave.
    let waves = count.div_ceil(stage_slots) as u64;
    let drain_limit = Duration::from_secs(120.max(8 * waves));
    while peers.iter().any(|peer| peer.phase != Phase::Done) {
        let mut leaving = peers
            .iter()
            .filter(|peer| peer.phase == Phase::Logoff)
            .count();
        for peer in &mut peers {
            if peer.phase == Phase::Active && leaving < stage_slots {
                peer.log_off(target);
                leaving += 1;
            }
            peer.receive(target, &mut metrics, &mut witnesses);
        }
        let completed = peers
            .iter()
            .filter(|peer| peer.phase == Phase::Done)
            .count();
        assert!(
            drain.elapsed() < drain_limit,
            "comparison final LogOff reached {completed}/{count} roster returns before its cleanup deadline"
        );
        tokio::time::sleep(PACE).await;
    }
    eprintln!(
        "comparison final_logoff_result completed={count} elapsed_ms={}",
        drain.elapsed().as_millis(),
    );
    let (replayed, unavailable) = peers
        .iter()
        .map(|peer| peer.roster.wire.retransmission_counts())
        .fold((0, 0), |sum, count| (sum.0 + count.0, sum.1 + count.1));
    eprintln!(
        "comparison client_transport retransmitted={replayed} unavailable_retransmissions={unavailable} transition_time_syncs={}",
        metrics.transition_time_syncs,
    );
    if seed.is_some() {
        minute_coverage.expect("missing minute cutoff").verify();
    }
    if workload != Workload::Entry {
        assert!(metrics.bag_receipts > 0 && metrics.main_receipts > 0);
    }
    if workload == Workload::Entry || (with_gameplay && count > 100) {
        assert_eq!(steady_occupancy.minimum(), count);
        assert_eq!(steady_ping_responders, count);
    }
    if with_gameplay {
        eprintln!(
            "comparison mixed_relog_result offered={} roster_returned={} reentered={} pending={} reentry_p95_ms={}",
            metrics.relog_offered,
            metrics.relog_returned,
            metrics.relog_ms.len(),
            metrics.relog_offered - metrics.relog_ms.len(),
            percentile_95(&mut metrics.relog_ms),
        );
    }
}

fn steady_before_relog(players: usize) -> Duration {
    Duration::from_secs(if players > 100 { 15 } else { 11 })
}

fn world_occupants(peers: &[Peer]) -> usize {
    peers.iter().filter(|peer| peer.in_world).count()
}

#[derive(Default)]
struct Occupancy {
    min: Option<usize>,
    peak: usize,
}

impl Occupancy {
    fn observe(&mut self, count: usize) {
        self.min = Some(self.min.map_or(count, |previous| previous.min(count)));
        self.peak = self.peak.max(count);
    }

    fn minimum(&self) -> usize {
        self.min.unwrap_or_default()
    }
}

fn report_encounter_readiness(peers: &[Peer]) {
    for peer in peers {
        if let Some(status) = peer.gameplay.as_ref().and_then(Gameplay::encounter_status) {
            eprintln!(
                "comparison encounter_ready index={} phase={:?} creates={} decode_failures={} {status}",
                peer.index, peer.phase, peer.world_creates, peer.world_create_decode_failures,
            );
        }
    }
}

fn report_gameplay(peers: &[Peer]) {
    let mut stats = Stats::default();
    let mut targets = BTreeSet::new();
    let mut corpses = BTreeSet::new();
    for peer in peers {
        let Some(gameplay) = &peer.gameplay else {
            continue;
        };
        stats.movement_offers += gameplay.stats.movement_offers;
        stats.movement_sent += gameplay.stats.movement_sent;
        stats.movement_updates += gameplay.stats.movement_updates;
        stats.autonomous_position_offers += gameplay.stats.autonomous_position_offers;
        stats.autonomous_position_sent += gameplay.stats.autonomous_position_sent;
        stats.attack_offers += gameplay.stats.attack_offers;
        stats.attack_sent += gameplay.stats.attack_sent;
        stats.attack_responses += gameplay.stats.attack_responses;
        stats.retaliations += gameplay.stats.retaliations;
        stats.kill_notices += gameplay.stats.kill_notices;
        stats.open_offers += gameplay.stats.open_offers;
        stats.open_sent += gameplay.stats.open_sent;
        stats.open_receipts += gameplay.stats.open_receipts;
        stats.open_rejections += gameplay.stats.open_rejections;
        stats.open_timeouts += gameplay.stats.open_timeouts;
        stats.take_offers += gameplay.stats.take_offers;
        stats.take_sent += gameplay.stats.take_sent;
        stats.take_receipts += gameplay.stats.take_receipts;
        stats.take_rejections += gameplay.stats.take_rejections;
        stats.take_timeouts += gameplay.stats.take_timeouts;
        stats.take_sent_during_drain += gameplay.stats.take_sent_during_drain;
        stats.unexpected_contents += gameplay.stats.unexpected_contents;
        stats.unidentified_tokens += gameplay.stats.unidentified_tokens;
        targets.extend(gameplay.targets.iter().copied());
        corpses.extend(gameplay.corpses.iter().copied());
        for (item, owner) in &gameplay.looted {
            eprintln!(
                "comparison corpse_loot_owner index={} actor={} item={item} expected_container={owner}",
                peer.index,
                peer.actor(),
            );
        }
    }
    eprintln!(
        "comparison gameplay_result movement_offered={} movement_sent={} movement_updates={} autonomous_position_offered={} autonomous_position_sent={} attack_offered={} attack_sent={} attack_responses={} retaliations={} kill_notices={} targets={} corpses={}",
        stats.movement_offers,
        stats.movement_sent,
        stats.movement_updates,
        stats.autonomous_position_offers,
        stats.autonomous_position_sent,
        stats.attack_offers,
        stats.attack_sent,
        stats.attack_responses,
        stats.retaliations,
        stats.kill_notices,
        targets.len(),
        corpses.len(),
    );
    eprintln!(
        "comparison corpse_loot_result open_offered={} open_sent={} open_receipts={} open_rejections={} open_late={} unexpected_contents={} unidentified_tokens={} take_offered={} take_sent={} take_receipts={} take_rejections={} take_late={} take_sent_during_drain={}",
        stats.open_offers,
        stats.open_sent,
        stats.open_receipts,
        stats.open_rejections,
        stats.open_timeouts,
        stats.unexpected_contents,
        stats.unidentified_tokens,
        stats.take_offers,
        stats.take_sent,
        stats.take_receipts,
        stats.take_rejections,
        stats.take_timeouts,
        stats.take_sent_during_drain,
    );
}

#[derive(Default)]
struct Results {
    offered: usize,
    sent: usize,
    bag_receipts: usize,
    main_receipts: usize,
    rejected: usize,
    timed_out: usize,
    late_receipts: usize,
    skipped: usize,
    latency_ms: Vec<u128>,
    entries: InitialEntryResults,
    entry_reported: bool,
    relog_offered: usize,
    relog_returned: usize,
    relog_ms: Vec<u128>,
    transition_time_syncs: u64,
}

#[derive(Default)]
struct InitialEntryResults {
    first_selected: Option<Instant>,
    last_selected: Option<Instant>,
    last_entered: Option<Instant>,
    latencies: Vec<u128>,
}

impl InitialEntryResults {
    fn select(&mut self, now: Instant) {
        self.first_selected.get_or_insert(now);
        self.last_selected = Some(now);
    }

    fn enter(&mut self, selected: Instant, entered: Instant) {
        self.last_entered = Some(entered);
        self.latencies
            .push(entered.duration_since(selected).as_millis());
    }

    fn report(&mut self, admission_start: Instant, offer_limit: usize) {
        let first = self.first_selected.expect("initial selections began");
        let last = self.last_selected.expect("initial selections completed");
        let entered = self.last_entered.expect("initial entries completed");
        let p95 = percentile_95(&mut self.latencies);
        let p50 = self.latencies[self.latencies.len().div_ceil(2) - 1];
        eprintln!(
            "comparison initial_entry_result entered={} offer_limit={offer_limit} first_select_ms={} select_span_ms={} all_selected_to_entry_ms={} first_select_to_all_entered_ms={} select_to_entered_p50_ms={p50} select_to_entered_p95_ms={p95} select_to_entered_max_ms={}",
            self.latencies.len(),
            first.duration_since(admission_start).as_millis(),
            last.duration_since(first).as_millis(),
            entered.duration_since(last).as_millis(),
            entered.duration_since(first).as_millis(),
            self.latencies.last().unwrap(),
        );
    }
}

impl Results {
    fn p95(&mut self) -> u128 {
        percentile_95(&mut self.latency_ms)
    }
}

fn percentile_95(samples: &mut [u128]) -> u128 {
    samples.sort_unstable();
    let rank = samples.len().saturating_mul(95).div_ceil(100);
    samples.get(rank.saturating_sub(1)).copied().unwrap_or(0)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Phase {
    Waiting,
    Ready,
    SelectReady,
    Enter,
    Active,
    Logoff,
    Done,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PingKind {
    Warmup,
    Steady,
}

struct Move {
    began: Instant,
    to_bag: bool,
    destination: u32,
    late: bool,
}

struct Peer {
    index: usize,
    roster: RosterPeer,
    phase: Phase,
    next_transition_time_sync: Instant,
    sequence: u32,
    wand: Option<u32>,
    sack: Option<u32>,
    initial_objects: usize,
    inventory_role: bool,
    initial_in_sack: bool,
    in_sack: bool,
    round: u32,
    next_ping: Duration,
    pending_ping: Option<PingKind>,
    saw_ping_response: bool,
    receipts: usize,
    pending: Option<Move>,
    logoff: bool,
    roster_returned: bool,
    in_world: bool,
    initial_selected_at: Option<Instant>,
    gameplay: Option<Gameplay>,
    minute: Option<minute::Traffic>,
    world_creates: usize,
    world_create_decode_failures: usize,
    relog_at: Option<Duration>,
    reentry_started: Option<Instant>,
}

impl Peer {
    fn new(
        (index, roster): (usize, RosterPeer),
        workload: Workload,
        players: usize,
        plan: Option<&plan::EncounterPlan>,
    ) -> Self {
        let with_gameplay = workload == Workload::Gameplay;
        let combat = index % 4 == 0 && index / 4 < plan::assigned_roles(players, plan);
        let anchor = plan
            .and_then(|plan| plan.seat(index))
            .map(|seat| seat.anchor);
        let relog_spacing = (players / 4).saturating_sub(1).max(24) as u64;
        Self {
            index,
            roster,
            phase: Phase::Waiting,
            next_transition_time_sync: Instant::now(),
            sequence: 0,
            wand: None,
            sack: None,
            initial_objects: 0,
            inventory_role: workload != Workload::Entry && index % 4 == 1,
            initial_in_sack: false,
            in_sack: false,
            round: 0,
            next_ping: Duration::from_millis((index as u64 * 97) % 2000),
            pending_ping: None,
            saw_ping_response: false,
            receipts: 0,
            pending: None,
            logoff: false,
            roster_returned: false,
            in_world: false,
            initial_selected_at: None,
            minute: None,
            gameplay: with_gameplay.then(|| Gameplay::new(index, combat, anchor)),
            world_creates: 0,
            world_create_decode_failures: 0,
            relog_at: (with_gameplay && index % 4 == 3).then(|| {
                steady_before_relog(players)
                    + Duration::from_millis((index / 4) as u64 * 8_400 / relog_spacing)
            }),
            reentry_started: None,
        }
    }

    fn actor(&self) -> u32 {
        self.roster.actor.unwrap()
    }

    fn moves(&self) -> bool {
        self.inventory_role
    }

    fn ready(&self) -> bool {
        self.phase == Phase::Active
            && (!self.moves() || self.wand.zip(self.sack).is_some())
            && self.gameplay.as_ref().is_none_or(Gameplay::ready)
    }

    fn encounter_ready(&self) -> bool {
        self.gameplay.as_ref().is_none_or(Gameplay::encounter_ready)
    }

    fn reset_ping_schedule(&mut self) {
        self.next_ping = Duration::from_millis((self.index as u64 * 97) % 2000);
        self.saw_ping_response = false;
    }

    fn ping_due(&mut self, target: ComparisonTarget, elapsed: Duration, kind: PingKind) {
        if elapsed >= self.next_ping
            && let Some(pending) =
                minute::next_probe(self.minute.is_some(), self.pending_ping, kind)
        {
            self.action(target, GameActionType::PingRequest, &[]);
            self.pending_ping = Some(pending);
            self.next_ping = elapsed + Duration::from_secs(2);
        }
    }

    fn has_pending(&self) -> bool {
        self.pending.is_some()
            || self.gameplay.as_ref().is_some_and(Gameplay::loot_pending)
            || self.reentry_started.is_some()
    }

    fn send_opcode(&mut self, target: ComparisonTarget, opcode: Op) {
        self.roster.send(target, 9, &opcode.0.to_le_bytes());
    }

    fn begin_transition(&mut self, phase: Phase) {
        self.phase = phase;
        // Spread the first control packet for a cohort that changed phase in one poll.
        let offset = Duration::from_millis((self.index as u64 * 97) % 250);
        self.next_transition_time_sync = Instant::now() + TRANSITION_TIME_SYNC_INTERVAL + offset;
    }

    fn select(&mut self, target: ComparisonTarget, metrics: &mut Results) {
        let mut select = Writer::new();
        select.u32(Op::CharacterEnterWorld.0);
        select.u32(self.actor());
        select.string16(&self.roster.account).unwrap();
        if self.reentry_started.is_none() {
            let now = Instant::now();
            metrics.entries.select(now);
            self.initial_selected_at = Some(now);
        }
        self.roster.send(target, 9, &select.into_bytes());
        self.initial_objects = 0;
        self.begin_transition(Phase::Enter);
    }

    fn log_off(&mut self, target: ComparisonTarget) {
        self.logoff = false;
        self.roster_returned = false;
        self.pending_ping = None;
        self.send_opcode(target, Op::CharacterLogOff);
        self.begin_transition(Phase::Logoff);
    }

    fn action(&mut self, target: ComparisonTarget, action: GameActionType, payload: &[u8]) {
        self.sequence += 1;
        let message = GameActionEnvelope {
            sequence: self.sequence,
            action,
            payload,
        }
        .encode(128)
        .unwrap();
        self.roster.send(target, 3, &message);
    }

    fn receive(
        &mut self,
        target: ComparisonTarget,
        metrics: &mut Results,
        witnesses: &mut MovementWitnesses,
    ) {
        if self.phase == Phase::Done {
            return;
        }
        self.roster.wire.drain_packets(
            target.client,
            target.server,
            target.began.elapsed().as_millis() as u64,
            true,
        );
        match self.phase {
            Phase::Waiting => self.roster.wire.messages.clear(),
            Phase::Ready => {
                if self.roster.wire.messages.iter().any(|message| {
                    message.queue == 9
                        && message
                            .bytes
                            .starts_with(&Op::CharacterEnterWorldServerReady.0.to_le_bytes())
                }) {
                    self.phase = Phase::SelectReady;
                }
                self.roster.wire.messages.clear();
            }
            Phase::SelectReady => self.roster.wire.messages.clear(),
            Phase::Enter => {
                let messages = std::mem::take(&mut self.roster.wire.messages);
                for message in &messages[self.initial_objects..] {
                    self.observe_world(&message.bytes, witnesses);
                }
                self.initial_objects = messages.len();
                self.roster.wire.messages = messages;
                if self.roster.wire.has_entry_packets(self.actor(), 0) {
                    if let Some(started) = self.reentry_started.take() {
                        metrics.relog_ms.push(started.elapsed().as_millis());
                    } else if let Some(selected) = self.initial_selected_at.take() {
                        metrics.entries.enter(selected, Instant::now());
                    }
                    self.sequence = 0;
                    self.action(target, GameActionType::LoginComplete, &[]);
                    self.in_world = true;
                    self.phase = Phase::Active;
                    self.roster.wire.messages.clear();
                }
            }
            Phase::Active => {
                for message in std::mem::take(&mut self.roster.wire.messages) {
                    self.acknowledge_transit(target, &message.bytes);
                    self.observe_world(&message.bytes, witnesses);
                    self.receive_move(&message.bytes, metrics);
                    if let Some(kind) = self.pending_ping
                        && message.bytes.starts_with(&Op::GameEvent.0.to_le_bytes())
                        && GameEventEnvelope::decode(&message.bytes, 4096).is_ok_and(|event| {
                            event.object_id == self.actor()
                                && event.event == GameEventType::PingResponse
                        })
                    {
                        self.pending_ping = None;
                        self.saw_ping_response |= kind == PingKind::Steady;
                    }
                }
            }
            Phase::Logoff => {
                for message in std::mem::take(&mut self.roster.wire.messages) {
                    if !self.logoff {
                        self.acknowledge_transit(target, &message.bytes);
                    }
                    if message.queue != 9 {
                        continue;
                    }
                    let Ok(opcode) = Reader::new(&message.bytes).u32().map(Op) else {
                        continue;
                    };
                    match opcode {
                        Op::CharacterLogOff => {
                            self.logoff = true;
                            self.in_world = false;
                        }
                        Op::CharacterList => self.roster_returned = true,
                        _ => {}
                    }
                }
                if self.logoff && self.roster_returned {
                    if self.reentry_started.is_some() {
                        metrics.relog_returned += 1;
                        self.select(target, metrics);
                    } else {
                        self.roster
                            .wire
                            .disconnect_from(target.client, self.roster.wire.session_id().unwrap());
                        self.phase = Phase::Done;
                    }
                }
            }
            Phase::Done => unreachable!("completed peers stop receiving"),
        }
        if matches!(self.phase, Phase::Ready | Phase::Enter | Phase::Logoff) {
            let now = Instant::now();
            if now >= self.next_transition_time_sync {
                // A control sequence exposes a lost final request to the existing NAK path.
                let session = self.roster.wire.session_id().unwrap();
                self.roster.wire.send_time_sync_to(
                    target.client,
                    session,
                    now.duration_since(target.began).as_secs_f64(),
                );
                self.next_transition_time_sync = now + TRANSITION_TIME_SYNC_INTERVAL;
                metrics.transition_time_syncs += 1;
            }
        }
    }

    fn observe_world(&mut self, bytes: &[u8], witnesses: &mut MovementWitnesses) {
        let actor = self.actor();
        if bytes.starts_with(&Op::ObjectCreate.0.to_le_bytes()) {
            self.world_creates += 1;
            let Some(object) = object_header::created(bytes) else {
                self.world_create_decode_failures += 1;
                return;
            };
            if let Some(traffic) = &mut self.minute {
                traffic.created(&object, actor);
            }
            witnesses.observe_created(actor, &object);
            if self.moves() && self.round == 0 {
                match object.class {
                    STARTER_WAND => {
                        self.wand = Some(object.id);
                        self.initial_in_sack =
                            object.container.is_some_and(|parent| parent != actor);
                        self.in_sack = self.initial_in_sack;
                    }
                    STARTER_SACK => self.sack = Some(object.id),
                    _ => {}
                }
            }
            if let Some(gameplay) = self.gameplay.as_mut() {
                gameplay.observe_created(actor, &object);
            }
        } else {
            if let Some(traffic) = &mut self.minute {
                traffic.observe(bytes, actor);
            }
            witnesses.observe(actor, bytes);
            if let Some(gameplay) = self.gameplay.as_mut() {
                gameplay.observe(actor, bytes);
            }
        }
    }

    fn receive_move(&mut self, bytes: &[u8], metrics: &mut Results) {
        let Some(pending) = self.pending.as_ref() else {
            return;
        };
        let Ok(event) = GameEventEnvelope::decode(bytes, 4096) else {
            return;
        };
        let mut payload = Reader::new(event.payload);
        if event.object_id != self.actor() || payload.u32().ok() != self.wand {
            return;
        }
        if event.event == GameEventType::InventoryServerSaveFailed {
            self.pending = None;
            metrics.rejected += 1;
        } else if event.event == GameEventType::InventoryPutObjInContainer
            && payload.u32() == Ok(pending.destination)
            && payload.u32() == Ok(0)
        {
            self.in_sack = pending.to_bag;
            self.receipts += 1;
            metrics.bag_receipts += usize::from(self.in_sack);
            metrics.main_receipts += usize::from(!self.in_sack);
            metrics.latency_ms.push(pending.began.elapsed().as_millis());
            metrics.late_receipts += usize::from(pending.late);
            self.pending = None;
        }
    }

    fn offer(
        &mut self,
        target: ComparisonTarget,
        elapsed: Duration,
        window: Duration,
        leave_in_sack: bool,
        metrics: &mut Results,
    ) {
        if self.phase != Phase::Active {
            return;
        }
        if elapsed < window && self.relog_at.is_some_and(|due| elapsed >= due) {
            self.relog_at = None;
            self.reentry_started = Some(Instant::now());
            self.log_off(target);
            metrics.relog_offered += 1;
            return;
        }
        if elapsed < window {
            self.ping_due(target, elapsed, PingKind::Steady);
            if let Some(traffic) = &mut self.minute
                && let Some(payload) = traffic.speech(elapsed, self.index)
            {
                self.action(target, GameActionType::Talk, &payload);
            }
        }
        let actor = self.actor();
        let gameplay_action = self.gameplay.as_mut().and_then(|game| {
            if elapsed < window {
                game.offer(actor, elapsed)
            } else {
                game.drain_loot(actor, elapsed)
            }
        });
        if let Some((action, payload)) = gameplay_action {
            self.action(target, action, &payload);
        }
        if let Some(pending) = &mut self.pending
            && !pending.late
            && pending.began.elapsed() >= RESPONSE_LIMIT
        {
            pending.late = true;
            metrics.timed_out += 1;
        }
        if elapsed >= window {
            return;
        }
        // Smaller smoke cohorts finish where they started. The full workload
        // leaves some wands in sacks for the post-LogOff database check.
        let waves = 2 + u32::from(leave_in_sack && (self.index / 4).is_multiple_of(2));
        let offset = Duration::from_millis(200 + (self.index as u64 * 19) % 650);
        if !self.moves() {
            return;
        }
        if let Some(traffic) = &mut self.minute {
            if !traffic.item_due(elapsed) {
                return;
            }
        } else if self.round >= waves || elapsed < WAVE * self.round + offset {
            return;
        }
        let to_bag = self.round.is_multiple_of(2) != self.initial_in_sack;
        self.round += 1;
        metrics.offered += 1;
        if self.pending.is_some() || self.in_sack == to_bag {
            metrics.skipped += 1;
            return;
        }
        let destination = if to_bag {
            self.sack.unwrap()
        } else {
            self.actor()
        };
        let payload = [
            self.wand.unwrap().to_le_bytes(),
            destination.to_le_bytes(),
            0u32.to_le_bytes(),
        ]
        .concat();
        self.action(target, GameActionType::PutItemInContainer, &payload);
        self.pending = Some(Move {
            began: Instant::now(),
            to_bag,
            destination,
            late: false,
        });
        metrics.sent += 1;
    }
}
