//! ACE Player_Move.cs:37–115. Player Use and Give share a MoveTo chain.
//! Movement and the arrival check stay on the authoritative simulation owner.
use super::Kernel;
use crate::{NpcHandInRejection as Reject, NpcHandInRequest, NpcHandInTicket};
use bace_gameplay_api::visibility::{AcceptedMoveParameters, ServerMovementGoal};
use bace_gameplay_api::{ActionContext, NpcFailure};
use bace_geometry::Vec3;
use bace_motion::{MotionIntent, TurnControl, TurnIntent, heading_delta};
use bace_types::EntityId;
mod deed;
#[cfg(test)]
mod tests;

#[derive(Clone)]
enum Action {
    Use { event: [u8; 16], operation: u64 },
    Give(NpcHandInRequest),
    Pet(PetOffer),
    Deed(Box<deed::Walk>),
}

#[derive(Clone, Copy)]
pub(in crate::kernel) struct PetOffer {
    pub correlation: u64,
    pub item: EntityId,
    pub revision: u64,
    pub amount: u32,
    pub radius: f32,
    pub device: EntityId,
    pub device_revision: u64,
    pub epoch: u16,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Poll {
    Use,
    Give(u64),
    Pet(ActionContext, u64),
    Deed(ActionContext),
}

impl Action {
    fn radius(&self, kernel: &Kernel, source: EntityId) -> Result<f32, NpcFailure> {
        match self {
            Self::Pet(offer) => Ok(offer.radius),
            _ => kernel
                .npcs
                .player_use_radius(source)
                .ok_or(NpcFailure::MissingActor),
        }
    }
}

#[derive(Clone)]
pub(in crate::kernel) struct Approach {
    context: ActionContext,
    source: EntityId,
    action: Action,
    control: Option<TurnControl>,
    started_tick: u64,
    cancelled: bool,
}

impl Kernel {
    pub(super) fn begin_player_npc_use(
        &mut self,
        context: ActionContext,
        source: EntityId,
        event: [u8; 16],
        operation: u64,
    ) -> Result<bool, NpcFailure> {
        self.check_approach(context.actor, source)?;
        if self
            .npcs
            .player_use_in_range(source, context.actor, &self.world)?
        {
            return self.activate_player_npc_use(context.actor, source, event, operation);
        }
        self.start_approach(context, source, Action::Use { event, operation })?;
        Ok(false)
    }

    pub(super) fn begin_npc_handin(
        &mut self,
        request: NpcHandInRequest,
    ) -> Result<Option<NpcHandInTicket>, Reject> {
        let context = request.context;
        let source = request.source;
        self.check_approach(context.actor, source)?;
        if self
            .npcs
            .player_use_in_range(source, context.actor, &self.world)?
        {
            return self.try_npc_handin(request, false).map(Some);
        }
        // Player_Inventory.cs:3190–3257. Validate the carried graph before
        // walking. No inventory reservation or script selection until arrival.
        self.validate_handin_offer(&request)?;
        self.characters
            .authorize(context, self.world.body(context.actor).is_ok())
            .map_err(|_| NpcFailure::InvalidInput)?;
        self.start_approach(context, source, Action::Give(request))?;
        Ok(None)
    }

    fn check_approach(&self, actor: EntityId, source: EntityId) -> Result<(), NpcFailure> {
        if self.npc_player_uses.contains_key(&actor)
            || self
                .npc_player_uses
                .values()
                .any(|use_| use_.source == source)
        {
            return Err(NpcFailure::DurabilityPending);
        }
        Ok(())
    }

    fn start_approach(
        &mut self,
        context: ActionContext,
        source: EntityId,
        action: Action,
    ) -> Result<(), NpcFailure> {
        // The signed portal threshold uses a separate MoveToPosition chain.
        if action.radius(self, source)? < 0.0 {
            return Err(NpcFailure::InvalidInput);
        }
        if self.npc_player_uses.len() >= self.capacity {
            return Err(NpcFailure::Capacity);
        }
        let mut approach = Approach {
            context,
            source,
            action,
            control: None,
            started_tick: self.tick,
            cancelled: false,
        };
        if let Err(error) = self.advance_player_npc_approach(&mut approach) {
            self.finish_player_npc_approach(&approach);
            return Err(error);
        }
        self.npc_player_uses.insert(context.actor, approach);
        Ok(())
    }

    pub fn poll_player_npc_use(
        &mut self,
        actor: EntityId,
        source: EntityId,
    ) -> Result<bool, NpcFailure> {
        match self.poll_approach(actor, source, Poll::Use, false)? {
            Some(Action::Use { event, operation }) => {
                self.activate_player_npc_use(actor, source, event, operation)
            }
            Some(_) => Err(NpcFailure::Conflict),
            None => Ok(false),
        }
    }

    pub(super) fn poll_npc_handin(
        &mut self,
        actor: EntityId,
        source: EntityId,
        operation: u64,
        cancel: bool,
    ) -> Result<Option<NpcHandInTicket>, Reject> {
        match self.poll_approach(actor, source, Poll::Give(operation), cancel) {
            Ok(Some(Action::Give(request))) => self.try_npc_handin(request, true).map(Some),
            Ok(Some(_)) => Err(NpcFailure::Conflict.into()),
            Ok(None) => Ok(None),
            Err(NpcFailure::Cancelled) => Err(Reject::Cancelled),
            Err(error) => Err(error.into()),
        }
    }

    pub(in crate::kernel) fn walk_to_pet(
        &mut self,
        context: ActionContext,
        pet: EntityId,
        offer: PetOffer,
    ) -> Result<(), NpcFailure> {
        self.check_approach(context.actor, pet)?;
        self.start_approach(context, pet, Action::Pet(offer))
    }

    pub(in crate::kernel) fn poll_walk_to_pet(
        &mut self,
        context: ActionContext,
        pet: EntityId,
        correlation: u64,
        cancel: bool,
    ) -> Result<Option<PetOffer>, NpcFailure> {
        match self.poll_approach(context.actor, pet, Poll::Pet(context, correlation), cancel)? {
            Some(Action::Pet(offer)) => Ok(Some(offer)),
            None => Ok(None),
            _ => Err(NpcFailure::Conflict),
        }
    }

    fn poll_approach(
        &mut self,
        actor: EntityId,
        source: EntityId,
        expected: Poll,
        cancel: bool,
    ) -> Result<Option<Action>, NpcFailure> {
        let mut approach = self
            .npc_player_uses
            .remove(&actor)
            .ok_or(NpcFailure::Conflict)?;
        let pending = match &approach.action {
            Action::Use { .. } => Poll::Use,
            Action::Give(request) => Poll::Give(request.operation),
            Action::Pet(offer) => Poll::Pet(approach.context, offer.correlation),
            Action::Deed(_) => Poll::Deed(approach.context),
        };
        if approach.source != source || pending != expected {
            self.npc_player_uses.insert(actor, approach);
            return Err(NpcFailure::Conflict);
        }
        // A canceled Use completes without activation. Give returns the
        // private InventoryServerSaveFailed(ActionCancelled) instead.
        if approach.cancelled {
            return if expected != Poll::Use {
                Err(NpcFailure::Cancelled)
            } else {
                Ok(None)
            };
        }
        if cancel
            || self.tick.saturating_sub(approach.started_tick) >= 450
            || self.characters.get(actor).is_none()
            || self.world.is_in_portal_transit(actor)
        {
            self.finish_player_npc_approach(&approach);
            return Err(NpcFailure::Cancelled);
        }
        let range = match &approach.action {
            Action::Pet(offer) => self
                .pet_give_in_range(approach.context, source, *offer)
                .map_err(|_| NpcFailure::Cancelled),
            Action::Deed(walk) => walk.in_range(self, source),
            _ => self.npcs.player_use_in_range(source, actor, &self.world),
        };
        let in_range = match range {
            Ok(value) => value,
            Err(error) => {
                self.finish_player_npc_approach(&approach);
                return Err(error);
            }
        };
        if in_range {
            self.finish_player_npc_approach(&approach);
            return Ok(Some(approach.action));
        }
        if let Err(error) = self.advance_player_npc_approach(&mut approach) {
            self.finish_player_npc_approach(&approach);
            return Err(error);
        }
        self.npc_player_uses.insert(actor, approach);
        Ok(None)
    }

    fn activate_player_npc_use(
        &mut self,
        actor: EntityId,
        source: EntityId,
        event: [u8; 16],
        operation: u64,
    ) -> Result<bool, NpcFailure> {
        self.activate_scripted_object(source, actor, operation, Some(event))
    }

    pub(in crate::kernel) fn finish_player_npc_approach(&mut self, approach: &Approach) {
        self.release_approach_control(approach.context.actor, approach.control);
    }

    fn release_approach_control(&mut self, actor: EntityId, control: Option<TurnControl>) {
        if let Some(control) = control {
            self.world.finish_server_move(actor, control);
            if let Ok(body) = self.world.body_mut(actor) {
                body.finish_server_turn(control);
            }
            self.world.clear_movement_goal(actor, control);
        }
    }

    pub(in crate::kernel) fn cancel_player_npc_approach(&mut self, actor: EntityId) {
        let Some(approach) = self.npc_player_uses.get_mut(&actor) else {
            return;
        };
        if approach.cancelled {
            return;
        }
        approach.cancelled = true;
        let control = approach.control.take();
        self.release_approach_control(actor, control);
    }

    fn advance_player_npc_approach(&mut self, approach: &mut Approach) -> Result<(), NpcFailure> {
        let actor = approach.context.actor;
        let (cell, accepted) = self
            .world
            .actor_state(actor)
            .map_err(|_| NpcFailure::MissingActor)?;
        let (target_cell, target) = self
            .world
            .actor_state(approach.source)
            .map_err(|_| NpcFailure::MissingActor)?;
        let mut target_position = target.position();
        if cell != target_cell {
            target_position = target_position
                + self
                    .world
                    .geometry()
                    .ok_or(NpcFailure::MissingContent)?
                    .frame_offset(cell.0, target_cell.0)
                    .map_err(|_| NpcFailure::MissingContent)?;
        }
        let offset = target_position - accepted.position();
        let heading = (-offset.x).atan2(offset.y);
        let delta = heading_delta(accepted.heading_radians(), heading)
            .map_err(|_| NpcFailure::InvalidInput)?;
        let turn = TurnIntent::new((delta / 0.25).clamp(-1.0, 1.0))
            .map_err(|_| NpcFailure::InvalidInput)?;
        let direction = if delta.abs() < 0.5 {
            offset * (1.0 / offset.length_squared().sqrt().max(0.001))
        } else {
            Vec3::ZERO
        };
        let intent = MotionIntent::new(direction, false).map_err(|_| NpcFailure::InvalidInput)?;
        let control = match approach.control {
            Some(control) => control,
            None => self
                .world
                .next_server_control(actor)
                .map_err(|_| NpcFailure::Capacity)?,
        };
        if approach.control.is_some() {
            self.world
                .continue_server_move(actor, accepted.epoch(), control, intent)
                .map_err(|_| NpcFailure::InvalidInput)?;
            self.world
                .body_mut(actor)
                .map_err(|_| NpcFailure::MissingActor)?
                .continue_server_turn(accepted.epoch(), control, turn)
                .map_err(|_| NpcFailure::InvalidInput)?;
        } else {
            self.world
                .begin_server_move(actor, accepted.epoch(), control, intent)
                .map_err(|_| NpcFailure::MissingContent)?;
            if self
                .world
                .body_mut(actor)
                .map_err(|_| NpcFailure::MissingActor)?
                .begin_server_turn(accepted.epoch(), control, turn)
                .is_err()
            {
                self.world.finish_server_move(actor, control);
                return Err(NpcFailure::InvalidInput);
            }
            approach.control = Some(control);
        }
        let run_rate = self
            .world
            .body(actor)
            .ok()
            .and_then(|body| body.locomotion_run_rate())
            .filter(|rate| (0.0..=20.0).contains(rate))
            .unwrap_or(1.0);
        let use_radius = approach.action.radius(self, approach.source)?;
        self.world
            .bind_movement_goal(
                actor,
                control,
                ServerMovementGoal::MoveToObject {
                    target: approach.source,
                    parameters: AcceptedMoveParameters {
                        flags: 0x1f09eff0,
                        distance_to_object: use_radius.max(0.0),
                        min_distance: 0.1,
                        fail_distance: 15.0,
                        speed: 1.0,
                        walk_run_threshold: 15.0,
                        desired_heading: 0.0,
                    },
                    run_rate,
                },
            )
            .map_err(|_| NpcFailure::InvalidInput)
    }
}
