//! Bounded independent placement owners for already-carried, unequipped moves.
use super::*;
use crate::inventory_service::PlacementStage;

#[cfg(test)]
mod tests;
use bace_inventory::ItemPlace;
use bace_simulation::{InventoryOperation, PlayerSnapshotOutcome};

// Each independent owner waits for a proposal, a snapshot and a durable
// receipt. Keep these slots on the heap and cap both work and retained state.
const MAX_CARRIED_MOVES: usize = 64;
impl Default for CarriedMoves {
    fn default() -> Self {
        Self {
            lanes: std::iter::repeat_with(|| None)
                .take(MAX_CARRIED_MOVES)
                .collect(),
            queue: VecDeque::new(),
        }
    }
}
pub(super) struct CarriedMoves {
    lanes: Box<[Option<(SessionKey, CarriedMove)>]>,
    queue: VecDeque<CarriedIntent>,
}

#[derive(Clone, Copy)]
pub(super) struct CarriedIntent {
    pub(super) key: SessionKey,
    pub(super) binding: CharacterBinding,
    pub(super) context: ActionContext,
    pub(super) request: InventoryRequest,
    pub(super) accepted_at: Duration,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Proposal,
    Baseline,
    Snapshot,
    Save,
    Receipt,
    Output,
}

struct Timing {
    queued: Duration,
    entered: Duration,
    stage: Stage,
    elapsed: [Duration; 6],
}

impl Timing {
    fn new(accepted_at: Duration, now: Duration) -> Self {
        Self {
            queued: now.saturating_sub(accepted_at),
            entered: now,
            stage: Stage::Proposal,
            elapsed: [Duration::ZERO; 6],
        }
    }

    fn enter(&mut self, stage: Stage, now: Duration) {
        if stage != self.stage {
            self.elapsed[self.stage as usize] += now.saturating_sub(self.entered);
            self.entered = now;
            self.stage = stage;
        }
    }

    fn finish(&mut self, now: Duration) {
        self.elapsed[self.stage as usize] += now.saturating_sub(self.entered);
    }
}

struct CarriedMove {
    binding: CharacterBinding,
    request: InventoryRequest,
    phase: Phase,
    timing: Timing,
}

enum Phase {
    Submitting(Option<Box<InventoryCommand>>),
    AwaitingProposal(u64),
    Saving {
        service: Box<InventoryService>,
        retry_at: Option<Duration>,
        capture_failure: Option<String>,
    },
    Committed(Box<InventoryCompletion>),
    Rejected(String),
}

impl CarriedMoves {
    pub(super) fn has_pending(&self) -> bool {
        !self.queue.is_empty() || self.lanes.iter().any(Option::is_some)
    }

    pub(super) fn queue_full(&self, capacity: usize) -> bool {
        self.queue.len() >= capacity
    }

    pub(super) fn contains_active(&self, key: SessionKey) -> bool {
        self.lanes.iter().flatten().any(|(owner, _)| *owner == key)
    }

    pub(super) fn contains(&self, key: SessionKey) -> bool {
        self.contains_active(key) || self.queue.iter().any(|intent| intent.key == key)
    }

    pub(super) fn failure(&self, key: SessionKey) -> Option<&str> {
        let (_, lane) = self
            .lanes
            .iter()
            .flatten()
            .find(|(owner, _)| *owner == key)?;
        match &lane.phase {
            Phase::Saving { service, .. } => service.blocked(),
            Phase::Rejected(reason) => Some(reason),
            _ => None,
        }
    }

    pub(super) fn retry(&mut self, key: SessionKey) -> bool {
        let Some((_, lane)) = self
            .lanes
            .iter_mut()
            .flatten()
            .find(|(owner, _)| *owner == key)
        else {
            return false;
        };
        let Phase::Saving {
            service, retry_at, ..
        } = &mut lane.phase
        else {
            return false;
        };
        if service.blocked().is_none() {
            return false;
        }
        service.retry();
        *retry_at = None;
        true
    }

    pub(super) fn enqueue(&mut self, intent: CarriedIntent, capacity: usize) -> Result<(), String> {
        if self.contains(intent.key) {
            return Err("carried move already owns session".into());
        }
        if self.queue_full(capacity) {
            return Err("carried move queue capacity".into());
        }
        self.queue.push_back(intent);
        Ok(())
    }

    fn admit_next(&mut self, index: usize, correlation: u64, now: Duration) -> Result<(), String> {
        let slot = &mut self.lanes[index];
        if slot.is_some() {
            return Err("active carried move owner".into());
        }
        let intent = self.queue.pop_front().ok_or("carried move queue empty")?;
        let command = InventoryCommand {
            correlation,
            kind: InventoryCommandKind::ProposeOwned(Box::new(InventoryPreparedRequest {
                context: intent.context,
                request: intent.request,
                authority: cold::authority(intent.binding.actor),
                split: None,
                drop: None,
            })),
        };
        *slot = Some((
            intent.key,
            CarriedMove {
                binding: intent.binding,
                request: intent.request,
                phase: Phase::Submitting(Some(Box::new(command))),
                timing: Timing::new(intent.accepted_at, now),
            },
        ));
        Ok(())
    }

    pub(super) fn route_outcome(
        &mut self,
        outcome: InventoryOutcome,
        world_epoch: u64,
    ) -> Result<(), InventoryOutcome> {
        for (_, lane) in self.lanes.iter_mut().flatten() {
            match &mut lane.phase {
                Phase::AwaitingProposal(token) if *token == outcome.correlation => {
                    return lane.accept_proposal(outcome, world_epoch);
                }
                Phase::Saving { service, .. } if service.owns_resolution(outcome.correlation) => {
                    return service.accept_outcome(outcome).map_err(|value| *value);
                }
                _ => {}
            }
        }
        Err(outcome)
    }

    pub(super) fn owns_capture(&self, outcome: &PlayerSnapshotOutcome) -> bool {
        self.lanes.iter().flatten().any(|(_, lane)| {
            matches!(&lane.phase, Phase::Saving { service, .. } if service.owns_capture(outcome))
        })
    }

    pub(super) fn accept_capture(
        &mut self,
        outcome: PlayerSnapshotOutcome,
        unix: u64,
    ) -> Result<(), PlayerSnapshotOutcome> {
        for (_, lane) in self.lanes.iter_mut().flatten() {
            if let Phase::Saving {
                service,
                capture_failure,
                ..
            } = &mut lane.phase
                && service.owns_capture(&outcome)
            {
                if outcome
                    .result
                    .as_ref()
                    .is_ok_and(|snapshot| !service.capture_matches(snapshot))
                {
                    return Err(outcome);
                }
                let rejection = outcome
                    .result
                    .as_ref()
                    .err()
                    .map(|error| format!("inventory capture rejected: {error:?}"));
                service.accept_capture(outcome, unix)?;
                *capture_failure = rejection;
                return Ok(());
            }
        }
        Err(outcome)
    }
}

impl CarriedMove {
    fn stage(&self) -> Stage {
        match &self.phase {
            Phase::Submitting(_) | Phase::AwaitingProposal(_) => Stage::Proposal,
            Phase::Saving { service, .. } => match service.placement_stage() {
                PlacementStage::Baseline => Stage::Baseline,
                PlacementStage::Snapshot => Stage::Snapshot,
                PlacementStage::Save => Stage::Save,
                PlacementStage::Receipt => Stage::Receipt,
            },
            Phase::Committed(_) | Phase::Rejected(_) => Stage::Output,
        }
    }

    fn accept_proposal(
        &mut self,
        outcome: InventoryOutcome,
        world_epoch: u64,
    ) -> Result<(), InventoryOutcome> {
        let correlation = outcome.correlation;
        let operation = match outcome.result {
            Ok(InventoryDecision::Proposed(operation)) if self.matches(&operation) => operation,
            Err(reason) => {
                self.phase = Phase::Rejected(format!("inventory rejected: {reason:?}"));
                return Ok(());
            }
            result => {
                return Err(InventoryOutcome {
                    correlation,
                    result,
                });
            }
        };
        let mut service = InventoryService::new();
        if let Err(work) = service.stage(InventoryWork {
            binding: self.binding,
            operation: *operation,
            fresh: None,
            external: vec![],
            storage_views: vec![],
            world_epoch,
        }) {
            return Err(InventoryOutcome {
                correlation,
                result: Ok(InventoryDecision::Proposed(Box::new(work.operation))),
            });
        }
        self.phase = Phase::Saving {
            service: Box::new(service),
            retry_at: None,
            capture_failure: None,
        };
        Ok(())
    }

    fn matches(&self, operation: &InventoryOperation) -> bool {
        let InventoryRequest::Move {
            item, container, ..
        } = self.request
        else {
            return false;
        };
        let changes = &operation.ticket.proposal.changes;
        operation.binding == self.binding
            && operation.ticket.actor == self.binding.actor
            && operation.request == self.request
            && operation
                .ticket
                .proposal
                .validate_transfer_quantities(self.request, None)
                .is_ok()
            && operation.equipment.is_none()
            && operation.equipment_vitals.is_none()
            && !operation.equipment_health_update
            && operation.equipment_mode_after.is_none()
            && operation.world_placement.is_none()
            && operation.positions.is_empty()
            && operation.transient.is_empty()
            && operation.corpse_decay.is_empty()
            && !operation.ticket.proposal.requires_pickup_motion
            && changes.iter().all(|change| {
                change.before.as_ref().is_some_and(|before| {
                    before.id == change.after.id
                        && matches!(before.place, ItemPlace::Contained { equipped: 0, .. })
                }) && matches!(change.after.place, ItemPlace::Contained { equipped: 0, .. })
            })
            && changes.iter().any(|change| {
                change.after.id == item
                    && matches!(change.after.place, ItemPlace::Contained {
                        container: destination, ..
                    } if destination == container)
            })
    }
}

impl GameRuntime {
    pub(super) fn poll_carried_inventory(&mut self) -> Result<(), String> {
        let mut first_error = None;
        let now = self.last_elapsed;
        let occupied = self.inventory.carried.lanes.iter().flatten().count();
        let mut admissions = self
            .sessions
            .len()
            .div_ceil(16)
            .clamp(4, MAX_CARRIED_MOVES)
            .saturating_sub(occupied);
        for index in 0..MAX_CARRIED_MOVES {
            if admissions != 0
                && self.inventory.carried.lanes[index].is_none()
                && !self.inventory.carried.queue.is_empty()
            {
                let correlation = self.token()?;
                self.inventory.carried.admit_next(index, correlation, now)?;
                admissions -= 1;
            }
            let Some((key, mut lane)) = self.inventory.carried.lanes[index].take() else {
                continue;
            };
            let stage = lane.stage();
            lane.timing.enter(stage, now);
            let result = self.advance_carried_move(key, &mut lane);
            let stage = lane.stage();
            lane.timing.enter(stage, now);
            match result {
                Ok(true) => {
                    lane.timing.finish(now);
                    self.report_carried_latency(key, &lane);
                    continue;
                }
                Ok(false) => {}
                Err(error) => {
                    first_error.get_or_insert(error);
                }
            }
            self.inventory.carried.lanes[index] = Some((key, lane));
        }
        first_error.map_or(Ok(()), Err)
    }

    fn report_carried_latency(&self, key: SessionKey, lane: &CarriedMove) {
        let timing = &lane.timing;
        let active = timing.elapsed.iter().sum::<Duration>();
        if active + timing.queued < Duration::from_secs(1) {
            return;
        }
        let [proposal, baseline, snapshot, save, receipt, output] =
            timing.elapsed.map(|elapsed| elapsed.as_millis());
        self.diagnostic(
            "info",
            "game.carried_inventory_latency",
            &format!(
                "session {} generation {} item {:#010x}: queue_ms={} active_ms={} proposal_ms={proposal} baseline_ms={baseline} snapshot_ms={snapshot} save_ms={save} receipt_ms={receipt} output_ms={output}",
                key.id, key.generation, item_id(lane.request).0, timing.queued.as_millis(), active.as_millis()
            ),
        );
    }

    fn advance_carried_move(
        &mut self,
        key: SessionKey,
        lane: &mut CarriedMove,
    ) -> Result<bool, String> {
        match &mut lane.phase {
            Phase::Submitting(pending) => {
                let command = pending.take().expect("retained carried command");
                let token = command.correlation;
                match self
                    .simulation
                    .input()
                    .try_submit(Command::Inventory(command))
                {
                    Ok(()) => lane.phase = Phase::AwaitingProposal(token),
                    Err(TrySendError::Full(Command::Inventory(command))) => {
                        *pending = Some(command);
                    }
                    Err(TrySendError::Disconnected(Command::Inventory(command))) => {
                        *pending = Some(command);
                        return Err("carried inventory owner ingress closed".into());
                    }
                    _ => unreachable!("typed inventory command"),
                }
            }
            Phase::AwaitingProposal(_) => {}
            Phase::Saving {
                service,
                retry_at,
                capture_failure,
            } => {
                if let Some(deadline) = *retry_at {
                    if self.last_elapsed < deadline {
                        return Ok(false);
                    }
                    service.retry();
                    *retry_at = None;
                }
                let correlation = self.token()?;
                if let Err(error) = service.poll(
                    &self.simulation.input(),
                    &mut self.online_saves,
                    &self.saves.handle,
                    correlation,
                ) {
                    if service.placement_uncertain() {
                        // Resume the exact frozen operation and resolve by its durable receipt.
                        *retry_at = Some(
                            self.last_elapsed
                                .saturating_add(crate::placement_saves::WRITER_RETRY_DELAY),
                        );
                        self.diagnostic(
                            "warn",
                            "game.carried_inventory_receipt_uncertain",
                            &format!("session {} generation {}: {error}", key.id, key.generation),
                        );
                        return Ok(false);
                    }
                    return Err(error);
                }
                if let Some(completion) = service.take_completion() {
                    lane.phase = if completion.committed {
                        Phase::Committed(Box::new(completion))
                    } else {
                        Phase::Rejected(
                            capture_failure
                                .take()
                                .unwrap_or_else(|| "carried inventory placement rejected".into()),
                        )
                    };
                }
            }
            Phase::Committed(completion) => return self.project_carried_move(key, completion),
            Phase::Rejected(reason) => {
                if self.network_output.len() >= self.limits.messages {
                    return Ok(false);
                }
                self.project_inventory_rejection(
                    key,
                    lane.binding,
                    item_id(lane.request),
                    0,
                    reason,
                )?;
                self.inventory.failures.insert(key, std::mem::take(reason));
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn project_carried_move(
        &mut self,
        key: SessionKey,
        completion: &InventoryCompletion,
    ) -> Result<bool, String> {
        if self.network_output.len() >= self.limits.messages {
            return Ok(false);
        }
        let binding = completion.work.binding;
        let replica = self
            .players
            .replication(binding.actor)
            .filter(|replica| replica.key == key && replica.binding == binding)
            .ok_or("carried inventory output owner mismatch")?;
        let max = self.limits.message_bytes;
        let batch = crate::inventory_service::project_inventory_completion(
            completion,
            &mut replica.events,
            &mut replica.item_properties,
            &BTreeMap::new(),
            output::object_limits(max),
            output::batch_limits(max),
        )
        .map_err(|error| format!("carried inventory projection: {error:?}"))?
        .ok_or("committed carried move has no inventory output")?;
        self.network_output
            .push_back(NetworkCommand::SendOrderedBatch {
                key,
                messages: batch
                    .messages
                    .into_iter()
                    .map(|m| (m.queue, m.bytes))
                    .collect(),
            });
        Ok(true)
    }
}
