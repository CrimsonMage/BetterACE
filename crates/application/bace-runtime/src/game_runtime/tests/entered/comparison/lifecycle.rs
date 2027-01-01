//! A common wire-only workload for measuring the two server processes separately.
use super::*;
use bace_wire::{
    GameActionEnvelope, GameEventEnvelope,
    opcode::{GameActionType, GameEventType},
};

#[tokio::test]
#[ignore = "requires preseeded synthetic characters on an isolated comparison server"]
async fn compare_world_entry_ping_and_relog_over_udp() {
    let target = ComparisonTarget::from_env();
    let count = comparison_count();
    let seconds =
        std::env::var("BACE_COMPARE_SECONDS").map_or(120, |value| value.parse::<u64>().unwrap());
    assert!((15..=3600).contains(&seconds));
    let mut fixed_relogs = std::env::var("BACE_COMPARE_RELOG_INTERVAL_MS")
        .ok()
        .map(|value| FixedRelogs::new(value.parse().unwrap(), count));
    let mut peers: Vec<_> = comparison_rosters(target, count, None)
        .await
        .into_iter()
        .enumerate()
        .map(|(index, roster)| WorldPeer::new(roster, index))
        .collect();
    let warmup = Instant::now();
    let mut metrics = Results::default();
    loop {
        let mut busy = peers
            .iter()
            .filter(|peer| matches!(peer.phase, Phase::Ready | Phase::Enter))
            .count();
        for peer in &mut peers {
            if peer.phase == Phase::Waiting && busy < 4 {
                peer.begin(target);
                busy += 1;
            }
            peer.receive(target, &mut metrics);
        }
        if peers.iter().all(|peer| peer.phase == Phase::Active) {
            break;
        }
        assert!(
            warmup.elapsed() < Duration::from_secs(1200),
            "comparison world admission timed out"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let run = Instant::now();
    eprintln!(
        "comparison world_start players={count} seconds={seconds} warmup_ms={}",
        warmup.elapsed().as_millis()
    );
    while run.elapsed() < Duration::from_secs(seconds) {
        let relog_offer = fixed_relogs
            .as_mut()
            .and_then(|pace| pace.offer(run.elapsed()));
        metrics.fixed_logoff_offers += usize::from(relog_offer.is_some());
        let mut busy = peers
            .iter()
            .filter(|peer| peer.phase != Phase::Active)
            .count();
        for peer in &mut peers {
            peer.receive(target, &mut metrics);
            if peer.phase != Phase::Active || peer.ping.is_some() {
                continue;
            }
            let due = peer.next_action <= Instant::now();
            let relog = if fixed_relogs.is_some() {
                relog_offer == Some(peer.index)
            } else {
                due && peer.index % 4 == 3
            };
            if relog && busy < 4 {
                peer.send(target, 9, &Op::CharacterLogOff.0.to_le_bytes());
                peer.phase = Phase::Logoff;
                peer.changed = Instant::now();
                busy += 1;
                metrics.logoffs += 1;
            } else if due {
                peer.action(target, GameActionType::PingRequest);
                peer.ping = Some(Instant::now());
                peer.next_action = Instant::now() + Duration::from_secs(2);
            }
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let drain = Instant::now();
    while peers
        .iter()
        .any(|peer| peer.phase != Phase::Active || peer.ping.is_some())
    {
        for peer in &mut peers {
            peer.receive(target, &mut metrics);
        }
        assert!(
            drain.elapsed() < Duration::from_secs(45),
            "comparison workload receipts did not drain"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    eprintln!(
        "comparison result players={count} ping_receipts={} ping_p95_ms={} entries={} entry_p95_ms={} logoffs={} reentries={}",
        metrics.pings.len(),
        p95(&mut metrics.pings),
        metrics.entries.len(),
        p95(&mut metrics.entries),
        metrics.logoffs,
        metrics.reentries,
    );
    if fixed_relogs.is_some() {
        eprintln!(
            "comparison fixed logoff offers={}",
            metrics.fixed_logoff_offers
        );
    }
    assert!(!metrics.pings.is_empty() && metrics.reentries > 0);
    for peer in &mut peers {
        peer.roster
            .wire
            .disconnect_from(target.client, peer.roster.wire.session_id().unwrap());
    }
}

fn p95(samples: &mut [u128]) -> u128 {
    samples.sort_unstable();
    samples
        .get(
            samples
                .len()
                .saturating_mul(95)
                .div_ceil(100)
                .saturating_sub(1),
        )
        .copied()
        .unwrap_or_default()
}

#[derive(Default)]
struct Results {
    entries: Vec<u128>,
    pings: Vec<u128>,
    logoffs: usize,
    reentries: usize,
    fixed_logoff_offers: usize,
}

struct FixedRelogs {
    interval: Duration,
    next: Duration,
    count: usize,
    peer: usize,
}

impl FixedRelogs {
    fn new(interval_ms: u64, count: usize) -> Self {
        assert!((100..=60_000).contains(&interval_ms));
        assert!(count >= 4);
        let interval = Duration::from_millis(interval_ms);
        Self {
            interval,
            next: interval,
            count,
            peer: 3,
        }
    }

    fn offer(&mut self, elapsed: Duration) -> Option<usize> {
        if self.next > elapsed {
            return None;
        }
        let peer = self.peer;
        self.peer = if peer + 4 < self.count { peer + 4 } else { 3 };
        self.next += self.interval;
        Some(peer)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Waiting,
    Ready,
    Enter,
    Active,
    Logoff,
}

struct WorldPeer {
    roster: RosterPeer,
    index: usize,
    phase: Phase,
    changed: Instant,
    next_action: Instant,
    reentering: bool,
    sequence: u32,
    ping: Option<Instant>,
}

impl WorldPeer {
    fn new(roster: RosterPeer, index: usize) -> Self {
        Self {
            roster,
            index,
            phase: Phase::Waiting,
            changed: Instant::now(),
            next_action: Instant::now(),
            reentering: false,
            sequence: 0,
            ping: None,
        }
    }

    fn send(&mut self, target: ComparisonTarget, queue: u16, bytes: &[u8]) {
        self.roster.send(target, queue, bytes);
    }

    fn action(&mut self, target: ComparisonTarget, action: GameActionType) {
        self.sequence += 1;
        let bytes = GameActionEnvelope {
            sequence: self.sequence,
            action,
            payload: &[],
        }
        .encode(128)
        .unwrap();
        self.send(target, 3, &bytes);
    }

    fn begin(&mut self, target: ComparisonTarget) {
        self.send(target, 9, &Op::CharacterEnterWorldRequest.0.to_le_bytes());
        self.phase = Phase::Ready;
        self.changed = Instant::now();
    }

    fn select(&mut self, target: ComparisonTarget) {
        let mut request = Writer::new();
        request.u32(Op::CharacterEnterWorld.0);
        request.u32(self.roster.actor.unwrap());
        request.string16(&self.roster.account).unwrap();
        self.send(target, 9, &request.into_bytes());
        self.roster.wire.messages.clear();
        self.phase = Phase::Enter;
    }

    fn receive(&mut self, target: ComparisonTarget, metrics: &mut Results) {
        self.roster.wire.drain_packets(
            target.client,
            target.server,
            target.began.elapsed().as_millis() as u64,
            true,
        );
        let wire = &self.roster.wire;
        let has = |op: Op| {
            wire.messages
                .iter()
                .any(|message| message.queue == 9 && message.bytes.starts_with(&op.0.to_le_bytes()))
        };
        match self.phase {
            Phase::Ready if has(Op::CharacterEnterWorldServerReady) => self.select(target),
            Phase::Enter if wire.has_entry_packets(self.roster.actor.unwrap(), 0) => {
                metrics.entries.push(self.changed.elapsed().as_millis());
                if self.reentering {
                    metrics.reentries += 1;
                }
                self.sequence = 0;
                self.action(target, GameActionType::LoginComplete);
                self.phase = Phase::Active;
                self.next_action =
                    Instant::now() + Duration::from_millis(500 + (self.index as u64 * 97) % 2000);
                if self.reentering {
                    // Give a reentered player time to exercise the active path.
                    self.next_action += Duration::from_secs(8);
                }
                self.roster.wire.messages.clear();
            }
            Phase::Logoff if has(Op::CharacterLogOff) && has(Op::CharacterList) => {
                self.reentering = true;
                self.select(target);
            }
            Phase::Active => {
                if let Some(start) = self.ping
                    && wire.messages.iter().any(|message| {
                        GameEventEnvelope::decode(&message.bytes, 1024).is_ok_and(|event| {
                            event.object_id == self.roster.actor.unwrap()
                                && event.event == GameEventType::PingResponse
                        })
                    })
                {
                    self.ping = None;
                    metrics.pings.push(start.elapsed().as_millis());
                }
                self.roster.wire.messages.clear();
            }
            _ => {}
        }
        if matches!(self.phase, Phase::Ready | Phase::Enter | Phase::Logoff) {
            assert!(
                self.changed.elapsed() < Duration::from_secs(90),
                "comparison peer {} held during {:?}",
                self.roster.account,
                self.phase
            );
        }
    }
}
