//! Apply accepted interpreter, turn, and casting signals on the simulation owner.
use super::*;
impl Magic {
    pub(super) fn signal(
        &mut self,
        attempt: &mut Attempt,
        signal: CastSignal,
        world: &mut World,
        now: f64,
    ) -> Result<(), CastRejection> {
        match signal {
            CastSignal::Gesture {
                motion,
                index,
                sequence,
                speed,
                stop_movement,
                ..
            } => {
                let sequence = sequence
                    .checked_add(attempt.motion_sequence_offset)
                    .ok_or(CastRejection::InvalidState)?;
                let prepared = attempt
                    .prepared
                    .gestures
                    .get(index)
                    .filter(|g| g.gesture.motion == motion)
                    .ok_or(CastRejection::MissingAssets)?;
                let actor = attempt.origin.actor();
                let epoch = world
                    .body(actor)
                    .map_err(|_| CastRejection::MissingActor)?
                    .accepted()
                    .epoch();
                // A fresh drive during the turn or previous gesture can
                // leave the body in Walk/Run. GDLE stops before issuing
                // each gesture. Start the new action from its Ready state.
                if stop_movement && matches!(attempt.origin, CastOrigin::Player(_)) {
                    let body = world
                        .body_mut(actor)
                        .map_err(|_| CastRejection::MissingActor)?;
                    if body.has_manual_translation() {
                        body.stop_motion_to_ready();
                    }
                }
                let due = if let Some(chain) = &prepared.motion_chain {
                    let token = bace_motion::MotionToken {
                        domain: bace_motion::MotionDomain::Casting,
                        owner: attempt.cast,
                        sequence,
                    };
                    world
                        .begin_motion(actor, token, chain.clone())
                        .map_err(|_| CastRejection::MissingAssets)?;
                    None
                } else {
                    if !self.synthetic_cast_timing
                        || world
                            .body(actor)
                            .is_ok_and(|body| body.collision_shape().is_some())
                    {
                        return Err(CastRejection::MissingAssets);
                    }
                    Some(now + prepared.duration_seconds)
                };
                if stop_movement {
                    world
                        .body_mut(actor)
                        .map_err(|_| CastRejection::MissingActor)?
                        .stop_motion();
                }
                attempt.turn_heading = None;
                attempt.timing.gesture = Some((
                    now,
                    prepared
                        .motion_chain
                        .as_ref()
                        .map_or(prepared.duration_seconds, |chain| {
                            chain.nominal_duration_seconds()
                        }),
                ));
                attempt.motion = Some(Motion {
                    sequence,
                    motion,
                    due,
                    epoch,
                    completion: None,
                });
                self.events.push_back(MagicEvent::Motion {
                    actor: attempt.origin.actor(),
                    cast: attempt.cast,
                    sequence,
                    motion,
                    speed,
                });
            }
            CastSignal::Turn { target, .. } => {
                if !world
                    .body(attempt.origin.actor())
                    .is_ok_and(|body| body.maximum_turn_rate() > 0.0)
                {
                    return Err(CastRejection::MissingAssets);
                }
                let (cell, accepted) = world
                    .actor_state(attempt.origin.actor())
                    .map_err(|_| CastRejection::MissingActor)?;
                let (target_position, _) = world
                    .actor_in_frame(EntityId(target), cell)
                    .map_err(|_| CastRejection::InvalidTarget)?;
                let offset = target_position - accepted.position();
                let desired = (-offset.x).atan2(offset.y);
                let delta = heading_delta(accepted.heading_radians(), desired)
                    .map_err(|_| CastRejection::InvalidState)?;
                let control = world
                    .next_server_control(attempt.origin.actor())
                    .map_err(|_| CastRejection::InvalidState)?;
                let body = world
                    .body_mut(attempt.origin.actor())
                    .map_err(|_| CastRejection::MissingActor)?;
                let intent = motion::cast_turn_intent(body.maximum_turn_rate(), delta)?;
                // GDLE MovementParameters defaults stop_completely to true.
                // TurnToObject supersedes the old input, never a future press.
                body.stop_motion_to_ready();
                body.begin_server_turn(accepted.epoch(), control, intent)
                    .map_err(|_| CastRejection::InvalidState)?;
                attempt.turn_heading = Some(desired);
                // GDLE BeginNextMotion: default MovementParameters with
                // modify_interpreted_state cleared; the accepted control owner
                // supplies renderer evidence for the same physical turn.
                world
                    .bind_movement_goal(
                        attempt.origin.actor(),
                        control,
                        bace_gameplay_api::visibility::ServerMovementGoal::TurnToObject {
                            target: EntityId(target),
                            parameters: bace_gameplay_api::visibility::AcceptedTurnParameters {
                                flags: 0x1F09AE0F,
                                speed: 1.0,
                                desired_heading: 0.0,
                            },
                        },
                    )
                    .map_err(|_| CastRejection::InvalidState)?;
                attempt.turn_control = Some(control);
                self.events.push_back(MagicEvent::Turning {
                    actor: attempt.origin.actor(),
                    cast: attempt.cast,
                    target: EntityId(target),
                });
            }
            CastSignal::PeaceFizzle {
                mana_cost,
                intensity,
                ..
            } => {
                attempt.peace_fizzle = Some((
                    if attempt.item_cast.is_some() {
                        0
                    } else {
                        mana_cost
                    },
                    intensity,
                    false,
                ));
                self.flush_peace_fizzle(attempt, world, now)?;
            }
            CastSignal::MovementFizzle {
                mana_cost,
                intensity,
                ..
            } => {
                attempt.peace_fizzle = Some((
                    if attempt.item_cast.is_some() {
                        0
                    } else {
                        mana_cost
                    },
                    intensity,
                    true,
                ));
                self.flush_peace_fizzle(attempt, world, now)?;
            }
            CastSignal::Finished { error, .. } => {
                let result = error.map_or(Ok(CastChange::Completed { cast: attempt.cast }), |e| {
                    Err(rejection(e))
                });
                self.finish_attempt(attempt, result, world, now)?;
            }
            CastSignal::Release { .. } | CastSignal::Waiting => {}
        }
        Ok(())
    }
}
