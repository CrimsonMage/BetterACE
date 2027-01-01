//! Retain a single frozen item edit over queue pressure, uncertain replies,
//! simulation adoption and reliable delivery. Only one row revision advances.
use super::*;
use crate::{
    game_inventory::{InventoryFreezeInput, freeze_inventory},
    placement_saves::{PendingPlacementSave, PlacementResolution, WRITER_RETRY_DELAY},
    saves::{SaveFailure, SaveSubmitError},
};
use bace_simulation::InventoryReceipt;
use std::time::Instant;

pub(in crate::game_runtime::inventory) struct Writing {
    pub(in crate::game_runtime::inventory) key: SessionKey,
    binding: CharacterBinding,
    response: Response,
    edited: WeenieV1,
    correlation: u64,
    command: Option<Box<InventoryCommand>>,
    awaiting: bool,
    reserved: bool,
    receipt: Option<InventoryReceipt>,
    save: Option<PendingPlacementSave>,
    submitted: bool,
    retry: Option<Instant>,
    outcome: Option<InventoryOutcome>,
    complete: Option<bool>,
}
impl Writing {
    pub(super) fn new(
        key: SessionKey,
        binding: CharacterBinding,
        response: Response,
        edited: WeenieV1,
        command: InventoryCommand,
    ) -> Self {
        Self {
            key,
            binding,
            response,
            edited,
            correlation: command.correlation,
            command: Some(Box::new(command)),
            awaiting: false,
            reserved: false,
            receipt: None,
            save: None,
            submitted: false,
            retry: None,
            outcome: None,
            complete: None,
        }
    }
    pub(in crate::game_runtime::inventory) fn accepts(&self, outcome: &InventoryOutcome) -> bool {
        self.awaiting && self.correlation == outcome.correlation
    }
    pub(in crate::game_runtime::inventory) fn receive(&mut self, outcome: InventoryOutcome) {
        self.awaiting = false;
        self.outcome = Some(outcome);
    }
    fn command(&mut self, kind: InventoryCommandKind) {
        self.command = Some(Box::new(InventoryCommand {
            correlation: self.correlation,
            kind,
        }));
    }
}

impl GameRuntime {
    pub(in crate::game_runtime::inventory) fn poll_writing(&mut self) -> Result<(), String> {
        let Some(mut w) = self.inventory.writing.take() else {
            return Ok(());
        };
        let result = self.advance_writing(&mut w);
        if !matches!(result, Ok(true)) {
            self.inventory.writing = Some(w)
        }
        result.map(|_| ())
    }
    fn advance_writing(&mut self, w: &mut Writing) -> Result<bool, String> {
        if w.awaiting {
            return Ok(false);
        }
        let actor = w.binding.actor.0;
        if let Some(outcome) = w.outcome.take() {
            match outcome.result {
                Ok(InventoryDecision::Writing(ticket)) => {
                    let operation = ticket.operation;
                    match self.freeze_writing(w, &ticket) {
                        Ok(save) => {
                            w.receipt = Some(InventoryReceipt {
                                operation,
                                revisions: ticket
                                    .proposal
                                    .changes
                                    .iter()
                                    .map(|c| (c.after.id, c.after.revision))
                                    .collect(),
                            });
                            w.save = Some(save);
                        }
                        Err(e) => {
                            self.diagnostic("warn", "game.writing_freeze", &e);
                            w.command(InventoryCommandKind::Reject { operation });
                        }
                    }
                }
                Ok(InventoryDecision::Committed(ticket))
                    if w.receipt
                        .as_ref()
                        .is_some_and(|r| r.operation == ticket.operation) =>
                {
                    w.complete = Some(true)
                }
                Ok(InventoryDecision::Rejected { .. }) | Err(_) if w.receipt.is_none() => {
                    w.complete = Some(false)
                }
                Ok(InventoryDecision::Rejected { operation })
                    if w.receipt.as_ref().is_some_and(|r| r.operation == operation) =>
                {
                    w.complete = Some(false)
                }
                result => {
                    let reason = format!("unexpected writing receipt: {result:?}");
                    w.outcome = Some(InventoryOutcome {
                        correlation: w.correlation,
                        result,
                    });
                    return Err(reason);
                }
            }
        }
        if let Some(success) = w.complete {
            if w.reserved {
                if success {
                    let mut rows = w
                        .save
                        .as_ref()
                        .ok_or("missing writing save")?
                        .operation()
                        .snapshots
                        .clone();
                    for row in &mut rows {
                        row.expected_version += 1;
                    }
                    self.online_saves.finish_critical_for(&[actor], &rows)?;
                } else {
                    self.online_saves.cancel_critical(&[actor])?;
                }
                w.reserved = false;
            }
            if self.network_output.len() >= self.limits.messages {
                return Ok(false);
            }
            if self
                .players
                .entered_bindings()
                .any(|(k, b)| k == w.key && b == w.binding)
            {
                self.book_result(w.key, w.response, success)?;
            }
            return Ok(true);
        }
        if !w.reserved {
            match self.online_saves.critical_ready(&[actor]) {
                Ok(true) => {
                    self.online_saves.begin_critical(&[actor])?;
                    w.reserved = true;
                }
                Ok(false) => return Ok(false),
                Err(_) => {
                    w.complete = Some(false);
                    return Ok(false);
                }
            }
        }
        if let Some(command) = w.command.take() {
            match self
                .simulation
                .input()
                .try_submit(Command::Inventory(command))
            {
                Ok(()) => w.awaiting = true,
                Err(TrySendError::Full(Command::Inventory(c))) => w.command = Some(c),
                Err(TrySendError::Disconnected(Command::Inventory(c))) => {
                    w.command = Some(c);
                    return Err("writing owner closed".into());
                }
                _ => unreachable!("inventory command"),
            }
            return Ok(false);
        }
        if w.retry.is_some_and(|t| Instant::now() < t) {
            return Ok(false);
        }
        let save = w.save.as_mut().ok_or("writing save missing")?;
        if !w.submitted {
            match save.submit(&self.saves.handle) {
                Ok(()) => w.submitted = true,
                Err(SaveSubmitError::Full) => return Ok(false),
                Err(e) => return Err(format!("writing writer: {e:?}")),
            }
        }
        if let Some(result) = save.poll() {
            w.submitted = false;
            let receipt = w.receipt.as_ref().ok_or("missing writing receipt")?;
            match result {
                PlacementResolution::Committed(_) => {
                    w.command(InventoryCommandKind::Commit(receipt.clone()))
                }
                PlacementResolution::Rejected(SaveFailure::WriterContended) => {
                    w.retry = Some(Instant::now() + WRITER_RETRY_DELAY)
                }
                PlacementResolution::Rejected(e) => {
                    self.diagnostic("warn", "game.writing_rollback", &e.to_string());
                    w.command(InventoryCommandKind::Reject {
                        operation: receipt.operation,
                    });
                }
                PlacementResolution::Uncertain(e) => {
                    self.diagnostic("error", "game.writing_uncertain", &e);
                    w.retry = Some(Instant::now() + WRITER_RETRY_DELAY);
                }
            }
        }
        Ok(false)
    }
    fn freeze_writing(
        &self,
        w: &Writing,
        ticket: &bace_simulation::InventoryTicket,
    ) -> Result<PendingPlacementSave, String> {
        let actor = w.binding.actor.0;
        let mut items = self.online_saves.inventory_baselines(actor);
        let source = items
            .iter_mut()
            .find(|s| s.entity.object_id == w.response.item.0)
            .ok_or("writing target missing")?;
        source.entity.state = w.edited.clone();
        let lease = self
            .online_saves
            .baseline(actor)
            .ok_or("writing lease missing")?
            .2;
        let op = freeze_inventory(InventoryFreezeInput {
            operation_id: &format!(
                "writing:{}:{actor}:{}",
                self.bootstrap.world_owner.epoch(),
                ticket.operation
            ),
            proposal: &ticket.proposal,
            items: &items,
            other_snapshots: &[],
            leases: &[lease],
            storage_views: &[],
            admitted_positions: &BTreeMap::new(),
        })
        .map_err(|e| format!("writing freeze: {e:?}"))?;
        PendingPlacementSave::new(op).map_err(|e| format!("writing operation bounds: {e:?}"))
    }
}
