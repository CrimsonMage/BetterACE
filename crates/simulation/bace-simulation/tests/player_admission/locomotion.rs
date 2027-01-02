use super::*;
use bace_gameplay_api::locomotion::*;
fn admitted() -> (Kernel, CharacterBinding) {
    admitted_scaled(1.0)
}
fn admitted_scaled(scale: f64) -> (Kernel, CharacterBinding) {
    let (kernel, input) = fixture();
    admit_locomotion(kernel, input, scale)
}

pub(super) fn admit_locomotion(
    mut kernel: Kernel,
    mut input: PreparedPlayerAdmission,
    scale: f64,
) -> (Kernel, CharacterBinding) {
    let mut source = (*input.physical_source).clone();
    let mut raw = (*source.weenie).clone();
    raw.properties.floats.push(bace_content::Property {
        id: 39,
        value: scale,
    });
    source.weenie = Arc::new(raw);
    input.physical_source = Arc::new(source);
    let mut traits: Vec<_> = input
        .state
        .character
        .progression
        .trait_states()
        .map(|(progress, details)| TraitState {
            progress,
            details: details.unwrap(),
        })
        .collect();
    for id in [22, 24] {
        traits.push(TraitState {
            progress: TraitProgress {
                target: ProgressionTarget::Skill(id),
                experience_spent: 0,
                advancement: SkillAdvancement::Trained,
            },
            details: TraitDetails::Skill {
                initial_level: 0,
                resistance_at_last_check: 0,
                last_used_time: 0.,
            },
        });
        input.skills.inputs.push((id, input.skills.inputs[0].1));
    }
    let rank = RankTable::new(&[0, 10, 100]).unwrap();
    input.state.character.progression = CharacterProgression::with_state(
        &traits,
        Arc::new(ProgressionTables {
            attributes: rank.clone(),
            vitals: rank.clone(),
            trained_skills: rank.clone(),
            specialized_skills: rank,
        }),
        0,
        4,
    )
    .unwrap();
    let mut profile = (*input.locomotion).clone();
    profile.profile.walk.velocity = Vec3::new(0., 2., 0.);
    profile.profile.run.velocity = Vec3::new(0., 4., 0.);
    profile.profile.sidestep.velocity = Vec3::new(1., 0., 0.);
    profile.profile.turn.omega = Vec3::new(0., 0., 1.);
    let profile = Arc::new(profile);
    input.locomotion = profile.clone();
    input.locomotion_styles = vec![profile.clone()];
    input
        .actor
        .body
        .submit_animated_locomotion(
            0,
            0,
            profile,
            bace_motion::LocomotionControls::default(),
            1.,
        )
        .unwrap();
    let binding = input.binding;
    kernel
        .admit_player(input)
        .unwrap_or_else(|(error, _)| panic!("{error:?}"));
    kernel.character_entered(binding).unwrap();
    (kernel, binding)
}
pub(super) fn command(
    binding: CharacterBinding,
    sequence: u32,
    request: LocomotionRequest,
) -> LocomotionCommand {
    LocomotionCommand {
        correlation: u64::from(sequence),
        context: ActionContext {
            session: binding.session,
            account: binding.account,
            actor: binding.actor,
            sequence,
        },
        teleport: 0,
        request,
        reported_stop: None,
        manual_heading: None,
    }
}
pub(super) fn state() -> RawLocomotionState {
    RawLocomotionState {
        standing_long_jump: false,
        style: 0x8000003d,
        current_hold: 2,
        forward: (0x45000005, 0, 1.),
        sidestep: (0, 0, 1.),
        turn: (0, 0, 1.),
    }
}

fn drop_to_floor(kernel: &mut Kernel, actor: EntityId, height: f32) {
    let before = kernel.world().combatant(actor).unwrap().health();
    kernel
        .enqueue(Command::ServerTeleport {
            actor,
            cell: CellId(0x100),
            position: Vec3::new(0., 0., height),
        })
        .unwrap();
    kernel.step().unwrap();
    assert_eq!(kernel.world().combatant(actor).unwrap().health(), before);
    assert!(!kernel.world().body(actor).unwrap().accepted().grounded());
    for _ in 0..120 {
        kernel.step().unwrap();
        if kernel.world().body(actor).unwrap().accepted().grounded() {
            return;
        }
    }
    panic!("actor did not land on the authored floor");
}

#[test]
fn safe_landings_preserve_health_and_a_hard_landing_damages_once() {
    let (mut kernel, binding) = admitted();
    let actor = binding.actor;
    kernel.step().unwrap();
    let before = kernel.world().combatant(actor).unwrap().health();
    assert!(
        kernel
            .apply_locomotion(command(binding, 1, LocomotionRequest::Jump { extent: 1.0 }))
            .result
            .is_ok()
    );
    kernel.step().unwrap();
    assert!(!kernel.world().body(actor).unwrap().accepted().grounded());
    for _ in 0..60 {
        kernel.step().unwrap();
    }
    assert!(kernel.world().body(actor).unwrap().accepted().grounded());
    drop_to_floor(&mut kernel, actor, 4.0);
    assert_eq!(kernel.world().combatant(actor).unwrap().health(), before);
    assert!(kernel.take_combat_event().is_none());

    drop_to_floor(&mut kernel, actor, 12.0);
    let after = kernel.world().combatant(actor).unwrap().health();
    assert!((13..=15).contains(&(before - after)));
    assert!(matches!(
        kernel.take_combat_event(),
        Some(CombatEvent::Damage { target, attacker: None, amount, current, killed: false, .. })
            if target == actor && amount == before - after && current == after
    ));
    for _ in 0..30 {
        kernel.step().unwrap();
    }
    assert_eq!(kernel.world().combatant(actor).unwrap().health(), after);
    assert!(kernel.take_combat_event().is_none());
}

#[test]
fn lethal_landing_stages_one_normal_player_death_without_an_attacker() {
    let (mut kernel, binding) = admitted();
    let actor = binding.actor;
    kernel
        .configure_player_death_random(
            Arc::new(bace_random::RandomRoot::new([9; 32], 1).unwrap()),
            11,
        )
        .unwrap();
    drop_to_floor(&mut kernel, actor, 40.0);
    assert_eq!(kernel.world().combatant(actor).unwrap().health(), 0);
    assert!(matches!(
        kernel.take_combat_event(),
        Some(CombatEvent::Damage { target, attacker: None, killed: true, .. }) if target == actor
    ));
    assert!(matches!(
        kernel.take_player_death_event(),
        Some(PlayerDeathEvent::Prepare { actor: victim, killer: None, corpse_killer: None, .. })
            if victim == actor
    ));
    assert!(kernel.player_death_pending(actor));
    kernel.step().unwrap();
    assert!(kernel.take_player_death_event().is_none());
}

fn admitted_with_door_approach(position: Vec3) -> (Kernel, CharacterBinding, EntityId) {
    use bace_gameplay_api::UseDoor;
    use bace_geometry::Aabb;
    use bace_world::DoorCollider;

    let door = EntityId(10);
    let cell = CellId(0x100);
    let (kernel, input) = fixture_with_world(|world, geometry| {
        let shape = CollisionShape::prepare(
            vec![CollisionSphere {
                center: Vec3::new(0., 0., 0.5),
                radius: 0.5,
            }],
            0.,
            0.,
        )
        .unwrap();
        let body = Body::spawn_authored_stationary_geometry(
            geometry,
            GeometrySpawn {
                cell: cell.0,
                position,
                shape: Arc::new(shape),
                capabilities: bace_motion::Capabilities {
                    speed: 0.,
                    jump_impulse: 0.,
                },
                heading: 0.,
                maximum_turn_rate: 0.,
            },
        )
        .unwrap();
        world
            .insert(Actor {
                id: door,
                cell,
                body,
            })
            .unwrap();
    });
    let (mut kernel, binding) = admit_locomotion(kernel, input, 1.);
    let animation = |ethereal| PreparedDoorAnimation {
        duration_ticks: 2,
        hooks: vec![PreparedDoorHook {
            offset_ticks: 1,
            ethereal,
        }],
    };
    kernel
        .register_door(
            door,
            PreparedDoor {
                collider: DoorCollider {
                    cell,
                    position,
                    bounds: Aabb::new(
                        position - Vec3::new(0.5, 0.5, 0.),
                        position + Vec3::new(0.5, 0.5, 1.),
                    )
                    .unwrap(),
                    solid: true,
                },
                style: 0x003d,
                initially_open: false,
                initially_locked: false,
                lock_code: None,
                reset_interval_ticks: None,
                use_radius: 1.,
                open: animation(true),
                close: animation(false),
            },
        )
        .unwrap();
    kernel
        .enqueue(Command::UseDoor {
            context: ActionContext {
                actor: binding.actor,
                account: binding.account,
                session: binding.session,
                sequence: 1,
            },
            request: UseDoor { door },
        })
        .unwrap();
    kernel.step().unwrap();
    (kernel, binding, door)
}

#[test]
fn manual_movement_reclaims_the_admitted_style_during_a_door_approach() {
    use bace_gameplay_api::DoorChange;
    use bace_gameplay_api::visibility::{AcceptedMoveParameters, ServerMovementGoal};

    let (mut kernel, binding, door) = admitted_with_door_approach(Vec3::new(0., 8., 0.));
    assert!(
        kernel
            .world()
            .body(binding.actor)
            .unwrap()
            .server_move()
            .is_some()
    );
    let view = kernel.world().accepted_object_view(binding.actor).unwrap();
    let goal = view.motion.unwrap().unwrap().goal.unwrap();
    // ACE 47edade3 Creature.MoveToObject sets the authored radius on the
    // forward distance and CanCharge for this eight metre approach.
    let ServerMovementGoal::MoveToObject {
        target, parameters, ..
    } = goal.goal
    else {
        panic!("door approach did not publish MoveToObject");
    };
    assert_eq!(target, door);
    assert_eq!(
        parameters,
        AcceptedMoveParameters {
            flags: 0x0001_ee1f,
            distance_to_object: 1.0,
            min_distance: 0.0,
            fail_distance: f32::MAX,
            speed: 1.0,
            walk_run_threshold: 15.0,
            desired_heading: 0.0,
        }
    );
    assert!(
        kernel
            .apply_locomotion(command(binding, 2, LocomotionRequest::State(state())))
            .result
            .is_ok()
    );
    kernel.step().unwrap();
    assert_eq!(
        kernel.take_door_outcome().unwrap().result,
        Ok(DoorChange::Unchanged)
    );
}

#[test]
fn short_door_approach_finishes_turn_before_walking_to_use_range() {
    use bace_gameplay_api::DoorChange;
    use bace_gameplay_api::visibility::ServerMovementGoal;

    // Indexed retail da50a013 MoveToManager.cpp:1093–1137 enqueues a turn
    // before forward movement. The initial angle is just over 0.5 radians.
    // Starting translation inside that cone could finish a short approach
    // while the client was still turning.
    let target = Vec3::new(1.8, 3.2, 0.);
    let heading = (-target.x).atan2(target.y);
    let (mut kernel, binding, door) = admitted_with_door_approach(target);
    let actor = binding.actor;
    let view = kernel.world().accepted_object_view(actor).unwrap();
    let goal = view.motion.unwrap().unwrap().goal.unwrap();
    let ServerMovementGoal::MoveToObject {
        parameters,
        run_rate,
        ..
    } = goal.goal
    else {
        panic!("expected MoveToObject during the turn");
    };
    assert_eq!(parameters.flags, 0x0001_ee0f);
    assert_eq!(parameters.distance_to_object, 1.);
    assert_eq!(parameters.min_distance, 0.);
    assert_eq!(run_rate, 0.);

    let mut turns = 0;
    let mut walked = false;
    for _ in 0..60 {
        let body = kernel.world().body(actor).unwrap();
        let state = body.accepted();
        let remaining = bace_motion::heading_delta(state.heading_radians(), heading)
            .unwrap()
            .abs();
        if remaining > 0.00001 {
            assert_eq!(state.position(), Vec3::ZERO);
            turns += 1;
        } else if state.position() != Vec3::ZERO && body.server_move().is_some() {
            // This fixture's prepared walk is 2 m/s, below the 5 m/s cap.
            assert!((state.velocity().x.hypot(state.velocity().y) - 2.).abs() < 0.0001);
            walked = true;
        }
        if let Some(outcome) = kernel.take_door_outcome() {
            assert!(matches!(
                outcome.result,
                Ok(DoorChange::Motion { open: true, .. })
            ));
            assert!(turns >= 4 && walked);
            assert!(kernel.world().door_use_geometry(actor, door, 1.).unwrap().0);
            assert!(kernel.world().body(actor).unwrap().server_move().is_none());
            return;
        }
        kernel.step().unwrap();
    }
    panic!("door use did not complete");
}

#[test]
fn door_charge_uses_initial_ace_threshold_even_after_crossing_it() {
    use bace_gameplay_api::visibility::ServerMovementGoal;

    // ACE Creature.SetWalkRunThreshold compares origin distance to half
    // the default threshold. Entering walking range must not reset the goal.
    for (distance, expected_flags) in [(7.499, 0x0001_ee0f), (7.5, 0x0001_ee1f)] {
        let (mut kernel, binding, _) = admitted_with_door_approach(Vec3::new(0., distance, 0.));
        for _ in 0..3 {
            let view = kernel.world().accepted_object_view(binding.actor).unwrap();
            let goal = view.motion.unwrap().unwrap().goal.unwrap();
            let ServerMovementGoal::MoveToObject { parameters, .. } = goal.goal else {
                panic!("expected MoveToObject while approaching");
            };
            assert_eq!(parameters.flags, expected_flags);
            kernel.step().unwrap();
        }
        assert!(
            kernel
                .world()
                .body(binding.actor)
                .unwrap()
                .accepted()
                .position()
                .y
                > 0.
        );
    }
}

#[test]
fn authorized_jump_cancels_door_approach_and_its_turn_once() {
    use bace_gameplay_api::DoorChange;

    let (mut kernel, binding, _) = admitted_with_door_approach(Vec3::new(8., 0., 0.));
    let actor = binding.actor;
    let body = kernel.world().body(actor).unwrap();
    let heading = body.accepted().heading_radians();
    assert!(body.server_move().is_some());
    assert!(body.server_turn().is_some());
    assert_ne!(heading, 0.0, "door approach must turn before the jump");

    let mut jump = command(binding, 2, LocomotionRequest::Jump { extent: 1.0 });
    jump.teleport = 1;
    assert_eq!(
        kernel.apply_locomotion(jump).result,
        Err(LocomotionRejection::Stale)
    );
    assert!(kernel.world().body(actor).unwrap().server_move().is_some());
    assert!(kernel.take_door_outcome().is_none());

    jump.teleport = 0;
    let accepted = kernel.apply_locomotion(jump).result.unwrap();
    let motion = accepted.view.motion.unwrap().unwrap();
    assert!(motion.goal.is_none());
    assert_eq!(motion.forward_motion, 0x41000003);
    assert_eq!(
        kernel.apply_locomotion(jump).result,
        Err(LocomotionRejection::Stale)
    );
    kernel.step().unwrap();
    let body = kernel.world().body(actor).unwrap();
    assert_eq!(body.accepted().heading_radians(), heading);
    assert!(!body.accepted().grounded());
    assert_eq!(
        kernel.take_door_outcome().unwrap().result,
        Ok(DoorChange::Unchanged)
    );
    assert!(kernel.take_door_outcome().is_none());
}

#[test]
fn independent_body_cursor_rejects_replayed_state_and_jump() {
    let (mut kernel, binding) = admitted();
    assert!(
        kernel
            .apply_locomotion(command(binding, 1, LocomotionRequest::State(state())))
            .result
            .is_ok()
    );
    assert_eq!(
        kernel
            .apply_locomotion(command(binding, 1, LocomotionRequest::State(state())))
            .result,
        Err(LocomotionRejection::Stale)
    );
    kernel.step().unwrap();
    assert!(
        kernel
            .apply_locomotion(command(binding, 2, LocomotionRequest::Jump { extent: 1.0 }))
            .result
            .is_ok()
    );
    assert_eq!(
        kernel
            .apply_locomotion(command(binding, 2, LocomotionRequest::Jump { extent: 1.0 }))
            .result,
        Err(LocomotionRejection::Stale)
    );
}
#[test]
fn released_forward_key_stops_authoritative_motion() {
    let (mut kernel, binding) = admitted();
    assert!(
        kernel
            .apply_locomotion(command(binding, 1, LocomotionRequest::State(state())))
            .result
            .is_ok()
    );
    for _ in 0..10 {
        kernel.step().unwrap();
    }
    let moving = kernel
        .world()
        .body(binding.actor)
        .unwrap()
        .accepted()
        .position();

    // ACE Player_Tick.OnMoveToState_ClientMethod releases the previous motion
    // when ForwardCommand becomes Invalid; raw-state handling selects Ready.
    let mut released = state();
    released.forward = (0x41000003, 0, 1.0);
    assert!(
        kernel
            .apply_locomotion(command(binding, 2, LocomotionRequest::State(released)))
            .result
            .is_ok()
    );
    for _ in 0..10 {
        kernel.step().unwrap();
    }
    let stopped = kernel
        .world()
        .body(binding.actor)
        .unwrap()
        .accepted()
        .position();
    assert!(moving.y > 0.0);
    assert!(
        (stopped.y - moving.y).abs() < 0.001,
        "{moving:?} -> {stopped:?}"
    );
}
#[test]
fn accepted_raw_controls_move_through_collision_and_observations_never_teleport() {
    let (mut kernel, binding) = admitted();
    let result = kernel.apply_locomotion(command(binding, 1, LocomotionRequest::State(state())));
    assert!(result.result.is_ok(), "{result:?}");
    let initial = kernel
        .world()
        .body(binding.actor)
        .unwrap()
        .accepted()
        .position();
    for _ in 0..30 {
        kernel.step().unwrap();
    }
    let accepted = kernel
        .world()
        .body(binding.actor)
        .unwrap()
        .accepted()
        .position();
    assert!(accepted.y > initial.y + 5.);
    assert_eq!(accepted.x, initial.x);
    let output = kernel
        .apply_locomotion(command(binding, 2, LocomotionRequest::ObservePosition))
        .result
        .unwrap();
    assert_eq!(output.view.position, [accepted.x, accepted.y, accepted.z]);
    let mut invalid = state();
    invalid.forward.2 = f32::INFINITY;
    assert!(
        kernel
            .apply_locomotion(command(binding, 3, LocomotionRequest::State(invalid)))
            .result
            .is_err()
    );
    assert_eq!(
        kernel
            .world()
            .body(binding.actor)
            .unwrap()
            .accepted()
            .position(),
        accepted
    );
    for _ in 0..180 {
        kernel.step().unwrap();
    }
    assert!(
        kernel
            .world()
            .body(binding.actor)
            .unwrap()
            .accepted()
            .position()
            .y
            < 20.0
    );
}

#[test]
fn client_yaw_anchors_a_continuous_run_and_turn() {
    use std::f32::consts::{FRAC_PI_2, PI};
    let (mut kernel, binding) = admitted();
    kernel.step().unwrap();
    let before = kernel.world().body(binding.actor).unwrap().accepted();
    assert!(before.grounded());
    let mut raw = state();
    raw.turn.0 = 0x6500_000d;
    let mut movement = command(binding, 1, LocomotionRequest::State(raw));
    movement.manual_heading = Some(-FRAC_PI_2);
    let reply = kernel.apply_locomotion(movement).result.unwrap();
    let origin = before.position();
    assert_eq!(reply.view.position, [origin.x, origin.y, origin.z]);
    let mut previous = origin;
    for tick in 0..8 {
        kernel.step().unwrap();
        let pos = kernel
            .world()
            .body(binding.actor)
            .unwrap()
            .accepted()
            .position();
        assert!(
            pos.x > previous.x,
            "holding turn interrupted forward motion at tick {tick}: {previous:?} to {pos:?}"
        );
        previous = pos;
    }
    let moved = kernel.world().body(binding.actor).unwrap().accepted();
    // GDLE applies forward and turn together. With the fixture's 1 rad/s
    // turn modifier and the run hold (1.5x), eight 30 Hz ticks turn 0.4 rad.
    assert!((moved.heading_radians() - (3.0 * FRAC_PI_2 + 0.4)).abs() < 1e-5);
    assert!(moved.position().x > origin.x + 0.5);
    assert!(moved.position().y > origin.y);

    let mut observation = command(binding, 2, LocomotionRequest::ObservePosition);
    observation.manual_heading = Some(PI);
    let reply = kernel.apply_locomotion(observation).result.unwrap();
    assert_eq!(reply.view.heading_radians, PI);
    assert_ne!(reply.view.position, [origin.x, origin.y, origin.z]);
    assert_eq!(
        kernel.apply_locomotion(movement).result,
        Err(LocomotionRejection::Stale)
    );
    observation.context.sequence += 1;
    observation.teleport = 1;
    assert_eq!(
        kernel.apply_locomotion(observation).result,
        Err(LocomotionRejection::Stale)
    );
    observation.teleport = 0;
    observation.manual_heading = Some(f32::NAN);
    assert_eq!(
        kernel.apply_locomotion(observation).result,
        Err(LocomotionRejection::Invalid)
    );
    let after = kernel.world().body(binding.actor).unwrap().accepted();
    assert_eq!(after.heading_radians(), PI);
    assert_eq!(after.position(), moved.position());

    let mut released = command(binding, 4, LocomotionRequest::State(state()));
    released.manual_heading = Some(PI);
    kernel.apply_locomotion(released).result.unwrap();
    for _ in 0..8 {
        kernel.step().unwrap();
    }
    let after_release = kernel.world().body(binding.actor).unwrap().accepted();
    assert_eq!(after_release.heading_radians(), PI);
    assert!(after_release.position().y < moved.position().y);
}
#[test]
fn jump_debits_live_stamina_once_and_rejects_airborne_replays_and_epoch_mismatch() {
    let (mut kernel, binding) = admitted();
    kernel.step().unwrap();
    assert!(
        kernel
            .world()
            .body(binding.actor)
            .unwrap()
            .accepted()
            .grounded()
    );
    let before = kernel
        .world()
        .vital(binding.actor, EntityVital::Stamina)
        .unwrap()
        .current;
    let jump_command = command(binding, 1, LocomotionRequest::Jump { extent: 1. });
    let jump = kernel.apply_locomotion(jump_command);
    assert_eq!(jump.result.unwrap().stamina, Some((before, before - 6)));
    assert!(kernel.apply_locomotion(jump_command).result.is_err());
    assert_eq!(
        kernel
            .world()
            .vital(binding.actor, EntityVital::Stamina)
            .unwrap()
            .current,
        before - 6
    );
    kernel.step().unwrap();
    let position = kernel
        .world()
        .body(binding.actor)
        .unwrap()
        .accepted()
        .position();
    assert!(position.z > 0.);
    assert!(
        kernel
            .apply_locomotion(command(binding, 2, LocomotionRequest::Jump { extent: 1. }))
            .result
            .is_err()
    );
    assert_eq!(
        kernel
            .world()
            .vital(binding.actor, EntityVital::Stamina)
            .unwrap()
            .current,
        before - 6
    );
    let mut stale = command(binding, 3, LocomotionRequest::State(state()));
    stale.teleport = 1;
    assert_eq!(
        kernel.apply_locomotion(stale).result,
        Err(LocomotionRejection::Stale)
    );
}

#[test]
fn carried_burden_at_the_cutoff_blocks_jump_without_spending_stamina() {
    use bace_inventory::{InventoryItem, ItemPlace};
    for (weight, expected) in [
        (29_999, None),
        (30_000, Some(LocomotionRejection::TooEncumbered)),
    ] {
        let (kernel, mut input) = fixture();
        let actor = input.binding.actor;
        input.containers[0].burden_limit = 45_000;
        let (mut kernel, binding) = admit_locomotion(kernel, input, 1.0);
        kernel
            .register_inventory_item(InventoryItem {
                id: EntityId(0x8000_1234),
                revision: 1,
                template: 100,
                stack_key: 100,
                place: ItemPlace::Contained {
                    container: actor,
                    slot: 0,
                    equipped: 0,
                },
                structure: None,
                stack: 1,
                maximum_stack: 1,
                unit_burden: weight,
                unit_value: 1,
                pack_slot: false,
                is_container: false,
                attuned: false,
                trade_reserved: false,
                active_pet: false,
                unique: false,
                quest_allowed: true,
                valid_wield: 0,
                incompatible_wield: 0,
                wield_requirements_met: true,
            })
            .unwrap();
        kernel.step().unwrap();
        let result = kernel
            .apply_locomotion(command(binding, 1, LocomotionRequest::Jump { extent: 1.0 }))
            .result;
        assert_eq!(result.err(), expected);
        kernel.step().unwrap();
        let grounded = kernel.world().body(actor).unwrap().accepted().grounded();
        let stamina = kernel
            .world()
            .vital(actor, EntityVital::Stamina)
            .unwrap()
            .current;
        assert_eq!(
            (grounded, stamina),
            if expected.is_some() {
                (true, 50)
            } else {
                (false, 28)
            }
        );
    }
}

#[test]
fn player_jump_uses_pinned_unit_scale_while_run_uses_visual_scale() {
    let mut vertical = Vec::new();
    let mut rates = Vec::new();
    for scale in [1.0, 2.0] {
        let (mut kernel, binding) = admitted_scaled(scale);
        kernel.step().unwrap();
        kernel
            .apply_locomotion(command(binding, 1, LocomotionRequest::State(state())))
            .result
            .unwrap();
        rates.push(
            kernel
                .world()
                .body(binding.actor)
                .unwrap()
                .locomotion_run_rate()
                .unwrap(),
        );
        let result = kernel
            .apply_locomotion(command(binding, 2, LocomotionRequest::Jump { extent: 1. }))
            .result
            .unwrap();
        assert_eq!(result.stamina, Some((50, 44)));
        kernel.step().unwrap();
        vertical.push(
            kernel
                .world()
                .body(binding.actor)
                .unwrap()
                .accepted()
                .velocity()
                .z,
        );
    }
    assert_eq!(vertical[0], vertical[1]);
    assert_eq!(rates[0], rates[1] * 2.0);
}
