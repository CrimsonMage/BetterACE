//! Hold stop evidence only for the current manual movement and session.
use super::*;
use bace_gameplay_api::locomotion::{LocomotionCommand, LocomotionRequest};
use bace_physics::IdleStop;

pub(super) struct PendingStop {
    binding: CharacterBinding,
    epoch: u16,
    cell: CellId,
    trace: IdleStop,
}

impl Kernel {
    pub(super) fn observe_stop(&mut self, command: LocomotionCommand) {
        let actor = command.context.actor;
        let (Some(binding), Ok((cell, state)), Ok(body)) = (
            self.characters.entered_binding(actor),
            self.world.actor_state(actor),
            self.world.body(actor),
        ) else {
            return;
        };
        let Some((id, origin)) = command.reported_stop else {
            self.idle_stops.remove(&actor);
            return;
        };
        let report = Vec3::new(origin[0], origin[1], origin[2]);
        if !report.is_finite()
            || cell.0 != id
            || !state.grounded()
            || body.jump_pending()
            || body.resting()
            || body.manual_turning()
            || matches!(command.request, LocomotionRequest::Jump { .. })
        {
            self.idle_stops.remove(&actor);
            return;
        }
        if matches!(command.request, LocomotionRequest::State(_))
            && body
                .locomotion_projection()
                .is_some_and(|(_, m)| m.forward_motion != 0x4100_0003 || m.side_rate != 0.)
            && body.has_manual_translation()
        {
            self.idle_stops.insert(
                actor,
                PendingStop {
                    binding,
                    cell,
                    epoch: state.epoch(),
                    trace: IdleStop::default(),
                },
            );
        } else if let Some(stop) = self.idle_stops.get_mut(&actor) {
            if stop.binding != binding
                || stop.epoch != state.epoch()
                || stop.cell != cell
                || stop.trace.replaying() && matches!(command.request, LocomotionRequest::State(_))
            {
                self.idle_stops.remove(&actor);
            } else if !body.has_manual_translation()
                || matches!(command.request, LocomotionRequest::State(_))
            {
                stop.trace.observe(report);
            }
        }
    }

    pub(super) fn advance_idle_stops(&mut self) {
        let mut stops = std::mem::take(&mut self.idle_stops);
        stops.retain(|&actor, stop| {
            if self.characters.entered_binding(actor) != Some(stop.binding)
                || !self
                    .world
                    .actor_state(actor)
                    .is_ok_and(|(cell, state)| cell == stop.cell && state.epoch() == stop.epoch)
                || self.world.combatant(actor).is_none_or(|c| c.health() == 0)
                || self.world.retirement_held(actor)
                || self.world.is_in_portal_transit(actor)
                || self.portals.reserved(actor)
                || self.player_death_pending(actor)
                || self.recall_busy(actor)
                || self.combat.active(actor)
            {
                return false;
            }
            let busy = self.magic.busy(actor)
                || self.world.motion_busy(actor)
                || self.world.has_pending_action_motion(actor)
                || self.characters.reserved(actor)
                || self.inventory.reserved(actor)
                || self.npcs.reserved(actor)
                || self.housing.reserved(actor);
            self.world
                .body_mut(actor)
                .is_ok_and(|body| stop.trace.advance(body, busy))
        });
        self.idle_stops = stops;
    }
}
