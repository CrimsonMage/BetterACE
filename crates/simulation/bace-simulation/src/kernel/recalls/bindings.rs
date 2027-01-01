use super::*;
use crate::recalls::{PendingBinding, PendingBindingApproach, PreparedBindingObject};
use bace_interactions::BindingKind;
impl Kernel {
    pub fn preflight_binding_objects(
        &self,
        objects: &[PreparedBindingObject],
    ) -> Result<(), RecallError> {
        if self.recalls.bindings.len().saturating_add(objects.len()) > 4096 {
            return Err(RecallError::Capacity);
        }
        let mut ids = std::collections::BTreeSet::new();
        for object in objects {
            if object.entity.0 == 0
                || object.kind == BindingKind::PkLite
                || (object.kind == BindingKind::PkAltar) != object.altar.is_some()
                || object.altar.as_deref().is_some_and(|altar| !altar.valid())
                || !object.use_radius.is_finite()
                || !(0.0..=100.).contains(&object.use_radius)
                || object.use_message.len() > 4096
                || !ids.insert(object.entity)
                || self.recalls.bindings.contains_key(&object.entity)
            {
                return Err(RecallError::Invalid);
            }
        }
        Ok(())
    }
    pub fn register_binding_object(
        &mut self,
        object: PreparedBindingObject,
    ) -> Result<(), RecallError> {
        self.preflight_binding_objects(std::slice::from_ref(&object))?;
        if self.world.body(object.entity).is_err() {
            return Err(RecallError::Invalid);
        }
        self.recalls.bindings.insert(object.entity, object);
        Ok(())
    }
    pub fn unregister_binding_objects(&mut self, objects: &[EntityId]) -> Result<(), RecallError> {
        let affected: Vec<_> = self
            .recalls
            .pending_bindings
            .iter()
            .filter_map(|(&actor, p)| {
                objects
                    .contains(&p.object)
                    .then_some((actor, p.context, p.motion_owner))
            })
            .collect();
        let approaching: Vec<_> = self
            .recalls
            .binding_approaches
            .iter()
            .filter_map(|(&actor, p)| objects.contains(&p.object).then_some(actor))
            .collect();
        if self
            .recalls
            .events
            .len()
            .saturating_add(affected.len())
            .saturating_add(approaching.len())
            > self.recalls.capacity
        {
            return Err(RecallError::Capacity);
        }
        for &(actor, _, owner) in &affected {
            if !self.stop_binding_motion(actor, owner) {
                return Err(RecallError::Busy);
            }
        }
        for (actor, context, _) in affected {
            self.recalls.pending_bindings.remove(&actor);
            self.recalls
                .events
                .push_back(RecallEvent::Cancelled { context });
        }
        for actor in approaching {
            let approach = self
                .recalls
                .binding_approaches
                .remove(&actor)
                .expect("indexed");
            approach.movement.stop(&mut self.world, actor);
            self.recalls.events.push_back(RecallEvent::Cancelled {
                context: approach.context,
            });
        }
        for object in objects {
            self.recalls.bindings.remove(object);
        }
        Ok(())
    }
    pub(super) fn binding_in_range(
        &self,
        actor: EntityId,
        object: &PreparedBindingObject,
    ) -> Result<bool, RecallError> {
        super::super::world_use::within_use_radius(
            &self.world,
            actor,
            object.entity,
            object.use_radius,
        )
        .map_err(|error| match error {
            super::super::world_use::WorldUseError::MissingContent => RecallError::MissingAssets,
            _ => RecallError::Invalid,
        })
    }
    pub(super) fn start_binding(
        &mut self,
        context: ActionContext,
        object: EntityId,
        animation_seconds: f64,
        style: Option<Arc<bace_motion::PreparedMotionChain>>,
        motion: Option<Arc<bace_motion::PreparedMotionChain>>,
    ) -> Result<(), RecallError> {
        let lite = object == context.actor && motion.is_some();
        if lite {
            let access = self.pk_access(context.actor, None)?;
            if let Err(reason) = access.enter_lite() {
                self.pk_finished(context, reason, None);
                return Ok(());
            }
        }
        if self
            .world
            .combatant(context.actor)
            .is_none_or(|c| c.health() == 0)
        {
            return Err(RecallError::Busy);
        }
        if self.recall_access(context.actor)?.busy
            || self.recalls.pending_bindings.len() >= self.recalls.capacity
            || self.recalls.binding_approaches.contains_key(&context.actor)
        {
            return Err(RecallError::Busy);
        }
        if !lite {
            let object = self
                .recalls
                .bindings
                .get(&object)
                .ok_or(RecallError::MissingAssets)?
                .clone();
            if (object.kind == BindingKind::PkAltar) != motion.is_none() {
                return Err(RecallError::Invalid);
            }
            if object.kind != BindingKind::PkAltar {
                let relation = self.allegiance_relation(context.actor);
                bace_interactions::check_binding(
                    &self.recall_policy,
                    object.kind,
                    relation.is_some(),
                    relation.map_or(0, |r| r.officer_level),
                )?;
            }
            if !self.binding_in_range(context.actor, &object)? {
                if self.recalls.binding_approaches.len() >= self.recalls.capacity {
                    return Err(RecallError::Capacity);
                }
                let mut movement = super::super::world_use::WorldApproach::new(self.tick);
                if movement
                    .advance(
                        &mut self.world,
                        context.actor,
                        object.entity,
                        object.use_radius,
                    )
                    .is_err()
                {
                    movement.stop(&mut self.world, context.actor);
                    return Err(RecallError::MovedTooFar);
                }
                self.recalls.binding_approaches.insert(
                    context.actor,
                    PendingBindingApproach {
                        context,
                        object: object.entity,
                        animation_seconds,
                        style,
                        motion,
                        movement,
                    },
                );
                return Ok(());
            }
            if let Some(altar) = object.altar.as_deref() {
                return self.start_altar(context, &object, altar);
            }
        }
        let motion = motion.ok_or(RecallError::MissingAssets)?;
        self.begin_sanctuary_action(
            context,
            object,
            animation_seconds,
            (style, motion),
            lite,
            None,
        )
    }

    pub(super) fn begin_sanctuary_action(
        &mut self,
        context: ActionContext,
        object: EntityId,
        animation_seconds: f64,
        (style, motion): crate::recalls::PreparedRecallChains,
        lite: bool,
        gem: Option<crate::recalls::PendingGem>,
    ) -> Result<(), RecallError> {
        let delay =
            bace_interactions::recall_delay_ticks(RecallKind::Lifestone, animation_seconds)?;
        let due = self.tick.checked_add(delay).ok_or(RecallError::Invalid)?;
        let motion_owner = self
            .recalls
            .next
            .checked_add(1)
            .ok_or(RecallError::Capacity)?;
        let start_epoch = self
            .world
            .actor_state(context.actor)
            .map_err(|_| RecallError::Stale)?
            .1
            .epoch();
        let has_style = style.is_some();
        self.begin_binding_motion(
            context.actor,
            motion_owner,
            style,
            motion,
            if lite { 0x1000_0167 } else { 0x1000_0057 },
        )?;
        self.recalls.next = motion_owner;
        self.recalls.pending_bindings.insert(
            context.actor,
            PendingBinding {
                gem,
                context,
                object,
                due,
                motion_owner,
                start_epoch,
                completed: None,
                action_sequence: if has_style { 2 } else { 1 },
                action_started: !has_style,
                action_announced: !has_style,
                pk: lite.then_some(bace_interactions::bindings::PkResponse::EnteredLite),
            },
        );
        self.recalls.events.push_back(RecallEvent::BindingStarted {
            context,
            object,
            until_tick: due,
        });
        Ok(())
    }
    pub(super) fn step_binding_approaches(&mut self) {
        self.recalls.scratch.clear();
        self.recalls
            .scratch
            .extend(self.recalls.binding_approaches.keys().copied().take(32));
        for index in 0..self.recalls.scratch.len() {
            if self.recalls.events.len() >= self.recalls.capacity {
                break;
            }
            let actor = self.recalls.scratch[index];
            let Some(mut approach) = self.recalls.binding_approaches.remove(&actor) else {
                continue;
            };
            let object = self.recalls.bindings.get(&approach.object).cloned();
            let result = if self.tick.saturating_sub(approach.movement.started_tick) >= 450
                || self.characters.get(actor).is_none()
                || self.world.is_in_portal_transit(actor)
            {
                Err(RecallError::MovedTooFar)
            } else if let Some(object) = object {
                match self.binding_in_range(actor, &object) {
                    Ok(true) => {
                        approach.movement.stop(&mut self.world, actor);
                        match self.start_binding(
                            approach.context,
                            approach.object,
                            approach.animation_seconds,
                            approach.style,
                            approach.motion,
                        ) {
                            Ok(()) => continue,
                            Err(error) => {
                                self.recalls.events.push_back(RecallEvent::Rejected {
                                    context: approach.context,
                                    error,
                                });
                                continue;
                            }
                        }
                    }
                    Ok(false) => approach
                        .movement
                        .advance(&mut self.world, actor, object.entity, object.use_radius)
                        .map_err(|_| RecallError::MovedTooFar),
                    Err(error) => Err(error),
                }
            } else {
                Err(RecallError::MissingAssets)
            };
            if let Err(error) = result {
                approach.movement.stop(&mut self.world, actor);
                self.recalls.events.push_back(RecallEvent::Rejected {
                    context: approach.context,
                    error,
                });
            } else {
                self.recalls.binding_approaches.insert(actor, approach);
            }
        }
    }
    pub(super) fn step_bindings(&mut self) {
        self.recalls.scratch.clear();
        // Interruptions are edge-triggered. Even when delivery is saturated,
        // latch movement for every pending gem before the next controls arrive.
        for (&id, p) in &mut self.recalls.pending_bindings {
            if p.gem.is_some()
                && self.world.body(id).is_ok_and(|body| {
                    body.has_manual_translation()
                        || body.jump_pending()
                        || !body.accepted().grounded()
                })
            {
                p.completed = Some(false);
            }
            if self.recalls.scratch.len() < 32
                && (p.due <= self.tick
                    || p.completed == Some(false)
                    || p.action_started && !p.action_announced
                    || !self
                        .world
                        .actor_state(id)
                        .is_ok_and(|(_, state)| state.epoch() == p.start_epoch))
            {
                self.recalls.scratch.push(id);
            }
        }
        for i in 0..self.recalls.scratch.len() {
            if self.recalls.events.len() >= self.recalls.capacity {
                break;
            }
            let actor = self.recalls.scratch[i];
            let p = &self.recalls.pending_bindings[&actor];
            let (context, object, action_ready) =
                (p.context, p.object, p.action_started && !p.action_announced);
            let cancelled = p.completed == Some(false)
                || !self
                    .world
                    .actor_state(actor)
                    .is_ok_and(|(_, state)| state.epoch() == p.start_epoch);
            if action_ready && !(cancelled && p.gem.is_some()) {
                self.recalls
                    .events
                    .push_back(RecallEvent::BindingActionStarted { context, object });
                self.recalls
                    .pending_bindings
                    .get_mut(&actor)
                    .expect("retained binding")
                    .action_announced = true;
                if self.recalls.events.len() >= self.recalls.capacity {
                    continue;
                }
            }
            let p = &self.recalls.pending_bindings[&actor];
            if !cancelled && p.due > self.tick {
                continue;
            }
            let pk = p.pk;
            let gem = p.gem;
            if !cancelled && gem.is_some() && p.completed != Some(true) {
                continue;
            }
            if !cancelled
                && pk == Some(bace_interactions::bindings::PkResponse::EnteredLite)
                && p.completed != Some(true)
            {
                continue;
            }
            if !self.stop_binding_motion(actor, p.motion_owner) {
                continue;
            }
            if cancelled {
                self.recalls
                    .events
                    .push_back(RecallEvent::Cancelled { context });
                self.recalls.pending_bindings.remove(&actor);
                continue;
            }
            if let Some(pending) = gem {
                let result =
                    self.finish_facility_hub(context, object, pending.program, pending.start);
                self.recalls
                    .events
                    .push_back(RecallEvent::FacilityHubResult { context, result });
                self.recalls.pending_bindings.remove(&actor);
                continue;
            }
            if let Some(response) = pk {
                match self.complete_pk_binding(context, object, response) {
                    Err(RecallError::Busy | RecallError::Capacity) => continue,
                    Err(error) => self
                        .recalls
                        .events
                        .push_back(RecallEvent::Rejected { context, error }),
                    Ok(()) => (),
                }
                self.recalls.pending_bindings.remove(&actor);
                continue;
            }
            match self.finish_binding(context, object) {
                Err(RecallError::Capacity | RecallError::Busy) => continue,
                Err(error) => self
                    .recalls
                    .events
                    .push_back(RecallEvent::Rejected { context, error }),
                Ok((operation, allegiance, use_message, stamina_after)) => {
                    self.recalls.events.push_back(RecallEvent::BindingStaged {
                        context,
                        object,
                        operation,
                        allegiance,
                        use_message,
                        stamina_after,
                    })
                }
            }
            self.recalls.pending_bindings.remove(&actor);
        }
    }
    fn finish_binding(
        &mut self,
        context: ActionContext,
        object: EntityId,
    ) -> Result<(u64, bool, Arc<str>, Option<u32>), RecallError> {
        if self
            .world
            .combatant(context.actor)
            .is_none_or(|c| c.health() == 0)
        {
            return Err(RecallError::Invalid);
        }
        let object = self
            .recalls
            .bindings
            .get(&object)
            .ok_or(RecallError::MissingAssets)?
            .clone();
        let within = self.binding_in_range(context.actor, &object)?;
        let position = self.accepted_portal_position(context.actor)?;
        let stamina = self
            .world
            .vital(context.actor, bace_entity::EntityVital::Stamina)
            .map_err(|_| RecallError::MissingAssets)?
            .current;
        let effect = bace_interactions::complete_binding(object.kind, position, within, stamina)?;
        match object.kind {
            BindingKind::PkAltar | BindingKind::PkLite => Err(RecallError::Invalid),
            BindingKind::Allegiance => {
                let result = self
                    .prepare_allegiance_sanctuary(
                        context.actor,
                        bace_gameplay_api::social::AllegianceSanctuary {
                            cell: position.cell,
                            origin: position.origin,
                            rotation: position.rotation,
                        },
                    )
                    .map_err(|e| match e {
                        bace_gameplay_api::social::SocialError::Busy
                        | bace_gameplay_api::social::SocialError::Capacity => RecallError::Busy,
                        _ => RecallError::NoAllegiance,
                    })?;
                Ok((result.operation, true, object.use_message, None))
            }
            BindingKind::Lifestone => self
                .stage_lifestone_binding(
                    context.actor,
                    effect.sanctuary,
                    stamina,
                    effect.stamina_after.expect("lifestone stamina"),
                )
                .map(|op| (op, false, object.use_message, effect.stamina_after)),
        }
    }
}
