//! Authenticated raw controls select only cold admitted motion/capability assets.
//! Client facing steers manual motion; origin and contact remain observations.
use super::*;
use bace_entity::{EntityVital, VitalMutation};
use bace_gameplay_api::locomotion::*;
use bace_motion::{RawLocomotion, interpret_raw_controls};
impl Kernel {
    /// Internal intent lane. Network players must use authenticated locomotion.
    pub(super) fn submit_movement(
        &mut self,
        actor: EntityId,
        epoch: u16,
        sequence: u32,
        intent: bace_motion::MotionIntent,
    ) -> Result<(), WorldError> {
        let body = self.world.body(actor)?;
        body.validate_intent(epoch, sequence, intent)?;
        if intent.wants_jump() || body.translates(intent) {
            if body.collision_shape().is_some() && self.magic.busy(actor) {
                return Err(WorldError::MotionBusy);
            }
            if self
                .combat
                .interrupt_for_locomotion(&mut self.world, actor)
                .map_err(|_| WorldError::MotionBusy)?
            {
                self.magic.set_damage_target(actor, None);
            }
        }
        self.world
            .body_mut(actor)?
            .submit_intent(epoch, sequence, intent)
            .map_err(WorldError::from)?;
        self.combat.stop_physical_approach(&mut self.world, actor);
        Ok(())
    }

    pub fn apply_locomotion(&mut self, command: LocomotionCommand) -> LocomotionOutcome {
        let result = self.apply_locomotion_inner(command);
        if result.is_ok() {
            self.observe_stop(command);
        }
        LocomotionOutcome {
            correlation: command.correlation,
            context: command.context,
            tick: self.tick,
            result,
        }
    }
    fn apply_locomotion_inner(
        &mut self,
        command: LocomotionCommand,
    ) -> Result<LocomotionAccepted, LocomotionRejection> {
        use LocomotionRejection as E;
        let context = command.context;
        let actor = context.actor;
        if command.correlation == 0 {
            return Err(E::Invalid);
        }
        self.characters
            .authorize_locomotion(context, self.world.body(actor).is_ok())
            .map_err(|_| E::NotBound)?;
        if !self.characters.entered(actor) {
            return Err(E::NotBound);
        }
        if self.characters.reserved(actor)
            || self.inventory.reserved(actor)
            || self.npcs.reserved(actor)
            || self.housing.reserved(actor)
            || self.world.retirement_held(actor)
            || self.world.is_in_portal_transit(actor)
        {
            return Err(E::Busy);
        }
        let body = self.world.body(actor).map_err(|_| E::NotBound)?;
        if body.accepted().epoch() != command.teleport {
            return Err(E::Stale);
        }
        if body.collision_shape().is_none()
            || self.world.combatant(actor).is_none_or(|c| c.health() == 0)
        {
            return Err(E::Invalid);
        }
        let mut stamina = None;
        match command.request {
            LocomotionRequest::ObservePosition => {
                if let Some(heading) = command.manual_heading {
                    self.world
                        .body_mut(actor)
                        .map_err(|_| E::NotBound)?
                        .observe_client_heading(command.teleport, context.sequence, heading)
                        .map_err(physics_error)?;
                }
            }
            LocomotionRequest::State(raw) => {
                let mut controls = interpret_raw_controls(RawLocomotion {
                    current_hold: raw.current_hold,
                    forward: raw.forward,
                    sidestep: raw.sidestep,
                    turn: raw.turn,
                })
                .map_err(|_| E::Invalid)?;
                // ACE 47edade3 Player_Tick.OnMoveToState_ServerMethod clears stale movement
                // during a standing charge. Validate all axes first and keep turn.
                if raw.standing_long_jump {
                    controls.forward = 0.;
                    controls.forward_scale = 1.;
                    controls.sidestep = 0.;
                }
                let style = self
                    .world
                    .source_motion_state(actor)
                    .map(|state| state.style)
                    .or_else(|| body.prepared_locomotion_style())
                    .ok_or(E::MissingAssets)?;
                if raw.style != style {
                    return Err(E::Stale);
                }
                let profile = self
                    .world
                    .locomotion_style(actor, style)
                    .cloned()
                    .ok_or(E::MissingAssets)?;
                if let Some(rest) = controls.rest {
                    if style != 0x8000_003d
                        || self.world.combatant(actor).is_none_or(|c| c.mode() != 1)
                    {
                        return Err(E::Invalid);
                    }
                    if !profile.rest.contains_key(&rest) {
                        return Err(E::MissingAssets);
                    }
                    if !self.world.permits_manual_rest(actor)
                        || self.combat.active(actor)
                        || self.magic.busy(actor)
                        || self.recall_busy(actor)
                        || self.portals.reserved(actor)
                        || self.player_death_pending(actor)
                    {
                        return Err(E::Busy);
                    }
                }
                let run = self.live_run_rate(actor)?;
                if controls.forward != 0. || controls.sidestep != 0. {
                    self.world
                        .body(actor)
                        .map_err(|_| E::NotBound)?
                        .validate_animated_axes(
                            command.teleport,
                            context.sequence,
                            &profile,
                            controls,
                            run,
                            command.manual_heading,
                        )
                        .map_err(physics_error)?;
                    if self.magic.busy(actor) && !self.magic.allows_player_slide(actor, &self.world)
                    {
                        return Err(E::Busy);
                    }
                    self.interrupt_attack_for_translation(actor)?;
                }
                let body = self.world.body_mut(actor).map_err(|_| E::NotBound)?;
                body.submit_animated_axes(
                    command.teleport,
                    context.sequence,
                    profile,
                    controls,
                    run,
                    command.manual_heading,
                )
                .map_err(physics_error)?;
                if raw.standing_long_jump {
                    body.cancel_manual_link();
                }
                self.combat.stop_physical_approach(&mut self.world, actor);
                // Pinned ACE GameActionMoveToState stops a pending MoveToObject
                // use chain when the player resumes manual movement. The body
                // has already superseded that controller; release its visible
                // goal and retain one successful UseDone for PollUse.
                self.cancel_player_npc_approach(actor);
                self.cancel_gift_approach(actor);
                self.doors.cancel_approach(actor, &mut self.world);
            }
            LocomotionRequest::Jump { extent } => {
                // ACE MotionInterp.motion_allows_jump and retail CMotionInterp
                // 0x00527A50 reject jump charge until these poses end.
                if !(0.0..=1.0).contains(&extent)
                    || body.locomotion_projection().is_some_and(|(_, drive)| {
                        matches!(drive.forward_motion, 0x4100_0012..=0x4100_0014)
                    })
                {
                    return Err(E::Invalid);
                }
                let translating =
                    body.has_manual_translation() && body.locomotion_projection().is_some();
                let (strength, skill, augment, _) = self.locomotion_attributes(actor, 22)?;
                let burden = self.actor_inventory_burden(actor).map_err(|_| E::Busy)?;
                let load = bace_character::encumbrance(strength, augment, burden)
                    .map_err(|_| E::Invalid)?;
                if !load.permits_jump() {
                    return Err(E::TooEncumbered);
                }
                let before = self
                    .world
                    .vital(actor, EntityVital::Stamina)
                    .map_err(|_| E::MissingAssets)?
                    .current;
                let proposal = bace_character::jump_proposal(bace_character::JumpInput {
                    skill: if before == 0 { 0 } else { skill },
                    burden: load.ratio,
                    // ACE Physics/Common/WeenieObject.InqJumpVelocity passes
                    // literal1.0; visual DefaultScale only affects RunRate.
                    scale: 1.0,
                    extent,
                    stamina: before,
                    pk_timer_active: self.pk_timer_active(actor),
                })
                .map_err(|e| {
                    if e == bace_character::LocomotionError::TooTired {
                        E::TooTired
                    } else {
                        E::Invalid
                    }
                })?;
                self.world
                    .body(actor)
                    .map_err(|_| E::NotBound)?
                    .validate_jump_command(command.teleport, context.sequence, proposal.height)
                    .map_err(physics_error)?;
                // MotionInterp.get_state_velocity queries the live run cap
                // before debiting stamina, even for a previously held drive.
                let run_rate = if translating {
                    let rate = self.run_rate_with_burden(actor, burden)?;
                    if !(0.0..=20.0).contains(&rate) {
                        return Err(E::Invalid);
                    }
                    rate
                } else {
                    // Ready and turn-only drives have no planar component.
                    1.0
                };
                let change = VitalMutation {
                    actor,
                    vital: EntityVital::Stamina,
                    before,
                    after: proposal.remaining_stamina,
                };
                self.world
                    .validate_vital_batch(&[change], None)
                    .map_err(|_| E::Busy)?;
                if self.magic.busy(actor) {
                    return Err(E::Busy);
                }
                self.interrupt_attack_for_translation(actor)?;
                self.world
                    .body_mut(actor)
                    .map_err(|_| E::NotBound)?
                    .authorize_jump_command_with_run_rate(
                        command.teleport,
                        context.sequence,
                        proposal.height,
                        run_rate,
                    )
                    .expect("same-owner preflighted jump");
                self.world
                    .apply_vital_batch(&[change], None)
                    .expect("same-owner preflighted stamina");
                // ACE GameActionJump also cancels the player's MoveTo use
                // chains. Finish their retained Use only after accepting jump.
                self.cancel_player_npc_approach(actor);
                self.cancel_gift_approach(actor);
                self.doors.cancel_approach(actor, &mut self.world);
                stamina = Some((before, proposal.remaining_stamina));
            }
        }
        Ok(LocomotionAccepted {
            vital_revision: self.world.combatant(actor).ok_or(E::NotBound)?.revision(),
            view: self
                .world
                .accepted_object_view(actor)
                .map_err(|_| E::MissingAssets)?,
            stamina,
        })
    }
    // Only validated manual translation can interrupt a swing. A stale
    // packet cannot cancel combat or spend stamina. Jump admission is
    // independent of the manual movement allowed during a spell gesture.
    fn interrupt_attack_for_translation(
        &mut self,
        actor: EntityId,
    ) -> Result<(), LocomotionRejection> {
        if self
            .combat
            .interrupt_for_locomotion(&mut self.world, actor)
            .map_err(|_| LocomotionRejection::Busy)?
        {
            self.magic.set_damage_target(actor, None);
        }
        Ok(())
    }

    fn locomotion_attributes(
        &mut self,
        actor: EntityId,
        skill: u32,
    ) -> Result<(u32, u32, u32, f32), LocomotionRejection> {
        use LocomotionRejection as E;
        self.refresh_character_skills(actor).map_err(|_| E::Busy)?;
        let profile = self
            .combat
            .physical_profile(actor)
            .ok_or(E::MissingAssets)?;
        let skill = profile
            .skills
            .iter()
            .find(|(id, _)| *id == skill)
            .map(|(_, value)| value.current)
            .ok_or(E::MissingAssets)?;
        let source = self
            .combat
            .physical_refresh_source(actor)
            .ok_or(E::MissingAssets)?;
        let augment = source
            .weenie
            .properties
            .ints
            .iter()
            .find(|p| p.id == 230)
            .map_or(0, |p| p.value.max(0) as u32);
        let scale = source
            .weenie
            .properties
            .floats
            .iter()
            .find(|p| p.id == 39)
            .map_or(1.0, |p| p.value) as f32;
        Ok((profile.strength, skill, augment, scale))
    }
    fn live_run_rate(&mut self, actor: EntityId) -> Result<f32, LocomotionRejection> {
        use LocomotionRejection as E;
        let burden = self.actor_inventory_burden(actor).map_err(|_| E::Busy)?;
        self.run_rate_with_burden(actor, burden)
    }
    fn run_rate_with_burden(
        &mut self,
        actor: EntityId,
        burden: u64,
    ) -> Result<f32, LocomotionRejection> {
        use LocomotionRejection as E;
        let (strength, skill, augment, scale) = self.locomotion_attributes(actor, 24)?;
        let burden = bace_character::encumbrance(strength, augment, burden)
            .map_err(|_| E::Invalid)?
            .ratio;
        let exhausted = self
            .world
            .vital(actor, EntityVital::Stamina)
            .map_err(|_| E::MissingAssets)?
            .current
            == 0;
        bace_character::run_rate(bace_character::RunInput {
            skill,
            burden,
            scale,
            exhausted,
        })
        .map_err(|_| E::Invalid)
    }
    pub fn refresh_locomotion_actor(&mut self, actor: EntityId) -> Result<(), LocomotionRejection> {
        let rate = self.live_run_rate(actor)?;
        let profile = self
            .world
            .body(actor)
            .map_err(|_| LocomotionRejection::NotBound)?
            .animated_locomotion()
            .cloned()
            .ok_or(LocomotionRejection::MissingAssets)?;
        self.world
            .body_mut(actor)
            .map_err(|_| LocomotionRejection::NotBound)?
            .refresh_locomotion(&profile.profile, rate)
            .map_err(physics_error)
    }
}
fn physics_error(error: bace_physics::PhysicsError) -> LocomotionRejection {
    match error {
        bace_physics::PhysicsError::StaleEpoch | bace_physics::PhysicsError::StaleSequence => {
            LocomotionRejection::Stale
        }
        _ => LocomotionRejection::Invalid,
    }
}
