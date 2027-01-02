//! Geometry-owner lifecycle regressions; synthetic authored assets, no client capture.
use bace_entity::{Actor, Combatant, CombatantProfile};
use bace_gameplay_api::visibility::{AcceptedMoveParameters, ServerMovementGoal};
use bace_geometry::Vec3;
use bace_motion::*;
use bace_physics::*;
use bace_types::{CellId, EntityId};
use bace_world::World;
use std::sync::Arc;
#[path = "locomotion/cast_slide.rs"]
mod cast_slide;
fn fixture(airborne: bool) -> (World, Arc<AnimatedLocomotion>) {
    let cell = CellId(0x100);
    let region = Arc::new(
        GeometryRegion::prepare(vec![GeometryCell {
            id: cell.0,
            restriction: None,
            terrain: false,
            solids: vec![],
            static_primitives: vec![],
            boundary: vec![
                CollisionPlane {
                    normal: Vec3::new(1., 0., 0.),
                    distance: 20.,
                },
                CollisionPlane {
                    normal: Vec3::new(-1., 0., 0.),
                    distance: 20.,
                },
                CollisionPlane {
                    normal: Vec3::new(0., 1., 0.),
                    distance: 20.,
                },
                CollisionPlane {
                    normal: Vec3::new(0., -1., 0.),
                    distance: 20.,
                },
            ],
            faces: vec![CollisionFace {
                polygon: GdlePolygon::prepare(vec![
                    Vec3::new(-100., -100., 0.),
                    Vec3::new(100., -100., 0.),
                    Vec3::new(100., 100., 0.),
                    Vec3::new(-100., 100., 0.),
                ])
                .unwrap(),
                two_sided: true,
                object: None,
            }],
            portals: vec![],
        }])
        .unwrap(),
    );
    let shape = Arc::new(
        CollisionShape::prepare(
            vec![CollisionSphere {
                center: Vec3::new(0., 0., 0.5),
                radius: 0.5,
            }],
            0.,
            0.2,
        )
        .unwrap(),
    );
    let zero = MotionPhysics {
        velocity: Vec3::ZERO,
        omega: Vec3::ZERO,
    };
    let cycle = || {
        RootCycle::prepare(vec![RootSegment {
            low: 0,
            high: 0,
            frame_count: 1,
            framerate: 30.,
            frames: vec![RootFrame::default()],
        }])
        .unwrap()
    };
    let style = Arc::new(AnimatedLocomotion {
        sidestep: None,
        rest: Default::default(),
        profile: LocomotionProfile {
            style: 0x80000049,
            ready: zero,
            walk: MotionPhysics {
                velocity: Vec3::new(0., 2., 0.),
                ..zero
            },
            run: MotionPhysics {
                velocity: Vec3::new(0., 4., 0.),
                ..zero
            },
            sidestep: zero,
            turn: zero,
        },
        ready: cycle(),
        walk: cycle(),
        run: cycle(),
    });
    let mut body = Body::spawn_geometry(
        &region,
        GeometrySpawn {
            cell: cell.0,
            position: Vec3::new(0., 0., if airborne { 4. } else { 0. }),
            shape,
            capabilities: Capabilities {
                speed: 5.,
                jump_impulse: 5.,
            },
            heading: 0.,
            maximum_turn_rate: 3.,
        },
    )
    .unwrap();
    body.submit_animated_locomotion(
        0,
        1,
        style.clone(),
        LocomotionControls {
            forward: 1.,
            run: true,
            ..Default::default()
        },
        1.5,
    )
    .unwrap();
    let mut world = World::default();
    world.install_geometry(region).unwrap();
    world
        .insert(Actor {
            id: EntityId(1),
            cell,
            body,
        })
        .unwrap();
    world
        .register_combatant(
            EntityId(1),
            Combatant::new(CombatantProfile {
                maximum_health: 100,
                melee_damage: 1,
                melee_range: 1.,
                attack_duration: 1.,
                strike_offsets: vec![0.5],
                player: true,
            })
            .unwrap(),
        )
        .unwrap();
    world
        .register_locomotion_styles(EntityId(1), vec![style.clone()])
        .unwrap();
    (world, style)
}

#[test]
fn sanctuary_collision_rules_survive_the_transition_to_portal_space() {
    let actor = EntityId(1);
    let occupant = EntityId(2);
    let destination = CellId(0x100);
    let position = Vec3::new(5., 5., 0.);
    let request = bace_world::WorldTeleport {
        actor,
        expected_epoch: 0,
        destination,
        position,
        heading: 0.,
    };
    for (status, occupant_is_player, shared) in
        [(2, true, true), (4, true, false), (2, false, false)]
    {
        let (mut world, _) = fixture(false);
        let body = Body::spawn_geometry(
            world.geometry().unwrap(),
            GeometrySpawn {
                cell: destination.0,
                position,
                shape: world
                    .body(actor)
                    .unwrap()
                    .collision_shape()
                    .unwrap()
                    .clone(),
                capabilities: Capabilities {
                    speed: 5.,
                    jump_impulse: 5.,
                },
                heading: 0.,
                maximum_turn_rate: 3.,
            },
        )
        .unwrap();
        world
            .insert(Actor {
                id: occupant,
                cell: destination,
                body,
            })
            .unwrap();
        world
            .register_combatant(
                occupant,
                Combatant::new(CombatantProfile {
                    maximum_health: 100,
                    melee_damage: 1,
                    melee_range: 1.,
                    attack_duration: 1.,
                    strike_offsets: vec![0.5],
                    player: occupant_is_player,
                })
                .unwrap(),
            )
            .unwrap();
        world
            .combatant_mut(actor)
            .unwrap()
            .set_death_pk_status(status);
        if occupant_is_player {
            world
                .combatant_mut(occupant)
                .unwrap()
                .set_death_pk_status(status);
        }
        // Player death validates the destination before beginning transit,
        // then commits the same teleport while the victim is hidden.
        assert_eq!(world.validate_teleport_batch(&[request]).is_ok(), shared);
        world.begin_portal_transit(&[(actor, 0)], 7).unwrap();
        let before = world.actor_state(actor).unwrap();
        for invalid in [
            bace_world::WorldTeleport {
                destination: CellId(0x101),
                ..request
            },
            bace_world::WorldTeleport {
                position: Vec3::new(50., 5., 0.),
                ..request
            },
        ] {
            assert!(world.teleport_batch(&[invalid]).is_err());
            assert_eq!(world.actor_state(actor).unwrap(), before);
        }
        assert_eq!(world.teleport_batch(&[request]).is_ok(), shared);
        if shared {
            let state = world.actor_state(actor).unwrap().1;
            assert_eq!(state.position(), position);
            assert_eq!(state.epoch(), 1);
        } else {
            assert_eq!(world.actor_state(actor).unwrap(), before);
        }
        assert!(world.is_in_portal_transit(actor));
        world.finish_portal_transit(actor, 7).unwrap();
    }
}

#[test]
fn same_tick_sweep_sees_the_accepted_position_of_the_actor_ahead() {
    let (mut world, style) = fixture(false);
    let leader = EntityId(1);
    let follower = EntityId(2);
    let cell = CellId(0x100);
    let start = Vec3::new(0., -1.04, 0.);
    let shape = world
        .body(leader)
        .unwrap()
        .collision_shape()
        .unwrap()
        .clone();
    let mut body = Body::spawn_geometry(
        world.geometry().unwrap(),
        GeometrySpawn {
            cell: cell.0,
            position: start,
            shape,
            capabilities: Capabilities {
                speed: 5.,
                jump_impulse: 5.,
            },
            heading: 0.,
            maximum_turn_rate: 3.,
        },
    )
    .unwrap();
    body.submit_animated_locomotion(
        0,
        1,
        style,
        LocomotionControls {
            forward: 1.,
            run: true,
            ..Default::default()
        },
        1.5,
    )
    .unwrap();
    world
        .insert(Actor {
            id: follower,
            cell,
            body,
        })
        .unwrap();
    world.tick().unwrap();
    assert!(world.actor_state(leader).unwrap().1.grounded());
    assert!(world.actor_state(follower).unwrap().1.grounded());
    world.tick().unwrap();
    let leader_y = world.actor_state(leader).unwrap().1.position().y;
    let follower_y = world.actor_state(follower).unwrap().1.position().y;
    assert!(follower_y - start.y > 0.10);
    assert!((leader_y - follower_y + start.y).abs() < 0.001);
}

#[test]
fn manual_run_keeps_turn_and_strafe_after_ready_releases_control() {
    let actor = EntityId(1);
    for retained_ready in [false, true] {
        let (mut world, style) = fixture(false);
        if retained_ready {
            world
                .body_mut(actor)
                .unwrap()
                .adopt_animated_style(style.clone(), true)
                .unwrap();
            let state = SourceMotionState {
                style: style.profile.style,
                substate: 0x41000003,
                speed: 1.,
            };
            let ready = PreparedMotionChain::prepare(
                vec![ExecutionClip {
                    animation: 1,
                    frame_count: 1,
                    low: 0,
                    high: 0,
                    framerate: 30.,
                    frames: vec![RootFrame::default()].into(),
                    hooks: vec![].into(),
                }],
                0,
                0,
                style.profile.ready,
                state.substate,
                1.,
            )
            .unwrap()
            .with_source_transition(SourceMotionTransition {
                before: state,
                after: state,
                continues_cycle: false,
            })
            .unwrap()
            .with_rate_model(MotionRateModel {
                clears_modifiers: false,
                clips: vec![MotionClipRate {
                    base: 30.,
                    role: MotionRate::Unit,
                }],
                cycle_rate: MotionRate::Unit,
                cycle_physics: style.profile.ready,
                modifiers: vec![],
                scale: 1.,
            })
            .unwrap();
            let token = MotionToken {
                domain: MotionDomain::Casting,
                owner: 7,
                sequence: 1,
            };
            world.begin_motion(actor, token, Arc::new(ready)).unwrap();
            world.tick().unwrap();
            assert_eq!(world.source_motion_token(actor), Some(token));
        }

        world
            .body_mut(actor)
            .unwrap()
            .submit_animated_axes(
                0,
                2,
                style,
                LocomotionAxes {
                    forward: 1.,
                    sidestep: 1.,
                    turn: -1.,
                    forward_run: true,
                    sidestep_run: true,
                    turn_run: true,
                    ..Default::default()
                },
                1.25,
                Some(0.),
            )
            .unwrap();
        let view = world.accepted_object_view(actor).unwrap();
        let motion = view.motion.unwrap().unwrap();
        // ACE MovementData(Creature, MoveToState) retains all three axes.
        assert!(motion.autonomous);
        assert_eq!(motion.forward_motion, 0x44000007);
        assert_eq!(motion.forward_rate, 1.25);
        assert_eq!(motion.sidestep_rate, 1.56);
        assert_eq!(motion.turn_rate, -1.5);
    }
}

#[test]
fn server_move_keeps_a_projectable_style_after_superseding_manual_locomotion() {
    let (mut world, _) = fixture(false);
    let actor = EntityId(1);
    let control = world.next_server_control(actor).unwrap();
    world
        .begin_server_move(
            actor,
            0,
            control,
            MotionIntent::new(Vec3::new(0., 1., 0.), false).unwrap(),
        )
        .unwrap();
    world
        .body_mut(actor)
        .unwrap()
        .begin_server_turn(0, control, TurnIntent::new(0.).unwrap())
        .unwrap();
    world
        .bind_movement_goal(
            actor,
            control,
            ServerMovementGoal::MoveToPosition {
                cell: 0x100,
                position: [0., 5., 0.],
                parameters: AcceptedMoveParameters {
                    flags: 0,
                    distance_to_object: 1.,
                    min_distance: 0.,
                    fail_distance: 15.,
                    speed: 1.,
                    walk_run_threshold: 15.,
                    desired_heading: 0.,
                },
                run_rate: 1.5,
            },
        )
        .unwrap();
    let view = world.accepted_object_view(actor).unwrap();
    let motion = view.motion.unwrap().unwrap();
    assert!(!motion.autonomous);
    assert_eq!(motion.style, 0x80000049);
    assert!(matches!(
        motion.goal.unwrap().goal,
        ServerMovementGoal::MoveToPosition { .. }
    ));
    world.clear_movement_goal(actor, control);
    world.finish_server_move(actor, control);
    world.body_mut(actor).unwrap().finish_server_turn(control);
    let idle = world.source_motion_state(actor).unwrap();
    assert_eq!(idle.style, 0x80000049);
    assert_eq!(idle.substate, 0x41000003);
    assert!(!world.body(actor).unwrap().has_locomotion_intent());
}
#[test]
fn unavailable_neighbor_stops_the_sweep_but_allows_retreat() {
    let (mut world, _) = fixture(false);
    let actor = EntityId(1);
    let control = world.next_server_control(actor).unwrap();
    world
        .begin_server_move(
            actor,
            0,
            control,
            MotionIntent::new(Vec3::new(0., 1., 0.), false).unwrap(),
        )
        .unwrap();
    for _ in 0..150 {
        world.tick().unwrap();
        if world.body(actor).unwrap().server_move().is_none() {
            break;
        }
    }
    let edge = world.body(actor).unwrap().accepted().position();
    assert!(edge.y > 19. && edge.y <= 20.);
    assert_eq!(world.actor_state(actor).unwrap().0, CellId(0x100));
    assert_eq!(
        world.source_motion_state(actor).unwrap().substate,
        0x41000003
    );
    world.tick().unwrap();
    let retreat = world.next_server_control(actor).unwrap();
    world
        .begin_server_move(
            actor,
            0,
            retreat,
            MotionIntent::new(Vec3::new(0., -1., 0.), false).unwrap(),
        )
        .unwrap();
    world.tick().unwrap();
    assert!(world.body(actor).unwrap().accepted().position().y < edge.y);
}

#[test]
fn death_stops_previous_run_while_authoritative_gravity_continues() {
    let (mut world, _) = fixture(true);
    world.tick().unwrap();
    let before = world.body(EntityId(1)).unwrap().accepted();
    assert!(world.body(EntityId(1)).unwrap().has_locomotion_intent());
    assert!(!before.grounded());
    world
        .combatant_mut(EntityId(1))
        .unwrap()
        .damage(100)
        .unwrap();
    world.tick().unwrap();
    let after = world.body(EntityId(1)).unwrap().accepted();
    assert_eq!(after.position().y, before.position().y);
    assert!(after.position().z < before.position().z);
    assert!(!world.body(EntityId(1)).unwrap().has_locomotion_intent());
    for _ in 0..90 {
        world.tick().unwrap();
    }
    assert_eq!(
        world.body(EntityId(1)).unwrap().accepted().position().y,
        before.position().y
    );
}
#[test]
fn portal_stop_and_explicit_teleport_restore_actual_style_ready_without_old_controls() {
    let (mut world, style) = fixture(false);
    world.tick().unwrap();
    world.begin_portal_transit(&[(EntityId(1), 0)], 9).unwrap();
    assert!(
        world
            .body(EntityId(1))
            .unwrap()
            .animated_locomotion()
            .is_none()
    );
    world
        .teleport(EntityId(1), CellId(0x100), Vec3::new(5., 5., 0.))
        .unwrap();
    world.finish_portal_transit(EntityId(1), 9).unwrap();
    let body = world.body(EntityId(1)).unwrap();
    assert!(Arc::ptr_eq(body.animated_locomotion().unwrap(), &style));
    assert_eq!(body.locomotion_run_rate(), Some(1.5));
    let (style_id, drive) = body.locomotion_projection().unwrap();
    assert_eq!(style_id, 0x80000049);
    assert_eq!(drive.forward_motion, 0x41000003);
    assert!(!body.has_locomotion_intent());
    assert_eq!(body.accepted().epoch(), 1);
    assert!(
        world
            .reset_locomotion_style(EntityId(1), 0, style_id, 1.)
            .is_err()
    );
    world
        .reset_locomotion_style(EntityId(1), 1, style_id, 2.)
        .unwrap();
    for _ in 0..3 {
        world.tick().unwrap();
    }
    let view = world.accepted_object_view(EntityId(1)).unwrap();
    assert_eq!(view.position[0], 5.);
    assert_eq!(view.position[1], 5.);
    assert_eq!(view.motion.unwrap().unwrap().style, style_id);
}
fn death_after_positive_action(
    domain: MotionDomain,
) -> (World, EntityId, MotionToken, MotionToken) {
    let (mut world, style) = fixture(false);
    let actor = EntityId(1);
    world
        .body_mut(actor)
        .unwrap()
        .submit_animated_locomotion(0, 2, style, LocomotionControls::default(), 1.)
        .unwrap();
    let before = SourceMotionState {
        style: 0x80000049,
        substate: 0x41000003,
        speed: 1.,
    };
    let after = SourceMotionState {
        substate: 0x40000011,
        ..before
    };
    let physics = MotionPhysics {
        velocity: Vec3::ZERO,
        omega: Vec3::ZERO,
    };
    let clip = |id, n| ExecutionClip {
        animation: id,
        frame_count: n,
        low: 0,
        high: -1,
        framerate: 30.,
        frames: vec![RootFrame::default(); n as usize].into(),
        hooks: vec![].into(),
    };
    let stop = Arc::new(
        PreparedMotionChain::prepare(vec![clip(1, 1)], 0, 0, physics, 0x41000003, 1.)
            .unwrap()
            .with_source_transition(SourceMotionTransition {
                before,
                after: before,
                continues_cycle: false,
            })
            .unwrap(),
    );
    let dead = Arc::new(
        PreparedMotionChain::prepare(vec![clip(2, 6), clip(3, 1)], 1, 1, physics, 0x40000011, 1.)
            .unwrap()
            .with_source_transition(SourceMotionTransition {
                before,
                after,
                continues_cycle: false,
            })
            .unwrap(),
    );
    world
        .register_death_motions(
            actor,
            vec![PreparedDeathMotion {
                stop: stop.clone(),
                dead,
            }],
        )
        .unwrap();
    let action = Arc::new(
        PreparedMotionChain::prepare(vec![clip(4, 6), clip(1, 1)], 1, 1, physics, 0x10000063, 1.)
            .unwrap()
            .with_source_transition(SourceMotionTransition {
                before,
                after: before,
                continues_cycle: false,
            })
            .unwrap()
            .with_stop_chain(stop)
            .unwrap(),
    );
    let old = MotionToken {
        domain,
        owner: 7,
        sequence: 1,
    };
    world.begin_motion(actor, old, action).unwrap();
    world.tick().unwrap();
    world.combatant_mut(actor).unwrap().damage(100).unwrap();
    world.tick().unwrap();
    let token = world.begin_death_motion(actor).unwrap();
    assert_eq!(token.domain, MotionDomain::Death);
    assert!(!world.death_motion_complete(actor, token, 0));
    (world, actor, old, token)
}
#[test]
fn death_queues_after_positive_action_preserves_callback_and_finishes_on_trusted_cursor() {
    let (mut world, actor, old, token) = death_after_positive_action(MotionDomain::Physical);
    let mut old_done = 0;
    for _ in 0..30 {
        world.tick().unwrap();
        while let Some(event) = world.take_motion_event() {
            assert_ne!(event.token.domain, MotionDomain::Death);
            if event.token == old && matches!(event.event, MotionExecutionEvent::Completed) {
                old_done += 1;
            }
        }
    }
    assert_eq!(old_done, 1);
    assert!(world.death_motion_complete(actor, token, 0));
    assert!(!world.death_motion_complete(actor, token, 1));
    let motion = world
        .accepted_object_view(actor)
        .unwrap()
        .motion
        .unwrap()
        .unwrap();
    assert_eq!(motion.forward_motion, 0x40000011);
    assert!(motion.actions.is_empty());
    assert!(!world.body(actor).unwrap().has_locomotion_intent());
}
#[test]
fn late_npc_completion_preserves_the_death_chain_and_rejects_stale_owners() {
    let (mut world, actor, action, death) = death_after_positive_action(MotionDomain::Interaction);
    let mut completions = 0;
    for _ in 0..30 {
        world.tick().unwrap();
        while let Some(event) = world.take_motion_event() {
            if event.token != action || event.event != MotionExecutionEvent::Completed {
                continue;
            }
            completions += 1;
            assert!(world.interaction_superseded_by_death(event));
            let mut stale = event;
            stale.epoch += 1;
            assert!(!world.interaction_superseded_by_death(stale));
            let mut other = event;
            other.token.owner += 1;
            assert!(!world.interaction_superseded_by_death(other));
            assert!(world.end_interaction_motion(actor, action.owner).is_err());
            assert_eq!(world.source_motion_token(actor), Some(death));
        }
    }
    assert_eq!(completions, 1);
    assert!(world.death_motion_complete(actor, death, 0));
}

#[test]
fn respawn_epoch_retires_completed_death_without_orphaning_a_logout_callback() {
    let (mut world, actor, old, token) = death_after_positive_action(MotionDomain::Physical);
    for _ in 0..30 {
        world.tick().unwrap();
    }
    assert!(world.death_motion_complete(actor, token, 0));
    while let Some(event) = world.take_motion_event() {
        assert_eq!(event.token, old);
    }
    world
        .teleport(actor, CellId(0x100), Vec3::new(5., 5., 0.))
        .unwrap();
    world
        .combatant_mut(actor)
        .unwrap()
        .apply_vital(bace_entity::EntityVital::Health, 0, 100, None)
        .unwrap();
    world.tick().unwrap();
    assert!(world.pending_actor_motion_event(actor).is_none());
    world.retire_actor_motion(actor).unwrap();
}
#[test]
fn cancelling_death_still_fences_retirement_on_the_pending_physical_action() {
    let (mut world, actor, old, token) = death_after_positive_action(MotionDomain::Physical);
    world.cancel_motion(actor, token).unwrap();
    assert!(!world.can_retire_actor_motion(actor));
    let event = world.take_motion_event().unwrap();
    assert_eq!(event.token, old);
    assert_eq!(event.event, MotionExecutionEvent::Cancelled);
    assert!(world.can_retire_actor_motion(actor));
}
#[test]
fn equipment_death_cache_keeps_current_old_style_until_the_authored_transition() {
    let (mut world, style) = fixture(false);
    let actor = EntityId(1);
    world
        .body_mut(actor)
        .unwrap()
        .adopt_animated_style(style, true)
        .unwrap();
    let row = |style| {
        let before = SourceMotionState {
            style,
            substate: 0x41000003,
            speed: 1.,
        };
        let physics = MotionPhysics {
            velocity: Vec3::ZERO,
            omega: Vec3::ZERO,
        };
        let clip = |n| ExecutionClip {
            animation: 1,
            frame_count: n,
            low: 0,
            high: -1,
            framerate: 30.,
            frames: vec![RootFrame::default(); n as usize].into(),
            hooks: vec![].into(),
        };
        let stop = PreparedMotionChain::prepare(vec![clip(1)], 0, 0, physics, 0x41000003, 1.)
            .unwrap()
            .with_source_transition(SourceMotionTransition {
                before,
                after: before,
                continues_cycle: false,
            })
            .unwrap();
        let dead =
            PreparedMotionChain::prepare(vec![clip(4), clip(1)], 1, 1, physics, 0x40000011, 1.)
                .unwrap()
                .with_source_transition(SourceMotionTransition {
                    before,
                    after: SourceMotionState {
                        substate: 0x40000011,
                        ..before
                    },
                    continues_cycle: false,
                })
                .unwrap();
        PreparedDeathMotion {
            stop: Arc::new(stop),
            dead: Arc::new(dead),
        }
    };
    world
        .register_death_motions(actor, vec![row(0x80000049)])
        .unwrap();
    world
        .validate_death_motions(actor, &[row(0x8000003d)])
        .unwrap();
    world
        .register_death_motions(actor, vec![row(0x8000003d)])
        .unwrap();
    world.combatant_mut(actor).unwrap().damage(100).unwrap();
    world.tick().unwrap();
    let token = world.begin_death_motion(actor).unwrap();
    for _ in 0..30 {
        world.tick().unwrap();
    }
    assert!(
        world.death_motion_complete(actor, token, 0),
        "token={token:?} current={:?} state={:?}",
        world.source_motion_token(actor),
        world.source_motion_state(actor)
    );
    assert_eq!(world.source_motion_state(actor).unwrap().style, 0x80000049);
}

#[test]
fn only_a_committed_equipment_swap_discards_the_magic_landing() {
    let id = EntityId(1);
    for after_contact in [false, true] {
        for committed in [false, true] {
            let (mut world, mut style) = fixture(false);
            let link = RootCycle::prepare(vec![RootSegment {
                low: 0,
                high: 1,
                frame_count: 2,
                framerate: 30.,
                frames: vec![
                    RootFrame {
                        translation: Vec3::new(0., 0.1, 0.),
                        heading: 0.,
                    };
                    2
                ],
            }])
            .unwrap();
            let ready = style.ready.clone().with_landing_entry(link).unwrap();
            Arc::make_mut(&mut style).ready = ready;
            world
                .body_mut(id)
                .unwrap()
                .adopt_animated_style(style.clone(), true)
                .unwrap();
            world.tick().unwrap();
            world
                .body_mut(id)
                .unwrap()
                .authorize_jump_command(0, 2, 1.)
                .unwrap();
            world.tick().unwrap();
            assert!(!world.body(id).unwrap().accepted().grounded());
            if after_contact {
                for _ in 0..45 {
                    world.tick().unwrap();
                    if world.body(id).unwrap().accepted().grounded() {
                        break;
                    }
                }
                assert!(world.body(id).unwrap().has_manual_translation());
            }
            let replacement = if committed { vec![style] } else { vec![] };
            assert_eq!(
                world.replace_locomotion_styles(id, replacement).is_ok(),
                committed
            );
            for _ in 0..45 {
                world.tick().unwrap();
            }
            let y = world.body(id).unwrap().accepted().position().y;
            let expected = if committed { 0. } else { 0.1 };
            assert!((y - expected).abs() < 0.0001);
        }
    }
}
