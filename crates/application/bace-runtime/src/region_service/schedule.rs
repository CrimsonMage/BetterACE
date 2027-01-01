//! Park at most one prepared preload before it starts on SQLite or reservations.
use super::*;

impl RegionService {
    pub(crate) fn can_yield_preload(&self) -> bool {
        self.parked_preload.is_none()
            && self.loading.as_ref().is_some_and(|load| {
                load.phase == Phase::Cells
                    && !load.submitted
                    && load.prepared.is_some()
                    && !load.yielded_for_entry
                    && !self.blocked.contains_key(&load.request.landblock)
                    && self
                        .config
                        .permanent_preloads
                        .contains(&load.request.landblock)
            })
    }

    pub(super) fn schedule_loading(&mut self, entry_regions: &BTreeSet<u16>) -> Result<(), String> {
        if self.refresh.submitted() {
            return Ok(());
        }
        if self.can_yield_preload()
            && let Some(preload) = &self.loading
            && !entry_regions.contains(&preload.request.landblock)
            && let Some(demand) = self
                .pending
                .iter()
                .position(|(block, _)| entry_regions.contains(block))
        {
            let (block, epoch) = self.pending[demand];
            // Validate the next token before transferring either exact owner.
            let next = self.next_loading(block, epoch)?;
            self.pending.remove(demand);
            let mut preload = self.loading.replace(next).expect("checked preload owner");
            preload.yielded_for_entry = true;
            eprintln!(
                "region {:04x}: paused before Cells for region {block:04x}",
                preload.request.landblock
            );
            self.parked_preload = Some(preload);
        } else if self.loading.is_none() {
            if let Some(mut preload) = self.parked_preload.take() {
                eprintln!("region {:04x}: Cells resumed", preload.request.landblock);
                preload.phase_started = Instant::now();
                self.loading = Some(preload);
            } else if let Some(&(block, epoch)) = self.pending.front() {
                self.loading = Some(self.next_loading(block, epoch)?);
                self.pending.pop_front();
            }
        }
        Ok(())
    }

    fn next_loading(&mut self, landblock: u16, epoch: u64) -> Result<Loading, String> {
        self.next = self
            .next
            .checked_add(1)
            .ok_or("region correlation exhausted")?;
        let request = RegionActivationRequest {
            token: self.next,
            activation_epoch: epoch,
            landblock,
            generation: self.config.generation.clone(),
            creature_policy: Some(self.config.creature_policy),
            treasure_assets: Some(self.config.treasure_assets.clone()),
            content_hash: self.config.content_hash,
            aetheria_drop_rate: self.config.aetheria_drop_rate,
        };
        let loading = Loading {
            phase_started: Instant::now(),
            npc_after: None,
            npc_heads: VecDeque::new(),
            npc_request: None,
            npc_bytes: 0,
            views: vec![],
            npcs: vec![],
            bindings: vec![],
            request,
            prepared: None,
            phase: Phase::Assets,
            submitted: false,
            yielded_for_entry: false,
            cells: vec![],
            snapshots: vec![],
            restore: Arc::new(vec![]),
            retirement: vec![],
            retirement_next: 0,
            encounters: BTreeMap::new(),
            gear: None,
            ids: vec![],
            ready: None,
            sources: BTreeMap::new(),
            source_bytes: BTreeMap::new(),
            restore_clock: None,
        };
        eprintln!("region {landblock:04x}: Assets start");
        Ok(loading)
    }
}
