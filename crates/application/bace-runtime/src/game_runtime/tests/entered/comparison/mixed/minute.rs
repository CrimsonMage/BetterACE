//! Opt-in one-minute workload. Seeded jitter changes timing without changing
//! the authenticated session, combat seat assignment or simulation authority.
use super::*;

// A transitional session can drop a ping without a response. Keep the
// two-second cadence during the minute. PingResponse has no request ID, so
// consume the first reply as warmup if a warmup ping was still outstanding.
pub(super) fn next_probe(
    minute: bool,
    pending: Option<PingKind>,
    phase: PingKind,
) -> Option<PingKind> {
    match pending {
        None => Some(phase),
        Some(previous) if minute && phase == PingKind::Steady => Some(previous),
        Some(_) => None,
    }
}

impl Peer {
    // See the authenticated PlayerTeleport / LoginComplete exchange in
    // entered/academy_jonathan.rs. A respawn can cross a LogOff in flight.
    pub(super) fn acknowledge_transit(&mut self, target: ComparisonTarget, bytes: &[u8]) {
        if self.minute.is_some() && is_teleport(bytes) {
            self.action(target, GameActionType::LoginComplete, &[]);
            eprintln!("comparison teleport_ready index={}", self.index);
        }
    }
}

fn is_teleport(bytes: &[u8]) -> bool {
    bytes.len() == 8 && bytes.starts_with(&Op::PlayerTeleport.0.to_le_bytes())
}

pub(super) fn seed() -> Option<u64> {
    std::env::var("BACE_COMPARE_MINUTE_SEED")
        .ok()
        .map(|v| v.parse::<u64>().expect("decimal traffic seed"))
}

pub(super) struct Traffic {
    state: u64,
    chat_due: Duration,
    move_due: Duration,
    sent: u32,
    heard: u32,
    landblock: Option<u32>,
    creatures: BTreeSet<(u32, u32)>,
}

impl Traffic {
    fn delay(&mut self, min_ms: u64, spread: u64) -> Duration {
        self.state = self.state.wrapping_mul(6364136223846793005).wrapping_add(1);
        Duration::from_millis(min_ms + (self.state >> 16) % spread)
    }

    pub(super) fn speech(&mut self, elapsed: Duration, index: usize) -> Option<Vec<u8>> {
        if elapsed < self.chat_due {
            return None;
        }
        self.sent += 1;
        self.chat_due = elapsed + self.delay(11_000, 9_000);
        let mut payload = Writer::new();
        payload
            .string16(&format!("Load check {index} {}", self.sent))
            .unwrap();
        Some(payload.into_bytes())
    }

    pub(super) fn item_due(&mut self, elapsed: Duration) -> bool {
        if elapsed < self.move_due {
            return false;
        }
        self.move_due = elapsed + self.delay(3_500, 4_000);
        true
    }

    pub(super) fn created(&mut self, object: &object_header::CreatedObject, actor: u32) {
        let Some(pose) = object.pose else { return };
        let block = pose.cell >> 16;
        if object.id == actor {
            self.landblock = Some(block);
        }
        // ACE.Entity/Enum/ItemType.cs Creature. Exclude player GUIDs and
        // indoor cells, then deduplicate independently of observer count.
        if object.item_type & 0x10 != 0
            && object.id >> 28 != 5
            && (1..=64).contains(&(pose.cell & 0xffff))
        {
            assert!(self.creatures.len() < 4096, "creature observation capacity");
            self.creatures.insert((object.id, block));
        }
    }

    pub(super) fn observe(&mut self, bytes: &[u8], actor: u32) {
        let mut input = Reader::new(bytes);
        if matches!(
            input.u32().map(Op),
            Ok(Op::HearSpeech | Op::HearRangedSpeech)
        ) && input
            .string16(64)
            .is_ok_and(|s| s.starts_with("Load check "))
            && input.string16(100).is_ok()
            && input.u32().is_ok_and(|id| id != actor)
        {
            self.heard += 1;
        }
    }
}

pub(super) fn schedule(peers: &mut [Peer], seed: u64) {
    eprintln!("comparison minute_seed={seed}");
    for peer in peers {
        let mut timing = Traffic {
            state: seed ^ peer.index as u64,
            chat_due: Duration::ZERO,
            move_due: Duration::ZERO,
            sent: 0,
            heard: 0,
            landblock: None,
            creatures: BTreeSet::new(),
        };
        timing.chat_due = timing.delay(100, 14_000);
        timing.move_due = timing.delay(100, 4_500);
        if peer.relog_at.is_some() {
            peer.relog_at = Some(timing.delay(15_000, 28_000));
        }
        peer.minute = Some(timing);
    }
}

// Freeze coverage before the reply drain, but let all clients attempt
// normal LogOff before failing the test.
#[derive(Debug)]
pub(super) struct Coverage {
    missing: Vec<&'static str>,
}

impl Coverage {
    pub(super) fn verify(self) {
        assert!(
            self.missing.is_empty(),
            "missing minute activity: {:?}",
            self.missing
        );
    }
}

pub(super) fn report(peers: &[Peer], metrics: &Results) -> Coverage {
    let mut blocks = BTreeSet::new();
    let mut ids = BTreeSet::new();
    let mut populated = BTreeSet::new();
    let (mut sent, mut heard) = (0, 0);
    for t in peers.iter().filter_map(|p| p.minute.as_ref()) {
        blocks.extend(t.landblock);
        for &(id, block) in &t.creatures {
            ids.insert(id);
            populated.insert(block);
        }
        sent += t.sent;
        heard += t.heard;
    }
    eprintln!(
        "comparison outdoor_observations distinct_creatures={} blocks={}",
        ids.len(),
        populated.len(),
    );
    eprintln!(
        "comparison minute_result landblocks={} speech_sent={sent} other_client_deliveries={heard} inventory_sent={} bag={} main={} rejects={} timeouts={} logoffs={} returned={} reentered={}",
        blocks.len(),
        metrics.sent,
        metrics.bag_receipts,
        metrics.main_receipts,
        metrics.rejected,
        metrics.timed_out,
        metrics.relog_offered,
        metrics.relog_returned,
        metrics.relog_ms.len(),
    );
    let games = || peers.iter().filter_map(|p| p.gameplay.as_ref());
    let checks = [
        ("outdoor creatures", !ids.is_empty()),
        ("movement", games().any(|g| g.stats.movement_updates > 0)),
        ("chat delivery", heard > 0),
        ("kills", games().any(|g| g.stats.kill_notices > 0)),
        ("loot", games().any(|g| g.stats.take_receipts > 0)),
        ("bag moves", metrics.bag_receipts > 0),
        ("main pack moves", metrics.main_receipts > 0),
        (
            "roster round trips",
            !metrics.relog_ms.is_empty() && metrics.relog_ms.len() == metrics.relog_offered,
        ),
    ];
    Coverage {
        missing: checks
            .into_iter()
            .filter_map(|(name, ok)| (!ok).then_some(name))
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_ping_does_not_silence_an_active_minute_client() {
        use PingKind::{Steady, Warmup};
        assert!(next_probe(false, Some(Steady), Steady).is_none());
        assert!(next_probe(true, Some(Warmup), Warmup).is_none());
        assert!(next_probe(true, Some(Warmup), Steady) == Some(Warmup));
        assert!(next_probe(true, None, Steady) == Some(Steady));
        assert!(next_probe(true, Some(Steady), Steady) == Some(Steady));
    }

    #[test]
    fn only_a_complete_player_teleport_prompts_a_new_ready_action() {
        let teleport = [0x51, 0xf7, 0, 0, 1, 0, 0, 0];
        assert!(is_teleport(&teleport));
        assert!(!is_teleport(&teleport[..6]));
        assert!(!is_teleport(&[0; 8]));
    }

    fn traffic() -> Traffic {
        Traffic {
            state: 20270101,
            chat_due: Duration::ZERO,
            move_due: Duration::ZERO,
            sent: 0,
            heard: 0,
            landblock: None,
            creatures: BTreeSet::new(),
        }
    }

    #[test]
    fn a_quiet_window_cannot_pass_by_draining_late_replies() {
        let mut metrics = Results::default();
        let cutoff = report(&[], &metrics);
        metrics.relog_offered = 1;
        metrics.relog_ms.push(100);
        metrics.bag_receipts = 1;
        assert!(cutoff.missing.contains(&"roster round trips"));
        assert!(cutoff.missing.contains(&"bag moves"));
        assert!(cutoff.missing.contains(&"outdoor creatures"));
        assert!(cutoff.missing.contains(&"loot"));
        assert!(!report(&[], &metrics).missing.contains(&"bag moves"));
    }

    #[test]
    fn delayed_poll_sends_once_without_catching_up_in_a_burst() {
        let mut t = traffic();
        let late = Duration::from_secs(40);
        assert!(t.speech(late, 10).is_some());
        assert!(t.item_due(late));
        assert!(t.speech(late, 10).is_none());
        assert!(!t.item_due(late));
        assert!(t.speech(late + Duration::from_secs(20), 10).is_some());
        assert!(t.item_due(late + Duration::from_secs(8)));
        assert_eq!(t.sent, 2);
    }

    #[test]
    fn deliveries_exclude_self_echoes_and_unrelated_messages() {
        let mut t = traffic();
        for (actor, text) in [(3, "Load check 3 1"), (7, "hello"), (7, "Load check 7 2")] {
            let mut out = Writer::new();
            out.u32(Op::HearSpeech.0);
            out.string16(text).unwrap();
            out.string16("Player").unwrap();
            out.u32(actor);
            out.u32(2);
            t.observe(&out.into_bytes(), 3);
        }
        assert_eq!(t.heard, 1);
    }
}
