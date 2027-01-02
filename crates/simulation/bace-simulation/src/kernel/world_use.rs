//! Authoritative MoveToObject control for an accepted world-object Use chain.
use bace_gameplay_api::visibility::{AcceptedMoveParameters, ServerMovementGoal};
use bace_geometry::Vec3;
use bace_motion::{MotionIntent, TurnControl, TurnIntent, heading_delta};
use bace_types::EntityId;
use bace_world::World;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WorldUseError {
    InvalidRadius,
    MissingActor,
    MissingContent,
}

/// ACE Landblock.WithinUseRadius / WorldObject.IsWithinUseRadiusOf use
/// adjacent-cell cylinder distance, with no combat line-of-sight gate.
pub(crate) fn within_use_radius(
    world: &World,
    actor: EntityId,
    target: EntityId,
    radius: f32,
) -> Result<bool, WorldUseError> {
    if !radius.is_finite() {
        return Err(WorldUseError::InvalidRadius);
    }
    let (actor_cell, _) = world
        .actor_state(actor)
        .map_err(|_| WorldUseError::MissingActor)?;
    let (target_cell, _) = world
        .actor_state(target)
        .map_err(|_| WorldUseError::MissingActor)?;
    let cylinder = |id| -> Result<bace_emotes::SignalCylinder, WorldUseError> {
        let body = world.body(id).map_err(|_| WorldUseError::MissingActor)?;
        let (radius, height) = if let Some(shape) = body.collision_shape() {
            (
                shape
                    .nominal_radius()
                    .ok_or(WorldUseError::MissingContent)?,
                shape
                    .nominal_height()
                    .ok_or(WorldUseError::MissingContent)?,
            )
        } else {
            (body.collision_radius(), body.collision_radius() * 2.0)
        };
        Ok(bace_emotes::SignalCylinder {
            position: body.accepted().position(),
            radius,
            height,
        })
    };
    let from = cylinder(actor)?;
    let mut to = cylinder(target)?;
    if actor_cell != target_cell {
        to.position = to.position
            + world
                .geometry()
                .ok_or(WorldUseError::MissingContent)?
                .frame_offset(actor_cell.0, target_cell.0)
                .map_err(|_| WorldUseError::MissingContent)?;
    }
    let distance =
        bace_emotes::cylinder_distance(from, to).map_err(|_| WorldUseError::MissingContent)? as f32;
    Ok(distance <= radius)
}

const WALK_RUN_THRESHOLD: f32 = 15.0;

#[derive(Clone, Copy, Debug)]
struct DoorApproach {
    charge: bool,
    forward: f32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct WorldApproach {
    door: Option<DoorApproach>,
    pub(crate) control: Option<TurnControl>,
    pub(crate) started_tick: u64,
}

impl WorldApproach {
    pub(crate) fn new(tick: u64) -> Self {
        Self {
            control: None,
            started_tick: tick,
            door: None,
        }
    }

    /// ACE 47edade3 Creature.cs:276–323 and Position.cs:468–492. Select
    /// CanCharge once, from the initial 3D distance between the two origins.
    pub(crate) fn for_door(
        tick: u64,
        world: &World,
        actor: EntityId,
        target: EntityId,
    ) -> Result<Self, ()> {
        let (cell, state) = world.actor_state(actor).map_err(|_| ())?;
        let (position, _) = world.actor_in_frame(target, cell).map_err(|_| ())?;
        let distance = (position - state.position()).length_squared().sqrt();
        let charge = distance >= WALK_RUN_THRESHOLD * 0.5;
        let forward = if charge {
            1.0
        } else {
            world.body(actor).map_err(|_| ())?.server_walk_fraction()
        };
        Ok(Self {
            door: Some(DoorApproach { charge, forward }),
            ..Self::new(tick)
        })
    }

    pub(crate) fn stop(self, world: &mut World, actor: EntityId) {
        if let Some(control) = self.control {
            world.finish_server_move(actor, control);
            if let Ok(body) = world.body_mut(actor) {
                body.finish_server_turn(control);
            }
            world.clear_movement_goal(actor, control);
        }
    }

    pub(crate) fn advance(
        &mut self,
        world: &mut World,
        actor: EntityId,
        target: EntityId,
        use_radius: f32,
    ) -> Result<(), ()> {
        if !use_radius.is_finite() || use_radius < 0.0 {
            return Err(());
        }
        let (cell, accepted) = world.actor_state(actor).map_err(|_| ())?;
        let (target_cell, target_pose) = world.actor_state(target).map_err(|_| ())?;
        let mut target_position = target_pose.position();
        if cell != target_cell {
            target_position = target_position
                + world
                    .geometry()
                    .ok_or(())?
                    .frame_offset(cell.0, target_cell.0)
                    .map_err(|_| ())?;
        }
        let offset = target_position - accepted.position();
        let heading = (-offset.x).atan2(offset.y);
        let delta = heading_delta(accepted.heading_radians(), heading).map_err(|_| ())?;
        let (axis, direction) = if let Some(door) = self.door {
            // Indexed retail da50a013 MoveToManager.cpp:693–754,946–996,
            // 1093–1137 queues a turn before the move. The last turn quantum
            // stops on the heading. Only accepted facing can unlock the walk.
            if delta.abs() > 0.0002_f32.to_radians() {
                let step = world.body(actor).map_err(|_| ())?.maximum_turn_rate()
                    * bace_physics::STEP_SECONDS;
                if step <= 0.0 {
                    return Err(());
                }
                ((delta / step).clamp(-1.0, 1.0), Vec3::ZERO)
            } else {
                let horizontal = offset.x.hypot(offset.y);
                let direction = if horizontal > 0.0 {
                    Vec3::new(offset.x / horizontal, offset.y / horizontal, 0.0) * door.forward
                } else {
                    Vec3::ZERO
                };
                (0.0, direction)
            }
        } else {
            let direction = if delta.abs() < 0.5 {
                offset * (1.0 / offset.length_squared().sqrt().max(0.001))
            } else {
                Vec3::ZERO
            };
            ((delta / 0.25).clamp(-1.0, 1.0), direction)
        };
        let turn = TurnIntent::new(axis).map_err(|_| ())?;
        let intent = MotionIntent::new(direction, false).map_err(|_| ())?;
        let control = match self.control {
            Some(control) => control,
            None => world.next_server_control(actor).map_err(|_| ())?,
        };
        if self.control.is_some() {
            world
                .continue_server_move(actor, accepted.epoch(), control, intent)
                .map_err(|_| ())?;
            world
                .body_mut(actor)
                .map_err(|_| ())?
                .continue_server_turn(accepted.epoch(), control, turn)
                .map_err(|_| ())?;
        } else {
            world
                .begin_server_move(actor, accepted.epoch(), control, intent)
                .map_err(|_| ())?;
            if world
                .body_mut(actor)
                .map_err(|_| ())?
                .begin_server_turn(accepted.epoch(), control, turn)
                .is_err()
            {
                world.finish_server_move(actor, control);
                return Err(());
            }
            self.control = Some(control);
        }
        let run_rate = world
            .body(actor)
            .ok()
            .and_then(|body| body.locomotion_run_rate())
            .filter(|rate| (0.0..=20.0).contains(rate))
            .unwrap_or(1.0);
        // ACE Network/Motion/MoveToParameters.cs and MoveToObject.cs.
        // Retail MovementParameters.cpp:80–126 checks distance_to_object for
        // MoveTowards. min_distance only participates in moving away.
        let (flags, distance_to_object, min_distance, run_rate) = match self.door {
            Some(door) if door.charge => (0x0001_ee1f, use_radius, 0.0, run_rate),
            Some(_) => (0x0001_ee0f, use_radius, 0.0, 0.0),
            // Other Use chains keep GDLE CUseEventData::MoveToUse defaults.
            None => (0x1f09_ee0f, 0.6, use_radius, run_rate),
        };
        world
            .bind_movement_goal(
                actor,
                control,
                ServerMovementGoal::MoveToObject {
                    target,
                    parameters: AcceptedMoveParameters {
                        flags,
                        distance_to_object,
                        min_distance,
                        fail_distance: f32::MAX,
                        speed: 1.0,
                        walk_run_threshold: WALK_RUN_THRESHOLD,
                        desired_heading: 0.0,
                    },
                    run_rate,
                },
            )
            .map_err(|_| ())
    }
}
