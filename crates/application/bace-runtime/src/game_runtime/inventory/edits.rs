//! Retain a single frozen item edit over queue pressure, uncertain replies,
//! simulation adoption and reliable delivery. Expiration can also shift siblings.
use super::*;
use crate::{
    game_inventory::{InventoryFreezeInput, freeze_inventory},
    placement_saves::{PendingPlacementSave, PlacementResolution, WRITER_RETRY_DELAY},
    saves::{SaveFailure, SaveSubmitError},
};
use bace_simulation::InventoryReceipt;
use std::time::Instant;

pub(super) enum EditKind {
    Write(books::Response, Box<bace_content::WeenieV1>),
    Expire {
        item: EntityId,
        name: String,
        burden: i32,
    },
}

pub(super) struct ItemEdit {
    pub(super) key: SessionKey,
    binding: CharacterBinding,
    kind: EditKind,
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
impl ItemEdit {
    pub(super) fn new(
        key: SessionKey,
        binding: CharacterBinding,
        kind: EditKind,
        command: InventoryCommand,
    ) -> Self {
        Self {
            key,
            binding,
            kind,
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
    pub(super) fn accepts(&self, outcome: &InventoryOutcome) -> bool {
        self.awaiting && self.correlation == outcome.correlation
    }
    pub(super) fn receive(&mut self, outcome: InventoryOutcome) {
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
    pub(super) fn poll_item_edits(&mut self, now: u64) -> Result<(), String> {
        if self.inventory.edit.is_none() && !self.draining {
            self.admit_expiry(now)?;
        }
        let Some(mut w) = self.inventory.edit.take() else {
            return Ok(());
        };
        let result = self.advance_item_edit(&mut w);
        if !matches!(result, Ok(true)) {
            self.inventory.edit = Some(w)
        }
        result.map(|_| ())
    }
    fn advance_item_edit(&mut self, w: &mut ItemEdit) -> Result<bool, String> {
        if w.awaiting {
            return Ok(false);
        }
        let actor = w.binding.actor.0;
        if let Some(outcome) = w.outcome.take() {
            match (&w.kind, outcome.result) {
                (EditKind::Write(..), Ok(InventoryDecision::Writing(ticket)))
                | (EditKind::Expire { .. }, Ok(InventoryDecision::Expiring(ticket)))
                    if ticket.actor == w.binding.actor && w.receipt.is_none() =>
                {
                    let operation = ticket.operation;
                    match self.freeze_item_edit(w, &ticket) {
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
                            self.diagnostic("warn", "game.item_edit_freeze", &e);
                            w.command(InventoryCommandKind::Reject { operation });
                        }
                    }
                }
                (_, Ok(InventoryDecision::Committed(ticket)))
                    if ticket.actor == w.binding.actor
                        && w.receipt
                            .as_ref()
                            .is_some_and(|r| r.operation == ticket.operation) =>
                {
                    w.complete = Some(true)
                }
                (_, Ok(InventoryDecision::Rejected { .. }) | Err(_)) if w.receipt.is_none() => {
                    w.complete = Some(false)
                }
                (_, Ok(InventoryDecision::Rejected { operation }))
                    if w.receipt.as_ref().is_some_and(|r| r.operation == operation) =>
                {
                    w.complete = Some(false)
                }
                (_, result) => {
                    let reason = format!("unexpected item edit receipt: {result:?}");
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
                        .ok_or("missing item edit save")?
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
            if self.players.entered_binding(w.key) == Some(w.binding) {
                match &w.kind {
                    EditKind::Write(response, _) => self.book_result(w.key, *response, success)?,
                    EditKind::Expire { item, name, burden } if success => {
                        self.publish_expiry(w, *item, name, *burden)?
                    }
                    EditKind::Expire { .. } => {}
                }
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
                    return Err("item edit owner closed".into());
                }
                _ => unreachable!("inventory command"),
            }
            return Ok(false);
        }
        if w.retry.is_some_and(|t| Instant::now() < t) {
            return Ok(false);
        }
        let save = w.save.as_mut().ok_or("item edit save missing")?;
        if !w.submitted {
            match save.submit(&self.saves.handle) {
                Ok(()) => w.submitted = true,
                Err(SaveSubmitError::Full) => return Ok(false),
                Err(e) => return Err(format!("item edit writer: {e:?}")),
            }
        }
        if let Some(result) = save.poll() {
            w.submitted = false;
            let receipt = w.receipt.as_ref().ok_or("missing item edit receipt")?;
            match result {
                PlacementResolution::Committed(_) => {
                    w.command(InventoryCommandKind::Commit(receipt.clone()))
                }
                PlacementResolution::Rejected(SaveFailure::WriterContended) => {
                    w.retry = Some(Instant::now() + WRITER_RETRY_DELAY)
                }
                PlacementResolution::Rejected(e) => {
                    self.diagnostic("warn", "game.item_edit_rollback", &e.to_string());
                    w.command(InventoryCommandKind::Reject {
                        operation: receipt.operation,
                    });
                }
                PlacementResolution::Uncertain(e) => {
                    self.diagnostic("error", "game.item_edit_uncertain", &e);
                    w.retry = Some(Instant::now() + WRITER_RETRY_DELAY);
                }
            }
        }
        Ok(false)
    }
    fn freeze_item_edit(
        &self,
        w: &mut ItemEdit,
        ticket: &bace_simulation::InventoryTicket,
    ) -> Result<PendingPlacementSave, String> {
        let actor = w.binding.actor.0;
        let mut items = self.online_saves.inventory_baselines(actor);
        let operation_kind = match &mut w.kind {
            EditKind::Write(response, edited) => {
                let source = items
                    .iter_mut()
                    .find(|s| s.entity.object_id == response.item.0)
                    .ok_or("writing target missing")?;
                source.entity.state = edited.as_ref().clone();
                "writing"
            }
            EditKind::Expire { item, burden, .. } => {
                if !ticket.proposal.changes.iter().any(|c| {
                    c.after.id == *item && c.after.place == bace_inventory::ItemPlace::Removed
                }) {
                    return Err("expiration proposal did not retire the timed item".into());
                }
                *burden = i32::try_from(ticket.proposal.actor_burden)
                    .map_err(|_| "expired item burden")?;
                "expiry"
            }
        };
        let lease = self
            .online_saves
            .baseline(actor)
            .ok_or("item edit lease missing")?
            .2;
        let op = freeze_inventory(InventoryFreezeInput {
            operation_id: &format!(
                "{operation_kind}:{}:{actor}:{}",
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
        .map_err(|e| format!("item edit freeze: {e:?}"))?;
        PendingPlacementSave::new(op).map_err(|e| format!("item edit operation bounds: {e:?}"))
    }
}

impl GameRuntime {
    fn admit_expiry(&mut self, unix_millis: u64) -> Result<(), String> {
        let Some((owner, id)) = self.online_saves.due_item(unix_millis) else {
            return Ok(());
        };
        let Some((key, binding)) = self.players.entered_actor(EntityId(owner)) else {
            return Ok(());
        };
        if self.inventory_ingress_blocked(key)
            || self
                .sessions
                .get(&key)
                .is_none_or(|s| s.disconnected || s.closing || s.terminated)
            || !self.online_saves.critical_ready(&[owner]).unwrap_or(false)
        {
            return Ok(());
        }
        let Some(row) = self.online_saves.inventory_baseline(owner, id) else {
            return Ok(());
        };
        let source = &row.entity.state;
        let Some(lifespan) =
            bace_inventory::lifespan::Lifespan::from_item(source).filter(|t| t.spent(unix_millis))
        else {
            return Ok(());
        };
        if matches!(row.placement, bace_storage_codec::ItemPlacementV2::Contained { equipped, .. } if equipped != 0)
        {
            // The equipment receipt retires the item and its effects together.
            // Move identifies the worn source. No pack slot is allocated.
            if self.inventory.equipment_queue.len() < self.limits.sessions {
                self.inventory.equipment_queue.push_back(EquipmentIntent {
                    expiry: Some((row.entity.mutation_revision, lifespan, unix_millis)),
                    ground: false,
                    key,
                    binding,
                    context: ActionContext {
                        actor: binding.actor,
                        session: binding.session,
                        account: binding.account,
                        sequence: 0,
                    },
                    request: InventoryRequest::Move {
                        item: EntityId(id),
                        container: binding.actor,
                        placement: 0,
                    },
                });
            }
            return Ok(());
        }
        let name = source
            .properties
            .strings
            .iter()
            .find(|p| p.id == 1)
            .filter(|p| p.value.len() <= 1024)
            .map_or("item", |p| p.value.as_str())
            .to_owned();
        let revision = row.entity.mutation_revision;
        let item = EntityId(id);
        let command = InventoryCommand {
            correlation: self.token()?,
            kind: InventoryCommandKind::ExpireItem {
                binding,
                item,
                revision,
                lifespan,
                unix_millis,
            },
        };
        self.inventory.edit = Some(Box::new(ItemEdit::new(
            key,
            binding,
            EditKind::Expire {
                item,
                name,
                burden: 0,
            },
            command,
        )));
        Ok(())
    }

    fn publish_expiry(
        &mut self,
        edit: &ItemEdit,
        item: EntityId,
        name: &str,
        burden: i32,
    ) -> Result<(), String> {
        use bace_replication::InventoryProjection as Step;
        let Some(replica) = self.players.replication(edit.binding.actor) else {
            return Ok(());
        };
        if replica.binding != edit.binding || replica.key != edit.key {
            return Ok(());
        }
        let max = self.limits.message_bytes;
        let text = format!("Its lifespan finished, your {name} crumbles to dust.");
        let messages = replica
            .events
            .project_inventory_with_actor(
                edit.binding,
                &[
                    Step::Remove(item),
                    Step::PrivateProperty {
                        property: 5,
                        value: bace_wire::PropertyValue::Int(burden),
                    },
                    Step::System {
                        text: &text,
                        chat_type: 0,
                    },
                ],
                &mut replica.item_properties,
                Some(&mut replica.properties),
                output::object_limits(max),
                output::batch_limits(max),
            )
            .map_err(|e| format!("item expiry output: {e:?}"))?;
        replica.item_properties.remove(&item);
        self.network_output
            .push_back(NetworkCommand::SendOrderedBatch {
                key: edit.key,
                messages: messages
                    .messages
                    .into_iter()
                    .map(|m| (m.queue, m.bytes))
                    .collect(),
            });
        Ok(())
    }
}
