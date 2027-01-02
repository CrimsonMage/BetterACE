//! The mode owner must clear retained rest before the first combat heartbeat,
//! even on a profile without a separate style transition.
use super::*;
use bace_entity::{Actor, Combatant, CombatantProfile};
use bace_geometry::{Aabb, Vec3};
use bace_motion::{
    AnimatedLocomotion, Capabilities, LocomotionAxes, LocomotionProfile, MotionPhysics, RootCycle,
    RootSegment,
};
use bace_physics::{Body, SyntheticScene};
use bace_types::CellId;
use std::sync::Arc;

#[test]
fn combat_mode_wakes_the_actor_immediately_only_on_acceptance() {
    let cell = CellId(1);
    let id = EntityId(1);
    let scene = SyntheticScene::new(
        0.,
        Aabb::new(Vec3::new(-3., -3., -1.), Vec3::new(3., 3., 3.)).unwrap(),
        vec![],
    )
    .unwrap();
    let mut body = Body::spawn(
        &scene,
        Vec3::new(0., 0., 0.5),
        0.5,
        Capabilities {
            speed: 0.,
            jump_impulse: 0.,
        },
    )
    .unwrap();
    let cycle = RootCycle::prepare(vec![RootSegment {
        low: 0,
        high: 0,
        frame_count: 1,
        framerate: 30.,
        frames: vec![],
    }])
    .unwrap();
    let stationary = MotionPhysics {
        velocity: Vec3::ZERO,
        omega: Vec3::ZERO,
    };
    let sleep = 0x4100_0014;
    let profile = Arc::new(AnimatedLocomotion {
        sidestep: None,
        rest: BTreeMap::from([(sleep, cycle.clone())]),
        profile: LocomotionProfile {
            style: 0x8000_003d,
            ready: stationary,
            walk: stationary,
            run: stationary,
            sidestep: stationary,
            turn: stationary,
        },
        ready: cycle.clone(),
        walk: cycle.clone(),
        run: cycle,
    });
    body.submit_animated_axes(
        0,
        1,
        profile,
        LocomotionAxes {
            rest: Some(sleep),
            ..Default::default()
        },
        1.,
        None,
    )
    .unwrap();
    let mut world = World::default();
    world.register_scene(cell, scene).unwrap();
    world.insert(Actor { id, cell, body }).unwrap();
    world
        .register_combatant(
            id,
            Combatant::new(CombatantProfile {
                maximum_health: 100,
                melee_damage: 1,
                melee_range: 2.,
                attack_duration: 0.5,
                strike_offsets: vec![0.1],
                player: true,
            })
            .unwrap(),
        )
        .unwrap();
    let mut combat = Combat::new(16);
    assert_eq!(
        combat.apply(&mut world, id, CombatRequest::ChangeMode(7), 0.),
        Err(CombatRejection::UnsupportedMode)
    );
    assert!(world.body(id).unwrap().resting());
    let pose = physical::defense_pose(&world, id);
    assert_eq!(pose.forward_motion, sleep);
    assert!(!pose.airborne);
    assert!(!pose.moving);
    assert_eq!(
        combat.apply(&mut world, id, CombatRequest::ChangeMode(2), 0.),
        Ok(CombatChange::Mode(2))
    );
    let body = world.body(id).unwrap();
    assert!(!body.resting());
    assert_eq!(
        physical::defense_pose(&world, id).forward_motion,
        0x4100_0003
    );
    assert_eq!(
        body.locomotion_projection().unwrap().1.forward_motion,
        0x4100_0003
    );
}
