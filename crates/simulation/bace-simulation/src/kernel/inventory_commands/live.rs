//! Accepted movement/animation gates for physical inventory actions. Inspection
//! never consumes an authenticated sequence or reserves a valuable object.
mod movement;
#[cfg(test)]
#[path = "live/tests.rs"]
mod tests;
use super::*;
use crate::{InventoryInspection, InventoryLivePrepared};
use bace_motion::{MotionDomain, MotionExecutionEvent, MotionToken, TurnControl};
use std::collections::BTreeSet;
pub(super) struct Live {
    pub prepared: Box<InventoryLivePrepared>,
    pub control: Option<TurnControl>,
    pub stage: Stage,
    pub deadline: u64,
}
#[derive(Clone, Copy)]
pub(super) enum Stage {
    Approach,
    Animation(MotionToken),
    Callback,
    Returning(MotionToken),
    Failed(E),
}
impl Kernel {
    pub(in crate::kernel) fn inspect_inventory_live(
        &self,
        context: ActionContext,
        request: InventoryRequest,
    ) -> Result<InventoryInspection, E> {
        self.characters
            .can_take_complete(CharacterBinding {
                actor: context.actor,
                account: context.account,
                session: context.session,
            })
            .map_err(|_| E::OwnershipMismatch)?;
        self.inventory_live_available(context.actor)?;
        let body = self.world.body(context.actor).map_err(|_| E::NotBound)?;
        let (source, destination) = ids(request);
        if self.world.corpse(source).is_some() {
            return Err(E::AccessDenied);
        }
        let source_item = self.inventory.item(source).ok_or(E::MissingItem)?;
        if source.0 < 0x80000000 || source_item.place == ItemPlace::Removed {
            return Err(E::AccessDenied);
        }
        source_item.transfer_amount(request)?;
        let mut rows = BTreeSet::new();
        let source_root = self.inventory_live_root(context.actor, source, &mut rows)?;
        let destination_root = match destination {
            Some(id) => self.inventory_live_root(context.actor, id, &mut rows)?,
            None => None,
        };
        if source_root.is_some() && destination_root.is_some() {
            return Err(E::AccessDenied);
        }
        let target = source_root.or(destination_root);
        if let Some(chest) = target.filter(|id| self.chests.is_chest(*id)) {
            // A static generator is not a durable container destination.
            // Only an intact generated object can cross the first-save boundary.
            if destination_root.is_some()
                || !matches!(request, InventoryRequest::Move { .. })
                || !self.chests.permits(context, chest, self.tick)
                || !self.chests.in_range(&self.world, context.actor, chest)
            {
                return Err(E::AccessDenied);
            }
        }
        let house_view = target
            .map(|id| self.checked_house_view(context, id))
            .transpose()?
            .flatten();
        if let Some(view) = house_view
            && destination_root.is_some()
            && matches!(view.container.kind, HouseContainerKind::Hook { .. })
            && (source_item.is_container
                || !matches!(request,
                InventoryRequest::Move { container, .. } if container == view.container.id))
        {
            return Err(E::AccessDenied);
        }
        // Corpse admission is an explicit Open transaction. Even the victim
        // and killer must own the live viewer before moving its contents.
        if let Some(corpse) = target.filter(|id| self.world.corpse(*id).is_some())
            && self
                .player_deaths
                .corpse_access
                .get(&corpse)
                .is_none_or(|access| access.viewer != Some(context.actor))
        {
            return Err(E::AccessDenied);
        }
        if matches!(
            request,
            InventoryRequest::Drop { .. } | InventoryRequest::SplitToWorld { .. }
        ) {
            if source_root.is_some() {
                return Err(E::OwnershipMismatch);
            }
            // ACE Player_Inventory.cs:1389,2522 rejects a forbidden drop
            // before preparing its motion or looking for a landing point.
            // The proposal still rechecks the live tree at settlement.
            if source_item.attuned
                || source_item.is_container
                    && self
                        .inventory
                        .container_descendants(source)?
                        .into_iter()
                        .any(|id| self.inventory.item(id).is_some_and(|child| child.attuned))
            {
                return Err(E::Attuned);
            }
        }
        if matches!(request, InventoryRequest::SplitToWield { .. })
            || matches!(request, InventoryRequest::Equip { .. })
                && (source_root != Some(source)
                    || source_item.place != ItemPlace::World
                    || source_item.is_container
                    || self.constructed_creatures.contains(source)
                    || house_view.is_some())
        {
            return Err(E::InvalidEquip);
        }
        if let Some(root) = source_root.or(destination_root.filter(|_| house_view.is_some())) {
            if self.chests.is_chest(root) {
                rows.extend(self.inventory.container_descendants(root)?);
            } else {
                rows.extend(self.inventory.world_tree(root)?);
            }
        }
        if rows.len() > 1024 {
            return Err(E::Capacity);
        }
        Ok(InventoryInspection {
            pickup: None,
            house_view,
            context,
            request,
            epoch: body.accepted().epoch(),
            motion: self.world.source_motion_state(context.actor),
            target,
            target_corpse: target.is_some_and(|t| self.world.corpse(t).is_some()),
            rows: rows
                .into_iter()
                .map(|id| self.inventory.item(id).cloned().ok_or(E::MissingItem))
                .collect::<Result<_, _>>()?,
        })
    }
    /// Cold gear preparation may outlive a teleport, a competing pickup,
    /// or an ordinary step away. Repeat every live gate before reservation.
    pub(super) fn validate_ground_equip(
        &self,
        request: &InventoryPreparedRequest,
        proof: &InventoryInspection,
    ) -> Result<(), E> {
        let (deadline, radius) = proof.pickup.ok_or(E::InvalidState)?;
        let InventoryRequest::Equip { item, .. } = request.request else {
            return Err(E::InvalidEquip);
        };
        if self.tick >= deadline
            || request.context != proof.context
            || request.request != proof.request
            || proof.target != Some(item)
            || proof.rows.len() != 1
        {
            return Err(E::InvalidState);
        }
        let current = self.inspect_inventory_live(request.context, request.request)?;
        if current.epoch != proof.epoch
            || current.target != proof.target
            || current.rows != proof.rows
        {
            return Err(E::InvalidState);
        }
        if !self
            .inventory_live_geometry(&current)?
            .is_some_and(|(_, distance, clear)| clear && distance <= f64::from(radius))
        {
            return Err(E::OutOfRange);
        }
        Ok(())
    }
    fn inventory_live_root(
        &self,
        actor: EntityId,
        mut id: EntityId,
        rows: &mut BTreeSet<EntityId>,
    ) -> Result<Option<EntityId>, E> {
        for _ in 0..1024 {
            if id == actor {
                return Ok(None);
            }
            if self.chests.is_chest(id) {
                return Ok(Some(id));
            }
            if !rows.insert(id) && self.inventory.item(id).is_none() {
                return Err(E::InvalidState);
            }
            let item = self.inventory.item(id).ok_or(E::MissingItem)?;
            match item.place {
                ItemPlace::Contained {
                    container,
                    equipped: 0,
                    ..
                } => id = container,
                ItemPlace::World => {
                    self.world.body(id).map_err(|_| E::MissingGeometry)?;
                    return Ok(Some(id));
                }
                _ => return Err(E::InvalidEquip),
            }
        }
        Err(E::InvalidState)
    }
    fn inventory_live_available(&self, actor: EntityId) -> Result<(), E> {
        if self
            .inventory_commands
            .live
            .values()
            .any(|p| p.prepared.evidence.context.actor == actor)
            || self.magic.busy(actor)
            || self.recall_busy(actor)
            || self.portals.reserved(actor)
            || self.world.motion_busy(actor)
            || self.world.is_in_portal_transit(actor)
            || self.characters.reserved(actor)
            || self.npcs.reserved(actor)
            || self.inventory.reserved(actor)
            || self.world.combatant(actor).is_some_and(|c| c.health() == 0)
        {
            return Err(E::Busy);
        }
        Ok(())
    }
    pub(in crate::kernel) fn start_inventory_live(
        &mut self,
        correlation: u64,
        mut prepared: Box<InventoryLivePrepared>,
    ) -> Result<InventoryDecision, E> {
        if self.inventory_commands.capacity < 2
            || self.inventory_commands.live.len() >= self.inventory_commands.capacity.min(64)
            || self.inventory_commands.live.contains_key(&correlation)
        {
            return Err(E::Capacity);
        }
        let current =
            self.inspect_inventory_live(prepared.evidence.context, prepared.evidence.request)?;
        if current.house_view != prepared.evidence.house_view
            || current.epoch != prepared.evidence.epoch
            || current.target != prepared.evidence.target
            || current.motion != prepared.evidence.motion
            || current.rows != prepared.evidence.rows
        {
            return Err(E::InvalidState);
        }
        if prepared.motions.is_empty()
            || prepared.request.drop.is_some()
            || prepared.evidence.context != prepared.request.context
            || prepared.evidence.request != prepared.request.request
        {
            return Err(E::InvalidState);
        }
        if matches!(
            current.request,
            InventoryRequest::Drop { .. } | InventoryRequest::SplitToWorld { .. }
        ) != prepared.drop_shape.is_some()
        {
            return Err(E::MissingGeometry);
        }
        let program = match (&prepared.item_quests, &prepared.speech) {
            (Some(script), None) => Some((script.template(), script.trigger())),
            (None, Some((speech, _))) => Some((speech.template, speech.trigger)),
            (None, None) => None,
            _ => return Err(E::InvalidState),
        };
        if let Some((template, expected)) = program {
            use bace_emotes::ItemTrigger;
            let (item, trigger) = match current.request {
                InventoryRequest::Drop { item } => (item, ItemTrigger::Drop),
                InventoryRequest::Move { item, .. } if current.target.is_some() => {
                    let trigger = if self.inventory.owned(current.context.actor, item) {
                        ItemTrigger::Drop
                    } else {
                        ItemTrigger::Pickup
                    };
                    (item, trigger)
                }
                _ => return Err(E::InvalidState),
            };
            if trigger != expected
                || !current
                    .rows
                    .iter()
                    .any(|row| row.id == item && row.template == template)
            {
                return Err(E::InvalidState);
            }
        }
        let constructed_source = match current.request {
            InventoryRequest::Move { item, .. } => {
                let mut ancestry = BTreeSet::new();
                let root = self.inventory_live_root(current.context.actor, item, &mut ancestry)?;
                let source_tree = self.inventory.tree_members(item)?;
                let contains_constructed = source_tree
                    .iter()
                    .any(|id| self.constructed_creatures.contains(*id));
                if contains_constructed {
                    let rows: BTreeSet<_> = current.rows.iter().map(|row| row.id).collect();
                    if root.is_none()
                        || root != current.target
                        || !source_tree.iter().all(|id| rows.contains(id))
                    {
                        return Err(E::InvalidState);
                    }
                }
                contains_constructed
            }
            _ => false,
        };
        if prepared.constructed_acquisition != constructed_source {
            return Err(E::InvalidState);
        }
        // Bind the open source view while this owner accepts the approach.
        // Reopening a container must not authorize an earlier pickup.
        prepared.request.authority.source_view = self.inventory_live_source_view(
            current.context.actor,
            current.request,
            current.target,
        )?;
        if let Some(view) = current.house_view
            && self
                .inventory
                .owned(current.context.actor, ids(current.request).0)
        {
            prepared.request.authority.destination_view = Some(view.view_generation);
        }
        self.inventory_commands.live.insert(
            correlation,
            Live {
                prepared,
                control: None,
                stage: Stage::Approach,
                deadline: self.tick.checked_add(450).ok_or(E::Overflow)?,
            },
        );
        Ok(InventoryDecision::MotionStarted)
    }
    pub(in crate::kernel) fn step_inventory_live(&mut self) {
        let ids: Vec<_> = self
            .inventory_commands
            .live
            .keys()
            .copied()
            .take(64)
            .collect();
        for id in ids {
            if self.inventory_commands.outcomes.len() + 2 > self.inventory_commands.capacity {
                // A retained movement intent must not keep walking while its
                // controller is unable to publish/recheck the next transition.
                let live = self
                    .inventory_commands
                    .live
                    .get_mut(&id)
                    .expect("selected live inventory");
                if let Some(control) = live.control.take() {
                    let actor = live.prepared.evidence.context.actor;
                    self.world.finish_server_move(actor, control);
                    if let Ok(body) = self.world.body_mut(actor) {
                        body.finish_server_turn(control);
                    }
                }
                continue;
            }
            let mut live = self
                .inventory_commands
                .live
                .remove(&id)
                .expect("selected live inventory");
            let actor = live.prepared.evidence.context.actor;
            let result = self.advance_inventory_live(id, &mut live);
            let done = match result {
                Ok(done) => done,
                Err(error) => {
                    live.stage = Stage::Failed(error);
                    false
                }
            };
            if !done {
                self.inventory_commands.live.insert(id, live);
            } else if let Some(control) = live.control {
                self.world.finish_server_move(actor, control);
                if let Ok(body) = self.world.body_mut(actor) {
                    body.finish_server_turn(control);
                }
            }
        }
    }
    fn advance_inventory_live(&mut self, id: u64, live: &mut Live) -> Result<bool, E> {
        let actor = live.prepared.evidence.context.actor;
        match live.stage {
            Stage::Failed(error) => {
                if let Some(token) = self
                    .world
                    .source_motion_token(actor)
                    .filter(|t| t.domain == MotionDomain::Inventory && t.owner == id)
                {
                    self.world
                        .cancel_motion(actor, token)
                        .map_err(|_| E::Capacity)?;
                    for _ in 0..128 {
                        if self
                            .world
                            .take_motion_event_matching(actor, token)
                            .is_none()
                        {
                            break;
                        }
                    }
                }
                self.inventory_commands
                    .outcomes
                    .push_back(InventoryOutcome {
                        correlation: id,
                        result: Err(error),
                    });
                return Ok(true);
            }
            Stage::Returning(token) => {
                for _ in 0..128 {
                    let Some(event) = self.world.take_motion_event_matching(actor, token) else {
                        break;
                    };
                    if matches!(
                        event.event,
                        MotionExecutionEvent::Completed | MotionExecutionEvent::Cancelled
                    ) {
                        return Ok(true);
                    }
                }
                return Ok(!self.world.has_pending_motion_token(actor, token));
            }
            _ => {}
        }
        if self.tick >= live.deadline
            || self.world.body(actor).is_err()
            || self.world.body(actor).map(|b| b.accepted().epoch()).ok()
                != Some(live.prepared.evidence.epoch)
        {
            return Err(E::InvalidState);
        }
        match live.stage {
            Stage::Approach => {
                if !self.inventory_live_approach(live)? {
                    return Ok(false);
                }
                self.recheck_inventory_source(&live.prepared)?;
                let motion = self.inventory_live_pickup(live)?;
                let chain = live
                    .prepared
                    .motions
                    .get(&motion)
                    .ok_or(E::MissingGeometry)?
                    .clone();
                let token = MotionToken {
                    domain: MotionDomain::Inventory,
                    owner: id,
                    sequence: 1,
                };
                let style = chain
                    .source_transition()
                    .ok_or(E::MissingGeometry)?
                    .before
                    .style;
                self.world
                    .begin_motion(actor, token, chain)
                    .map_err(|_| E::Busy)?;
                self.inventory_commands
                    .outcomes
                    .push_back(InventoryOutcome {
                        correlation: id,
                        result: Ok(InventoryDecision::Motion(crate::InventoryMotion {
                            actor,
                            style,
                            command: Some(motion),
                        })),
                    });
                live.stage = Stage::Animation(token);
            }
            Stage::Animation(token) => {
                for _ in 0..128 {
                    let Some(event) = self.world.take_motion_event_matching(actor, token) else {
                        break;
                    };
                    match event.event {
                        MotionExecutionEvent::Completed => {
                            live.stage = Stage::Callback;
                            break;
                        }
                        MotionExecutionEvent::Cancelled => return Err(E::InvalidState),
                        _ => {}
                    }
                }
            }
            Stage::Callback => {
                if !self.inventory_live_in_range(live)? {
                    return Err(E::OutOfRange);
                }
                self.recheck_inventory_source(&live.prepared)?;
                if self.characters.reserved(actor)
                    || self.magic.busy(actor)
                    || self.portals.reserved(actor)
                    || self.recall_busy(actor)
                {
                    return Err(E::Busy);
                }
                if matches!(
                    live.prepared.evidence.request,
                    InventoryRequest::Equip { .. }
                ) {
                    // ACE Player_Inventory:1598–1620 finishes the pickup motion
                    // before checking the slot. No intermediate pack move.
                    let mut proof = live.prepared.evidence.clone();
                    proof.pickup = Some((live.deadline, live.prepared.use_radius));
                    let style = self
                        .world
                        .source_motion_state(actor)
                        .ok_or(E::InvalidState)?
                        .style;
                    self.inventory_commands
                        .outcomes
                        .push_back(InventoryOutcome {
                            correlation: id,
                            result: Ok(InventoryDecision::Motion(crate::InventoryMotion {
                                actor,
                                style,
                                command: None,
                            })),
                        });
                    self.inventory_commands
                        .outcomes
                        .push_back(InventoryOutcome {
                            correlation: id,
                            result: Ok(InventoryDecision::GroundWieldReady(Box::new(proof))),
                        });
                    return Ok(true);
                }
                // ACE Player_Inventory runs the trigger only on a successful
                // ownership change. Stage every quest edit in the same receipt.
                let speech = if let Some((program, cast)) = &live.prepared.speech {
                    let item = ids(live.prepared.request.request).0;
                    let mut entries = Vec::new();
                    self.prepare_item_continuation(
                        actor,
                        item,
                        program,
                        cast.as_ref(),
                        &mut entries,
                    )?;
                    let registry = if let Some(change) = entries.pop() {
                        let before_revision =
                            self.characters.get(actor).ok_or(E::NotBound)?.revision();
                        let after_revision = before_revision.checked_add(1).ok_or(E::Capacity)?;
                        Some((
                            crate::NpcAggregateFence {
                                before_revision,
                                after_revision,
                            },
                            change,
                        ))
                    } else {
                        None
                    };
                    Some(std::sync::Arc::new(
                        crate::inventory_commands::ItemSpeechChange {
                            item,
                            program: program.clone(),
                            registry,
                        },
                    ))
                } else {
                    None
                };
                let quest_batch = if let Some(script) = &live.prepared.item_quests {
                    let changes = self.npcs.propose_item_quests(actor, [script], self.tick)?;
                    let before_revision = self.characters.get(actor).ok_or(E::NotBound)?.revision();
                    let after_revision = before_revision
                        .checked_add(u64::from(changes.iter().any(|c| c.before != c.after)))
                        .ok_or(E::Capacity)?;
                    Some((
                        crate::NpcAggregateFence {
                            before_revision,
                            after_revision,
                        },
                        changes,
                    ))
                } else {
                    None
                };
                if let Some(shape) = live.prepared.drop_shape.clone() {
                    live.prepared.request.drop =
                        Some(Box::new(self.inventory_live_drop(actor, shape)?));
                }
                live.prepared.request.authority.geometry_ready = true;
                live.prepared.request.authority.in_range = true;
                live.prepared.request.authority.clear_path = true;
                // Move out the prepared operation only once all fallible cold/physical gates passed.
                let request = InventoryPreparedRequest {
                    context: live.prepared.request.context,
                    request: live.prepared.request.request,
                    authority: live.prepared.request.authority,
                    split: live.prepared.request.split.take(),
                    drop: live.prepared.request.drop.take(),
                };
                self.world
                    .end_inventory_motion(actor, id)
                    .map_err(|_| E::Capacity)?;
                let style = self
                    .world
                    .source_motion_state(actor)
                    .ok_or(E::InvalidState)?
                    .style;
                let mut operation = if live.prepared.constructed_acquisition {
                    self.prepare_constructed_inventory_operation(request)?
                } else if let Some(root) = live.prepared.evidence.target
                    && (live.prepared.evidence.house_view.is_some()
                        || !self.inventory.owned(actor, ids(request.request).0))
                {
                    self.prepare_inventory_operation_kind(
                        request,
                        ProposalScope::Pickup {
                            root,
                            inspected: &live.prepared.evidence.rows,
                        },
                    )?
                } else {
                    self.prepare_inventory_operation(request)?
                };
                if let Some(speech) = speech {
                    let held = self
                        .inventory_commands
                        .pending
                        .get_mut(&operation.ticket.operation)
                        .expect("claimed live transfer");
                    held.speech = Some(speech.clone());
                    operation.speech = Some(speech);
                }
                if let Some(batch) = quest_batch {
                    let held = self
                        .inventory_commands
                        .pending
                        .get_mut(&operation.ticket.operation)
                        .expect("claimed live transfer");
                    let script = live
                        .prepared
                        .item_quests
                        .take()
                        .expect("prepared quest batch");
                    operation
                        .item_scripts
                        .push((ids(operation.request).0, script));
                    held.item_scripts.clone_from(&operation.item_scripts);
                    held.item_quests = Some(batch.clone());
                    operation.item_quests = Some(batch);
                }
                self.inventory_commands
                    .outcomes
                    .push_back(InventoryOutcome {
                        correlation: id,
                        result: Ok(InventoryDecision::Motion(crate::InventoryMotion {
                            actor,
                            style,
                            command: None,
                        })),
                    });
                self.inventory_commands
                    .outcomes
                    .push_back(InventoryOutcome {
                        correlation: id,
                        result: Ok(InventoryDecision::Proposed(Box::new(operation))),
                    });
                live.stage = Stage::Returning(MotionToken {
                    domain: MotionDomain::Inventory,
                    owner: id,
                    sequence: 2,
                });
            }
            _ => {}
        }
        Ok(false)
    }
    // Pinned ACE Player_Inventory.cs:2354–2403,3010–3042 checks the container
    // and quantity after approach and again after the pickup animation.
    fn recheck_inventory_source(&self, prepared: &InventoryLivePrepared) -> Result<(), E> {
        let evidence = &prepared.evidence;
        if let Some(chest) = evidence.target.filter(|id| self.chests.is_chest(*id))
            && (!self.chests.permits(evidence.context, chest, self.tick)
                || !self
                    .chests
                    .in_range(&self.world, evidence.context.actor, chest))
        {
            return Err(E::AccessDenied);
        }
        if evidence
            .target
            .map(|id| self.checked_house_view(evidence.context, id))
            .transpose()?
            .flatten()
            != evidence.house_view
        {
            return Err(E::StaleView);
        }
        for before in &evidence.rows {
            if self.inventory.item(before.id) != Some(before) {
                return Err(E::InvalidState);
            }
        }
        if self.inventory_live_source_view(
            evidence.context.actor,
            evidence.request,
            evidence.target,
        )? != prepared.request.authority.source_view
        {
            return Err(E::StaleView);
        }
        Ok(())
    }
    fn inventory_live_source_view(
        &self,
        actor: EntityId,
        request: InventoryRequest,
        target: Option<EntityId>,
    ) -> Result<Option<u64>, E> {
        if let Some(corpse) = target.filter(|id| self.world.corpse(*id).is_some())
            && self
                .player_deaths
                .corpse_access
                .get(&corpse)
                .is_none_or(|access| access.viewer != Some(actor))
        {
            return Err(E::AccessDenied);
        }
        let (source, _) = ids(request);
        let item = self.inventory.item(source).ok_or(E::MissingItem)?;
        let ItemPlace::Contained { container, .. } = item.place else {
            return Ok(None);
        };
        let parent = self
            .inventory
            .container(container)
            .ok_or(E::MissingContainer)?;
        if parent.root_owner == Some(actor) {
            return Ok(None);
        }
        if !parent.open || !parent.accessible {
            return Err(E::AccessDenied);
        }
        Ok(Some(parent.generation))
    }
}
fn ids(request: InventoryRequest) -> (EntityId, Option<EntityId>) {
    match request {
        InventoryRequest::Move {
            item, container, ..
        }
        | InventoryRequest::SplitToContainer {
            item, container, ..
        } => (item, Some(container)),
        InventoryRequest::Merge { source, target, .. } => (source, Some(target)),
        InventoryRequest::Drop { item }
        | InventoryRequest::SplitToWorld { item, .. }
        | InventoryRequest::Equip { item, .. }
        | InventoryRequest::SplitToWield { item, .. } => (item, None),
    }
}
