//! Read-only renderer evidence from the single accepted body and action owner.
use super::*;
use bace_gameplay_api::visibility::*;
use bace_motion::{MotionDomain, TurnControl};
impl World {
    pub fn bind_movement_goal(
        &mut self,
        actor: EntityId,
        control: TurnControl,
        goal: ServerMovementGoal,
    ) -> Result<(), WorldError> {
        let body = self.body(actor)?;
        if body.server_move() != Some(control) && body.server_turn() != Some(control) {
            return Err(WorldError::InvalidMotion);
        }
        let valid = match goal {
            ServerMovementGoal::MoveToObject {
                target,
                parameters,
                run_rate,
            } => {
                target != actor
                    && self.actors.contains_key(&target)
                    && valid_move(parameters, run_rate)
            }
            ServerMovementGoal::MoveToPosition {
                cell,
                position,
                parameters,
                run_rate,
            } => {
                cell != 0
                    && position.into_iter().all(f32::is_finite)
                    && valid_move(parameters, run_rate)
            }
            ServerMovementGoal::TurnToObject { target, parameters } => {
                target != actor && self.actors.contains_key(&target) && valid_turn(parameters)
            }
            ServerMovementGoal::TurnToHeading { parameters } => valid_turn(parameters),
        };
        if !valid || !self.movement_goals.contains_key(&actor) && self.movement_goals.len() >= 65536
        {
            return Err(WorldError::InvalidMotion);
        }
        self.movement_goals.insert(actor, (control, goal));
        Ok(())
    }
    pub fn clear_movement_goal(&mut self, actor: EntityId, control: TurnControl) {
        if self
            .movement_goals
            .get(&actor)
            .is_some_and(|(old, _)| *old == control)
        {
            self.movement_goals.remove(&actor);
        }
    }
    pub fn accepted_object_view(
        &self,
        entity: EntityId,
    ) -> Result<AcceptedObjectView, ObjectViewRejection> {
        if let Some(actor) = self.actors.get(&entity) {
            let state = actor.body.accepted();
            let p = state.position();
            let v = state.velocity();
            return Ok(AcceptedObjectView {
                entity,
                cell: actor.cell.0,
                position: [p.x, p.y, p.z],
                velocity: [v.x, v.y, v.z],
                heading_radians: state.heading_radians(),
                grounded: state.grounded(),
                epoch: state.epoch(),
                held: self.retirement_held(entity),
                motion: self.accepted_object_motion(entity),
            });
        }
        if let Some(projectile) = self.projectiles.get(&entity) {
            let p = projectile.body.position();
            let v = projectile.body.velocity();
            return Ok(AcceptedObjectView {
                entity,
                cell: projectile.cell.0,
                position: [p.x, p.y, p.z],
                velocity: [v.x, v.y, v.z],
                heading_radians: (-v.x).atan2(v.y),
                grounded: false,
                epoch: 0,
                held: projectile.body.finished(),
                motion: Ok(None),
            });
        }
        Err(ObjectViewRejection::MissingActor)
    }
    fn accepted_object_motion(
        &self,
        entity: EntityId,
    ) -> Result<Option<AcceptedObjectMotion>, ObjectViewRejection> {
        let body = &self
            .actors
            .get(&entity)
            .ok_or(ObjectViewRejection::MissingActor)?
            .body;
        if self.corpses.contains_key(&entity) {
            // ACE Corpse.SetEphemeralValues and GDLE Monster.CreateCorpse keep
            // both newly created and restored corpses in the server's Dead pose.
            return Ok(Some(AcceptedObjectMotion {
                autonomous: false,
                style: 0x8000_003d,
                forward_motion: 0x4000_0011,
                forward_rate: 1.0,
                sidestep_rate: 0.0,
                turn_rate: 0.0,
                actions: Vec::new(),
                cast_substate: None,
                goal: None,
            }));
        }
        let owned = self
            .motions
            .get(&entity)
            .filter(|m| m.epoch == body.accepted().epoch());
        // source_motion_state also synthesizes a substate from the manual
        // drive for animation transitions. Only a retained action owns the
        // authored substate and can suppress the player's movement modifiers.
        let source = owned
            .and_then(|m| m.playback.chain().source_transition())
            .map(|transition| transition.after);
        let drive = body.locomotion_projection();
        // GDLE ClientEvents.cpp:4012–4045 marks fresh manual input
        // autonomous. Preserve the gesture's pending action stamp while
        // projecting the slide and the matching key-up. A new gesture
        // clears autonomy when its server stop takes ownership.
        let gesture = self.slide_gesture(entity);
        let manual_drive = owned.is_none_or(super::motions::OwnedMotion::releases_locomotion)
            || drive.is_some()
                && gesture.is_some_and(|gesture| {
                    body.locomotion_autonomous() || gesture.playback.cursor().completed
                });
        if manual_drive
            && let (Some(s), Some((style, _))) = (source, drive)
            && s.style != style
        {
            return Err(ObjectViewRejection::MissingMotion);
        }
        let goal = if let Some((control, goal)) = self
            .movement_goals
            .get(&entity)
            .filter(|(c, _)| body.server_move() == Some(*c) || body.server_turn() == Some(*c))
        {
            let target_position = match goal {
                ServerMovementGoal::MoveToObject { target, .. } => {
                    let (cell, state) = self
                        .actor_state(*target)
                        .map_err(|_| ObjectViewRejection::MissingActor)?;
                    let p = state.position();
                    Some((cell.0, [p.x, p.y, p.z]))
                }
                _ => None,
            };
            Some(AcceptedMovementGoal {
                control_owner: control.owner,
                control_sequence: control.sequence,
                goal: *goal,
                target_position,
            })
        } else {
            None
        };
        if (body.server_move().is_some() || body.server_turn().is_some()) && goal.is_none() {
            return Err(ObjectViewRejection::MissingMotion);
        }
        let mut actions = Vec::new();
        if let Some(owned) = owned {
            for (token, motion, speed) in owned.playback.pending_actions() {
                if motion & 0x10000000 == 0 {
                    continue;
                }
                if actions.len() == 64 {
                    return Err(ObjectViewRejection::Capacity);
                }
                actions.push(AcceptedMotionAction {
                    domain: match token.domain {
                        MotionDomain::Casting => AcceptedMotionDomain::Casting,
                        MotionDomain::Physical => AcceptedMotionDomain::Physical,
                        MotionDomain::Interaction => AcceptedMotionDomain::Interaction,
                        MotionDomain::Inventory => AcceptedMotionDomain::Inventory,
                        MotionDomain::Crafting => AcceptedMotionDomain::Crafting,
                        MotionDomain::Recall => AcceptedMotionDomain::Recall,
                        MotionDomain::Death => AcceptedMotionDomain::Death,
                    },
                    owner: token.owner,
                    sequence: token.sequence,
                    motion,
                    speed,
                });
            }
        }
        let (style, forward_motion, forward_rate, sidestep_rate, turn_rate) =
            if let Some((style, drive)) = drive.filter(|_| source.is_none() || manual_drive) {
                (
                    style,
                    drive.forward_motion,
                    drive.forward_rate,
                    drive.side_rate,
                    drive.turn_rate,
                )
            } else if let Some(source) = source {
                (source.style, source.substate, source.speed, 0.0, 0.0)
            } else if let Some(style) = goal.and_then(|_| body.prepared_locomotion_style()) {
                // Server-owned MoveTo output encodes its own movement body. A
                // valid prepared style still has to be present even though
                // beginning that approach cleared the old manual drive.
                (style, 0x41000003, 1.0, 0.0, 0.0)
            } else {
                if body.has_locomotion_intent() || goal.is_some() {
                    return Err(ObjectViewRejection::MissingMotion);
                }
                return Ok(None);
            };
        let autonomous = goal.is_none() && manual_drive && body.locomotion_autonomous();
        // The first view may already contain a slide. A CM_Substate spell
        // has no action-list entry, so retain its original source command
        // and stamp separately until the server returns to Ready.
        let cast_substate = gesture.and_then(|gesture| {
            let playback = &gesture.playback;
            let state = source?;
            let motion = playback.requested_chain().motion;
            (motion & 0x5000_0000 == 0x4000_0000
                && state.substate == motion
                && (autonomous || forward_motion == motion))
                .then_some(AcceptedMotionAction {
                    domain: AcceptedMotionDomain::Casting,
                    owner: playback.token.owner,
                    sequence: playback.token.sequence,
                    motion,
                    speed: state.speed,
                })
        });
        Ok(Some(AcceptedObjectMotion {
            autonomous,
            cast_substate,
            style,
            forward_motion,
            forward_rate,
            sidestep_rate,
            turn_rate,
            actions,
            goal,
        }))
    }
}
fn valid_move(p: AcceptedMoveParameters, run: f32) -> bool {
    [
        p.distance_to_object,
        p.min_distance,
        p.fail_distance,
        p.speed,
        p.walk_run_threshold,
        p.desired_heading,
        run,
    ]
    .into_iter()
    .all(f32::is_finite)
        && p.distance_to_object >= 0.0
        && p.min_distance >= 0.0
        && p.fail_distance >= 0.0
        && p.speed > 0.0
        && p.speed <= 20.0
        && (0.0..=20.0).contains(&run)
}
fn valid_turn(p: AcceptedTurnParameters) -> bool {
    p.speed.is_finite() && p.speed > 0.0 && p.speed <= 20.0 && p.desired_heading.is_finite()
}
