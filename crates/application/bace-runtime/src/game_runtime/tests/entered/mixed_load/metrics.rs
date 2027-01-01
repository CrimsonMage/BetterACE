//! Bounded workload counters and receipt latency buckets.
use super::*;
use crate::online_player_saves::age_evidence::{SaveAgeEvidence, SaveAgePoint};

#[derive(Default)]
pub(super) struct Metrics {
    pub(super) regions: BTreeSet<u16>,
    pub(super) combat_targets: BTreeSet<EntityId>,
    pub(super) assigned_combat_targets: BTreeSet<EntityId>,
    pub(super) combat_fallbacks: usize,
    pub(super) offered_combat_targets: BTreeSet<EntityId>,
    pub(super) latest_online: usize,
    pub(super) minimum_online: Option<usize>,
    pub(super) max_retained_input: usize,
    pub(super) max_retained_bytes: usize,
    pub(super) max_queued_network_output: usize,
    pub(super) movement_requests: u64,
    pub(super) movement_updates: u64,
    pub(super) inventory_offers: u64,
    pub(super) inventory_skipped: u64,
    pub(super) item_requests: u64,
    pub(super) item_receipts: u64,
    pub(super) item_rejections: u64,
    pub(super) item_timeouts: u64,
    pub(super) late_item_receipts: u64,
    pub(super) item_latency: Latency,
    pub(super) attack_requests: u64,
    pub(super) attacks_without_target: u64,
    pub(super) attack_responses: u64,
    pub(super) retaliations: u64,
    pub(super) loot: loot::LootEvidence,
    pub(super) logoff_requests: u64,
    pub(super) waiting_relogs: usize,
    pub(super) peak_waiting_relogs: usize,
    pub(super) max_relog_wait: Duration,
    pub(super) relog_admission_latency: Latency,
    pub(super) reentries: u64,
    pub(super) reentry_latency: Latency,
    pub(super) transition_time_syncs: u64,
    pub(super) max_dirty_age: Duration,
    pub(super) save_age: SaveAgeEvidence,
    pub(super) save_degraded: Option<String>,
}

const BUCKET_MS: usize = 10;
const OVERFLOW: usize = 6_000;

pub(super) struct Latency {
    buckets: Box<[u64]>,
    count: u64,
}

impl Default for Latency {
    fn default() -> Self {
        Self {
            buckets: vec![0; OVERFLOW + 1].into_boxed_slice(),
            count: 0,
        }
    }
}

impl Latency {
    pub(super) fn record(&mut self, latency: Duration) {
        let index = (latency.as_millis() / BUCKET_MS as u128).min(OVERFLOW as u128);
        self.buckets[index as usize] += 1;
        self.count += 1;
    }

    pub(super) fn p95_ms(&self) -> Option<usize> {
        if self.count == 0 {
            return None;
        }
        let rank = (self.count * 95).div_ceil(100);
        let mut samples = 0;
        self.buckets
            .iter()
            .position(|count| {
                samples += count;
                samples >= rank
            })
            .filter(|&index| index < OVERFLOW)
            .map(|index| (index + 1) * BUCKET_MS)
    }
}

impl Load {
    pub(super) fn report(&self, elapsed: Duration) {
        let metrics = &self.metrics;
        eprintln!(
            concat!(
                "mixed_load sample_ms={} online={}/{} min_online={} seeded_regions={} ",
                "moving_peers={} movement_requests={} movements={} inventory_peers={} ",
                "inventory_offers={} inventory_skipped={} item_requests={} item_receipts={} ",
                "item_rejections={} item_timeouts={} late_item_receipts={} item_receipt_p95_ms={:?} ",
                "combat_peers={} melee_senders={} assigned_encounters={} combat_fallbacks={} offered_targets={} ",
                "targets={} attack_requests={} attacks_without_target={} ",
                "attack_responses={} retaliations={} corpses={} visible_corpses={} loot_rows={} ",
                "logoff_requests={} relogged_peers={} reentries={} reentry_p95_ms={:?} ",
                "relog_slots={} waiting_relogs={} peak_waiting_relogs={} ",
                "relog_wait_max_ms={} relog_admission_p95_ms={:?} ",
                "max_dirty_age_ms={} save_degraded={}"
            ),
            elapsed.as_millis(),
            metrics.latest_online,
            self.peers.len(),
            metrics.minimum_online.unwrap_or_default(),
            metrics.regions.len(),
            self.peers.iter().filter(|peer| peer.displaced).count(),
            metrics.movement_requests,
            metrics.movement_updates,
            self.peers.iter().filter(|peer| peer.item_confirmed).count(),
            metrics.inventory_offers,
            metrics.inventory_skipped,
            metrics.item_requests,
            metrics.item_receipts,
            metrics.item_rejections,
            metrics.item_timeouts,
            metrics.late_item_receipts,
            metrics.item_latency.p95_ms(),
            self.peers.iter().filter(|peer| peer.has_attacked).count(),
            self.peers
                .iter()
                .filter(|peer| peer.has_sent_attack)
                .count(),
            metrics.assigned_combat_targets.len(),
            metrics.combat_fallbacks,
            metrics.offered_combat_targets.len(),
            metrics.combat_targets.len(),
            metrics.attack_requests,
            metrics.attacks_without_target,
            metrics.attack_responses,
            metrics.retaliations,
            metrics.loot.corpses(),
            metrics.loot.visible_corpses(),
            metrics.loot.rows(),
            metrics.logoff_requests,
            self.peers.iter().filter(|peer| peer.reentries != 0).count(),
            metrics.reentries,
            metrics.reentry_latency.p95_ms(),
            self.reentry_slots,
            metrics.waiting_relogs,
            metrics.peak_waiting_relogs,
            metrics.max_relog_wait.as_millis(),
            metrics.relog_admission_latency.p95_ms(),
            metrics.max_dirty_age.as_millis(),
            metrics.save_degraded.is_some(),
        );
        eprintln!(
            "mixed_load save_age_peaks_ms_actor_object_wait notice={} retained={} frozen={} capture={}",
            describe(metrics.save_age.notice),
            describe(metrics.save_age.retained),
            describe(metrics.save_age.frozen),
            describe(metrics.save_age.capture),
        );
        eprintln!(
            "mixed_load queue_peaks retained_input={} retained_bytes={} network_output={}",
            metrics.max_retained_input,
            metrics.max_retained_bytes,
            metrics.max_queued_network_output,
        );
        let witnesses = self.movement_witnesses.summary();
        eprintln!(
            "mixed_load movement_witnesses motion_actors={} motion_updates={} position_actors={} position_updates={}",
            witnesses.motion_actors,
            witnesses.motion_updates,
            witnesses.position_actors,
            witnesses.position_updates,
        );
        let (replayed, unavailable) = self.peers.iter().fold((0, 0), |total, peer| {
            let count = peer.client.retransmission_counts();
            (total.0 + count.0, total.1 + count.1)
        });
        eprintln!(
            "mixed_load client_transport retransmitted={} unavailable_retransmissions={} transition_time_syncs={}",
            replayed, unavailable, metrics.transition_time_syncs,
        );
        let routine = self.runtime.saves().routine_write_evidence();
        eprintln!(
            concat!(
                "mixed_load routine_writes submitted={} completed={} failed={} queue_full={} ",
                "max_started_late_ms={} measured_starts={} max_submit_to_start_ms={}"
            ),
            routine.submitted,
            routine.completed,
            routine.failed,
            routine.queue_full,
            routine.max_started_late_by.as_millis(),
            routine.measured_starts,
            routine.max_submit_to_start.as_millis(),
        );
    }
}

fn describe(sample: Option<SaveAgePoint>) -> String {
    sample.map_or_else(|| "none".into(), |point| point.to_string())
}
