//! Return each correlated proposal to the inventory owner that requested it.
use super::*;

impl GameRuntime {
    pub(super) fn poll_inventory_outcomes(&mut self) -> Result<(), String> {
        if self.inventory.unexpected.is_some() {
            return Err("uncorrelated inventory outcome retained".into());
        }
        let mut first_error = None;
        for _ in 0..self.limits.work_per_poll {
            if self
                .inventory
                .world
                .pending
                .as_ref()
                .is_some_and(|p| p.motions.len() >= 8)
            {
                break;
            }
            let Ok(outcome) = self.simulation.inventory_outcomes().try_recv() else {
                break;
            };
            if self.inventory.decay.accepts(&outcome) {
                self.inventory.decay.receive(outcome);
                continue;
            }
            if let Some(w) = self.inventory.edit.as_mut()
                && w.accepts(&outcome)
            {
                w.receive(outcome);
                continue;
            }
            if self.inventory.exchange.route(&outcome) {
                continue;
            }
            let outcome = match self
                .inventory
                .carried
                .route_outcome(outcome, self.bootstrap.world_owner.epoch())
            {
                Ok(()) => continue,
                Err(value) => value,
            };
            let owner = self
                .inventory
                .lanes()
                .find(|(_, lane)| lane.owns_outcome(&outcome))
                .map(|(owner, _)| owner);
            let Some(owner) = owner else {
                self.inventory.unexpected = Some(Box::new(outcome));
                return Err("uncorrelated inventory proposal retained".into());
            };
            if let Err(error) = self.with_inventory_lane(owner, |runtime, lane| {
                runtime.accept_inventory_outcome(lane, outcome)
            }) {
                first_error.get_or_insert(error);
            }
        }
        first_error.map_or(Ok(()), Err)
    }

    pub(super) fn accept_inventory_outcome(
        &mut self,
        lane: &mut InventoryLane,
        outcome: InventoryOutcome,
    ) -> Result<(), String> {
        let outcome = match lane.service.accept_outcome(outcome) {
            Ok(()) => return Ok(()),
            Err(value) => *value,
        };
        let retry_token = if matches!(outcome.result, Err(InventoryRejection::StaleSnapshot)) {
            Some(self.token()?)
        } else {
            None
        };
        // A late response to inspection or motion must never turn a saving
        // operation back into a rejection and release its session early.
        let Some(pending) = lane.pending.as_mut().filter(|p| {
            p.correlation == outcome.correlation
                && !p.saving
                && p.rejection.is_none()
                && p.request.is_none()
                && p.inspection.is_none()
                && lane.cold.is_none()
        }) else {
            lane.unexpected = Some(Box::new(outcome));
            return Err("uncorrelated inventory proposal retained".into());
        };
        match outcome.result {
            Ok(InventoryDecision::Inspected(evidence))
                if evidence.request == pending.action
                    && evidence.context.actor == pending.binding.actor
                    && evidence.context.account == pending.binding.account
                    && evidence.context.session == pending.binding.session
                    && evidence.context.sequence == pending.sequence
                    && pending.prepared.is_none() =>
            {
                pending.inspection = Some(evidence);
            }
            Ok(InventoryDecision::GroundWieldReady(proof)) => {
                lane.equipment
                    .as_mut()
                    .ok_or("missing ground equipment lane")?
                    .accept_pickup(pending, proof)?;
            }
            Ok(InventoryDecision::MotionStarted) => {}
            Ok(InventoryDecision::Motion(motion)) if motion.actor == pending.binding.actor => {
                pending.motions.push_back(motion);
            }
            Ok(InventoryDecision::Proposed(operation))
                if operation.binding == pending.binding
                    && operation.request == pending.action
                    && pending.prepared.as_ref().is_some_and(|prepared| {
                        if let Some(valid) = lane
                            .equipment
                            .as_ref()
                            .and_then(|gear| gear.accepts_expiry(&operation))
                        {
                            return valid
                                && prepared.fresh.is_none()
                                && prepared.external.is_empty();
                        }
                        operation
                            .ticket
                            .proposal
                            .validate_transfer_quantities(
                                pending.action,
                                prepared.fresh.as_ref().map(|stack| stack.item.id),
                            )
                            .is_ok()
                    }) =>
            {
                let prepared = pending
                    .prepared
                    .as_mut()
                    .ok_or("inventory proposal missing cold inputs")?;
                let work = InventoryWork {
                    binding: pending.binding,
                    storage_views: operation
                        .storage_fence
                        .into_iter()
                        .map(|view| bace_persistence::StorageViewFence {
                            actor: view.binding.actor.0,
                            house: view.container.house.0,
                            generation: view.access_generation,
                            purpose: if view.staff_access {
                                bace_persistence::StorageViewPurpose::StaffStorage {
                                    account: view.binding.account.0,
                                }
                            } else {
                                bace_persistence::StorageViewPurpose::Storage
                            },
                        })
                        .collect(),
                    operation: *operation,
                    fresh: prepared.fresh.take(),
                    external: std::mem::take(&mut prepared.external),
                    world_epoch: self.bootstrap.world_owner.epoch(),
                };
                if let Err(work) = lane.service.stage(work) {
                    // Never lose a successfully reserved proposal on adapter failure.
                    prepared.fresh = work.fresh;
                    prepared.external = work.external;
                    lane.unexpected = Some(Box::new(InventoryOutcome {
                        correlation: outcome.correlation,
                        result: Ok(InventoryDecision::Proposed(Box::new(work.operation))),
                    }));
                    return Err(
                        "inventory service staging rejected; exact proposal retained".into(),
                    );
                }
                pending.saving = true;
            }
            Err(error) => {
                if error == InventoryRejection::StaleSnapshot
                    && let Some(attempt) = lane.equipment.as_mut().and_then(|gear| {
                        gear.restart_stale(pending, retry_token.expect("stale token"))
                    })
                {
                    let detail = format!(
                        "session {} generation {} item {:#010x}: recapturing accepted player revision (attempt {attempt}/2)",
                        pending.key.id, pending.key.generation, pending.item.0
                    );
                    self.diagnostic("info", "game.equipment_snapshot_stale", &detail);
                    return Ok(());
                }
                self.inventory
                    .failures
                    .insert(pending.key, format!("inventory rejected: {error:?}"));
                pending.rejection = Some(error);
            }
            Ok(result) => {
                lane.unexpected = Some(Box::new(InventoryOutcome {
                    correlation: outcome.correlation,
                    result: Ok(result),
                }));
                return Err("unexpected inventory proposal response retained".into());
            }
        }
        Ok(())
    }
}
