//! Cast completion comes only from the same World's GDLE sequence owner.
use super::*;
use bace_motion::{MotionDomain, MotionExecutionEvent};
impl Magic {
    // GDLE 353cbab5 ClientEvents.cpp:3905–4045 accepts new movement after
    // SpellcastingManager.cpp:335–360 has stopped the old drive. Only the
    // matching gesture can share its cursor. A borrowed turn can be retaken
    // by a fresh manual press, as in CommandInterpreter.cpp:542–562.
    pub(crate) fn allows_player_slide(&self, actor: EntityId, world: &World) -> bool {
        let Some(attempt) = self.attempts.get(&actor) else {
            return false;
        };
        if !matches!(attempt.origin, CastOrigin::Player(_))
            || attempt.style_entry.is_some()
            || self.mode_change_reserved(actor)
            || !world.body(actor).is_ok_and(|body| {
                body.accepted().epoch() == attempt.origin_epoch
                    && body.accepted().grounded()
                    && !body.jump_pending()
            })
        {
            return false;
        }
        match attempt.driver.stage() {
            bace_magic::CastStage::Turning => true,
            bace_magic::CastStage::Gesture => attempt.motion.as_ref().is_some_and(|motion| {
                motion.completion.is_none()
                    && motion.due.is_none()
                    && world.active_slide_gesture(actor)
                        == Some(bace_motion::MotionToken {
                            domain: MotionDomain::Casting,
                            owner: attempt.cast,
                            sequence: motion.sequence,
                        })
            }),
            _ => false,
        }
    }

    pub(crate) fn enable_synthetic_cast_timing(&mut self) {
        self.synthetic_cast_timing = true;
    }
    pub(super) fn drain_motion_events(&mut self, world: &mut World) {
        self.drain_motion_events_for(world, None);
    }
    pub(super) fn drain_motion_events_for(
        &mut self,
        world: &mut World,
        mut current: Option<&mut Attempt>,
    ) {
        for _ in 0..4096 {
            if self.events.len() >= self.capacity {
                break;
            }
            let Some(event) = world.take_motion_event_for(MotionDomain::Casting) else {
                break;
            };
            // EndCast may already have published its result while the source
            // action and Ready suffix still execute. Preserve their trusted
            // hooks; they are projections, never permission to release a spell.
            if let MotionExecutionEvent::Hook {
                animation,
                frame,
                kind,
                payload,
            } = event.event
            {
                if world
                    .actor_state(event.actor)
                    .is_ok_and(|(_, state)| state.epoch() == event.epoch)
                {
                    self.events.push_back(MagicEvent::MotionHook {
                        actor: event.actor,
                        cast: event.token.owner,
                        sequence: event.token.sequence,
                        animation,
                        frame,
                        kind,
                        payload,
                    });
                }
                continue;
            }
            let local_matches = current
                .as_ref()
                .is_some_and(|a| a.origin.actor() == event.actor && a.cast == event.token.owner);
            let attempt = if local_matches {
                current.as_deref_mut()
            } else {
                self.attempts
                    .get_mut(&event.actor)
                    .filter(|a| a.cast == event.token.owner)
            };
            let Some(attempt) = attempt else {
                continue;
            };
            if let Some(entry) = attempt
                .style_entry
                .as_mut()
                .filter(|e| event.token.sequence == 1 && e.epoch == event.epoch)
            {
                match event.event {
                    MotionExecutionEvent::Completed => entry.completion = Some(true),
                    MotionExecutionEvent::Cancelled => entry.completion = Some(false),
                    MotionExecutionEvent::Hook { .. } => {}
                }
                continue;
            }
            let Some(motion) = attempt.motion.as_mut().filter(|m| {
                m.sequence == event.token.sequence && m.epoch == event.epoch && m.due.is_none()
            }) else {
                continue;
            };
            match event.event {
                MotionExecutionEvent::Completed => motion.completion = Some(true),
                MotionExecutionEvent::Cancelled => motion.completion = Some(false),
                MotionExecutionEvent::Hook { .. } => unreachable!("hooks handled above"),
            }
        }
    }
}

// GDLE MovementManager::HandleTurnToHeading stops at the requested heading.
// Use a fractional final physics step instead of crossing the heading and
// alternating full-speed turns forever. A manual override owns its own input.
pub(super) fn cast_turn_intent(rate: f32, delta: f32) -> Result<TurnIntent, CastRejection> {
    if !rate.is_finite() || rate <= 0. {
        return Err(CastRejection::MissingAssets);
    }
    TurnIntent::new((delta / (rate * bace_physics::STEP_SECONDS)).clamp(-1., 1.))
        .map_err(|_| CastRejection::InvalidState)
}
impl Attempt {
    fn clear_cast_turn(&mut self) {
        self.turn_heading = None;
        self.turn_control = None;
    }
    pub(super) fn advance_cast_turn(
        &mut self,
        world: &mut World,
        observation: &mut CastObservation,
    ) {
        let (Some(desired), Some(control)) = (self.turn_heading, self.turn_control) else {
            return;
        };
        let Ok(body) = world.body_mut(self.origin.actor()) else {
            return;
        };
        if body.server_turn() != Some(control) {
            self.clear_cast_turn();
            return;
        }
        // TurnToObject snapshots one bearing at the start of each command.
        // The driver separately rechecks the target's *current* bearing for
        // the 45-degree gate and requests a fresh turn when necessary.
        let state = body.accepted();
        let delta = heading_delta(state.heading_radians(), desired).expect("accepted cast heading");
        if delta.abs() <= 1e-5 {
            body.finish_server_turn(control);
            self.clear_cast_turn();
            observation.turning_to_target = false;
        } else {
            let intent =
                cast_turn_intent(body.maximum_turn_rate(), delta).expect("validated cast rate");
            body.continue_server_turn(state.epoch(), control, intent)
                .expect("owned cast turn");
            observation.turning_to_target = true;
        }
    }
}
