//! One ground-tree retirement at a time, independent of any login. A claimed
//! tree stays reserved through save uncertainty and owner receipt backpressure.
use super::*;
use crate::{
    game_inventory::{InventoryFreezeInput, freeze_inventory},
    placement_saves::{PendingPlacementSave, PlacementResolution, WRITER_RETRY_DELAY},
    saves::{SaveFailure, SaveSubmitError},
    visibility_service::VisibilityServiceError,
};
use bace_persistence::WorldPlacementOperation;
use bace_simulation::{InventoryReceipt, InventoryTicket};
use std::time::Instant;

#[derive(Default)]
pub(super) struct GroundDecay {
    cursor: u32,
    scan_at: u64,
    pending: Option<Box<Work>>,
}
struct Work {
    root: EntityId,
    due: u64,
    correlation: u64,
    phase: Phase,
    outcome: Option<InventoryOutcome>,
}
enum Phase {
    Reserve {
        revision: u64,
        now: u64,
    },
    Reserving,
    Save {
        save: Box<PendingPlacementSave>,
        receipt: InventoryReceipt,
        submitted: bool,
        retry: Option<Instant>,
    },
    Resolve {
        decision: Resolution,
        waiting: bool,
    },

    Publish(Vec<EntityId>),
}
enum Resolution {
    Confirm(InventoryReceipt),
    Reject(u64),
}
impl GroundDecay {
    pub(super) fn active(&self) -> bool {
        self.pending.is_some()
    }
    pub(super) fn accepts(&self, outcome: &InventoryOutcome) -> bool {
        self.pending.as_ref().is_some_and(|w| {
            w.correlation == outcome.correlation
                && w.outcome.is_none()
                && matches!(
                    w.phase,
                    Phase::Reserving | Phase::Resolve { waiting: true, .. }
                )
        })
    }
    pub(super) fn receive(&mut self, outcome: InventoryOutcome) {
        self.pending
            .as_mut()
            .expect("matched ground expiry")
            .outcome = Some(outcome);
    }
}
impl GameRuntime {
    pub(super) fn poll_ground_decay(&mut self, now: u64) -> Result<(), String> {
        let queue = &mut self.inventory.decay;
        if queue.pending.is_none() && !self.draining && now >= queue.scan_at {
            queue.scan_at = now.saturating_add(50);
            if let Some((root, revision, due)) = self
                .world
                .as_ref()
                .and_then(|w| w.regions.due_ground(&mut queue.cursor, now))
            {
                let correlation = self.token()?;
                self.inventory.decay.pending = Some(Box::new(Work {
                    root,
                    due,
                    correlation,
                    outcome: None,
                    phase: Phase::Reserve { revision, now },
                }));
            }
        }
        let Some(mut work) = self.inventory.decay.pending.take() else {
            return Ok(());
        };
        let result = self.advance_decay(&mut work);
        if !matches!(result, Ok(true)) {
            self.inventory.decay.pending = Some(work);
        }
        result.map(|_| ())
    }
    fn freeze_decay(&self, ticket: &InventoryTicket, due: u64) -> Result<Phase, String> {
        let world = self
            .world
            .as_ref()
            .ok_or("world unavailable during ground retirement")?;
        let items = world.regions.ground_retirement_sources(ticket, due)?;
        let epoch = self.bootstrap.world_owner.epoch();
        let inventory = freeze_inventory(InventoryFreezeInput {
            operation_id: &format!("ground-expiry:{epoch}:{}", ticket.operation),
            proposal: &ticket.proposal,
            items: &items,
            other_snapshots: &[],
            leases: &[],
            storage_views: &[],
            admitted_positions: &BTreeMap::new(),
        })
        .map_err(|e| e.to_string())?;
        let save = PendingPlacementSave::new_world(WorldPlacementOperation {
            world_epoch: epoch,
            inventory,
        })
        .map_err(|e| format!("ground placement: {e:?}"))?;
        let receipt = InventoryReceipt {
            operation: ticket.operation,
            revisions: ticket
                .proposal
                .changes
                .iter()
                .map(|c| (c.after.id, c.after.revision))
                .collect(),
        };
        Ok(Phase::Save {
            save: Box::new(save),
            receipt,
            submitted: false,
            retry: None,
        })
    }
    fn submit_decay(&self, correlation: u64, kind: InventoryCommandKind) -> Result<bool, String> {
        let command = Command::Inventory(Box::new(InventoryCommand { correlation, kind }));
        match self.simulation.input().try_submit(command) {
            Ok(()) => Ok(true),
            Err(TrySendError::Full(_)) => Ok(false),
            Err(TrySendError::Disconnected(_)) => Err("ground expiry owner closed".into()),
        }
    }
    fn advance_decay(&mut self, w: &mut Work) -> Result<bool, String> {
        match &mut w.phase {
            Phase::Reserve { revision, now } => {
                let kind = InventoryCommandKind::ExpireGround {
                    root: w.root,
                    revision: *revision,
                    due_millis: w.due,
                    unix_millis: *now,
                };
                if self.submit_decay(w.correlation, kind)? {
                    w.phase = Phase::Reserving;
                }
            }
            Phase::Reserving => {
                let Some(outcome) = w.outcome.as_ref() else {
                    return Ok(false);
                };
                if self.world.is_none() {
                    return Ok(false);
                }
                match &outcome.result {
                    Err(_) => return Ok(true), // Pickup, unload or another reservation won.
                    Ok(InventoryDecision::Expiring(ticket)) if ticket.actor == w.root => {
                        w.phase = match self.freeze_decay(ticket, w.due) {
                            Ok(phase) => phase,
                            Err(error) => {
                                self.diagnostic("warn", "game.ground_expiry_rollback", &error);
                                Phase::Resolve {
                                    decision: Resolution::Reject(ticket.operation),
                                    waiting: false,
                                }
                            }
                        };
                    }
                    _ => return Err("unexpected ground expiry proposal".into()),
                }
                w.outcome = None;
            }
            Phase::Save {
                save,
                receipt,
                submitted,
                retry,
            } => {
                if retry.is_some_and(|at| Instant::now() < at) {
                    return Ok(false);
                }
                if !*submitted {
                    match save.submit(&self.saves.handle) {
                        Ok(()) => *submitted = true,
                        Err(SaveSubmitError::Full) => return Ok(false),
                        Err(e) => return Err(format!("ground expiry writer: {e:?}")),
                    }
                }
                if let Some(result) = save.poll() {
                    *submitted = false;
                    match result {
                        PlacementResolution::Committed(_) => {
                            w.phase = Phase::Resolve {
                                decision: Resolution::Confirm(receipt.clone()),
                                waiting: false,
                            }
                        }
                        PlacementResolution::Rejected(SaveFailure::WriterContended) => {
                            *retry = Some(Instant::now() + WRITER_RETRY_DELAY)
                        }
                        PlacementResolution::Rejected(e) => {
                            self.diagnostic("warn", "game.ground_expiry_rollback", &e.to_string());
                            w.phase = Phase::Resolve {
                                decision: Resolution::Reject(receipt.operation),
                                waiting: false,
                            };
                        }
                        PlacementResolution::Uncertain(e) => {
                            self.diagnostic("error", "game.ground_expiry_uncertain", &e);
                            *retry = Some(Instant::now() + WRITER_RETRY_DELAY);
                        }
                    }
                }
            }
            Phase::Resolve { decision, waiting } => {
                if !*waiting {
                    let kind = match decision {
                        Resolution::Confirm(r) => InventoryCommandKind::Commit(r.clone()),
                        Resolution::Reject(operation) => InventoryCommandKind::Reject {
                            operation: *operation,
                        },
                    };
                    *waiting = self.submit_decay(w.correlation, kind)?;
                    return Ok(false);
                }
                let Some(outcome) = w.outcome.as_ref() else {
                    return Ok(false);
                };
                match (&*decision, &outcome.result) {
                    (
                        Resolution::Reject(expected),
                        Ok(InventoryDecision::Rejected { operation }),
                    ) if expected == operation => return Ok(true),
                    (Resolution::Confirm(receipt), Ok(InventoryDecision::Committed(ticket)))
                        if receipt.operation == ticket.operation && ticket.actor == w.root =>
                    {
                        w.phase =
                            Phase::Publish(receipt.revisions.iter().map(|(id, _)| *id).collect());
                    }
                    (
                        _,
                        Err(
                            InventoryRejection::DurabilityPending
                            | InventoryRejection::Capacity
                            | InventoryRejection::Busy,
                        ),
                    ) => {
                        *waiting = false;
                    }
                    _ => return Err(format!("ground expiry receipt: {:?}", outcome.result)),
                }
                w.outcome = None;
            }
            Phase::Publish(ids) => {
                let Some(world) = self.world.as_mut() else {
                    return Ok(false);
                };
                if world.regions.source_publication_pending() {
                    return Ok(false);
                }
                let tick = (self.last_elapsed.as_nanos() * 30 / 1_000_000_000) as u64;
                match self.visibility.service.retire_object(w.root, tick) {
                    Ok(()) => world.regions.forget_inventory_sources(ids)?,
                    Err(VisibilityServiceError::Capacity | VisibilityServiceError::Busy) => {
                        return Ok(false);
                    }
                    Err(e) => return Err(format!("ground retirement visibility: {e:?}")),
                }
                return Ok(true);
            }
        }
        Ok(false)
    }
}
