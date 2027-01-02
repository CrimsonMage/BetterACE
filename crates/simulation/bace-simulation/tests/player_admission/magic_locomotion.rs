//! Authored geometry/animation tests for the authenticated locomotion lane during
//! casting. Client stop reports remain observations during these tests.
use super::*;
use bace_gameplay_api::locomotion::*;
fn casting_kernel() -> (Kernel, CharacterBinding) {
    casting_kernel_in(fixture())
}
fn casting_kernel_in(
    (kernel, input): (Kernel, PreparedPlayerAdmission),
) -> (Kernel, CharacterBinding) {
    casting_gestures((kernel, input), 1)
}

fn casting_gestures(
    (mut kernel, mut input): (Kernel, PreparedPlayerAdmission),
    gestures: usize,
) -> (Kernel, CharacterBinding) {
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
    for state in &mut traits {
        if state.progress.target == ProgressionTarget::Skill(33) {
            state.details = TraitDetails::Skill {
                initial_level: 900,
                resistance_at_last_check: 0,
                last_used_time: 0.,
            };
        }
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
    input.state.character.ui.as_mut().unwrap().known_spells = vec![100];
    input.caster.known_spells.insert(100);
    input.caster.components_required = false;
    let mut locomotion = (*fixture_locomotion()).clone();
    locomotion.profile.style = 0x80000049;
    locomotion.profile.sidestep.velocity = Vec3::new(1., 0., 0.);
    locomotion.profile.walk.velocity = Vec3::new(0., 3., 0.);
    locomotion.profile.run.velocity = Vec3::new(0., 6., 0.);
    let locomotion = Arc::new(locomotion);
    input.locomotion = locomotion.clone();
    input.locomotion_styles = vec![locomotion.clone()];
    input
        .actor
        .body
        .submit_animated_locomotion(0, 0, locomotion, Default::default(), 1.)
        .unwrap();
    let binding = input.binding;
    kernel
        .admit_player(input)
        .unwrap_or_else(|(e, _)| panic!("{e:?}"));
    kernel.character_entered(binding).unwrap();
    kernel
        .configure_magic_random(bace_random::RandomRoot::new([7; 32], 1).unwrap())
        .unwrap();
    kernel
        .register_magic_spell(bace_simulation::PreparedMagicSpell {
            spell: bace_magic::PreparedSpell {
                id: 100,
                school: bace_magic::MagicSchool::Life,
                power: 1,
                base_mana: 10,
                range_constant: 30.,
                range_per_skill: 0.,
                harmful: false,
                resistable: false,
                effect: bace_magic::SpellEffect::Boost {
                    vital: bace_magic::Vital::Health,
                    minimum: 10,
                    maximum: 10,
                },
            },
            gestures: vec![
                bace_simulation::PreparedCastGesture {
                    gesture: bace_magic::CastGesture {
                        motion: 0x4000002b,
                        minimum_seconds: 0.1,
                    },
                    duration_seconds: 0.,
                    motion_chain: Some(cast_chain()),
                };
                gestures
            ],
            components: vec![],
            component_modifiers: vec![],
            component_loss: 0.,
            fast_resistable_pk_spell: false,
        })
        .unwrap();
    (kernel, binding)
}
fn cast_chain() -> Arc<bace_motion::PreparedMotionChain> {
    use bace_motion::*;
    let ready = SourceMotionState {
        style: 0x80000049,
        substate: 0x41000003,
        speed: 1.,
    };
    let clip = |frames| ExecutionClip {
        animation: 0x03000001,
        frame_count: frames,
        low: 0,
        high: frames as i32 - 1,
        framerate: 30.,
        frames: vec![RootFrame::default(); frames as usize].into(),
        hooks: vec![].into(),
    };
    let physics = MotionPhysics {
        velocity: Vec3::ZERO,
        omega: Vec3::ZERO,
    };
    let stop = Arc::new(
        PreparedMotionChain::prepare(vec![clip(2)], 0, 0, physics, ready.substate, 1.)
            .unwrap()
            .with_source_transition(SourceMotionTransition {
                before: ready,
                after: ready,
                continues_cycle: true,
            })
            .unwrap(),
    );
    Arc::new(
        PreparedMotionChain::prepare(vec![clip(90), clip(2)], 1, 1, physics, 0x4000002b, 2.)
            .unwrap()
            .with_source_transition(SourceMotionTransition {
                before: ready,
                after: ready,
                continues_cycle: false,
            })
            .unwrap()
            .with_stop_chain(stop)
            .unwrap(),
    )
}
fn context(binding: CharacterBinding, sequence: u32) -> ActionContext {
    ActionContext {
        actor: binding.actor,
        account: binding.account,
        session: binding.session,
        sequence,
    }
}
fn begin(kernel: &mut Kernel, binding: CharacterBinding) {
    kernel
        .enqueue(Command::Cast {
            context: context(binding, 1),
            request: CastRequest::Targeted {
                target: binding.actor,
                spell: 100,
            },
        })
        .unwrap();
    kernel.step().unwrap();
    let result = kernel.take_cast_outcome().unwrap().result;
    assert!(
        matches!(result, Ok(CastChange::Started { .. })),
        "{result:?}"
    );
    while kernel.take_magic_event().is_some() {}
}
fn run() -> RawLocomotionState {
    RawLocomotionState {
        standing_long_jump: false,
        style: 0x80000049,
        current_hold: 2,
        forward: (0x45000005, 0, 1.),
        sidestep: (0, 0, 1.),
        turn: (0, 0, 1.),
    }
}

#[test]
fn running_into_cast_stops_the_existing_drive_and_does_not_resume_it() {
    let (mut kernel, binding) = casting_kernel();
    let actor = binding.actor;
    kernel.step().unwrap();
    let input = locomotion::command(binding, 1, LocomotionRequest::State(run()));
    assert!(kernel.apply_locomotion(input).result.is_ok());
    kernel.step().unwrap();
    let body = kernel.world().body(actor).unwrap();
    assert!(body.has_manual_translation());
    let before = body.accepted().position();
    assert!(before.y > 0.);
    begin(&mut kernel, binding);
    for _ in 0..120 {
        let body = kernel.world().body(actor).unwrap();
        assert!(!body.has_manual_translation());
        assert_eq!(body.accepted().position(), before);
        kernel.step().unwrap();
        while kernel.take_magic_event().is_some() {}
    }
    assert!(matches!(
        kernel.take_cast_outcome().unwrap().result,
        Ok(CastChange::Completed { .. })
    ));
    assert_eq!(
        kernel
            .world()
            .vital(actor, EntityVital::Mana)
            .unwrap()
            .current,
        49 // The trained conversion fixture spends one mana.
    );
}

#[test]
fn fresh_movement_can_break_the_pose_without_finishing_the_cast_or_authorizing_jump() {
    // GDLE 353cbab5 SpellcastingManager.cpp:335–360 stops at the gesture,
    // ClientEvents.cpp:3905–4045 applies subsequent MoveToState controls.
    let mut strafe = run();
    strafe.forward = (0x41000003, 0, 1.);
    strafe.sidestep = (0x6500000f, 0, 1.);
    let mut back = run();
    back.forward.0 = 0x45000006;
    for drive in [strafe, back, run()] {
        let (mut kernel, binding) = casting_kernel();
        let actor = binding.actor;
        begin(&mut kernel, binding);
        let token = kernel.world().active_slide_gesture(actor).unwrap();
        let before = kernel.world().body(actor).unwrap().accepted().position();
        let movement = locomotion::command(binding, 2, LocomotionRequest::State(drive));
        kernel.enqueue(Command::Locomotion(movement)).unwrap();
        for _ in 0..5 {
            kernel.step().unwrap();
        }
        assert!(kernel.take_locomotion_outcome().unwrap().result.is_ok());
        assert!(kernel.take_cast_outcome().is_none());
        assert_eq!(kernel.world().active_slide_gesture(actor), Some(token));
        let position = kernel.world().body(actor).unwrap().accepted().position();
        if drive.sidestep.0 != 0 {
            assert!(position.x > before.x);
        } else if drive.forward.0 == 0x45000006 {
            assert!(position.y < before.y);
        } else {
            assert!(position.y > before.y);
        }
        assert_eq!(
            kernel
                .world()
                .vital(actor, EntityVital::Mana)
                .unwrap()
                .current,
            50
        );
        let jump = locomotion::command(binding, 3, LocomotionRequest::Jump { extent: 1. });
        assert_eq!(
            kernel.apply_locomotion(jump).result,
            Err(LocomotionRejection::Busy)
        );
        assert!(!kernel.world().body(actor).unwrap().jump_pending());
        assert_eq!(
            kernel
                .world()
                .vital(actor, EntityVital::Stamina)
                .unwrap()
                .current,
            50
        );
        let ready = RawLocomotionState {
            forward: (0x41000003, 0, 1.),
            ..run()
        };
        let release = locomotion::command(binding, 4, LocomotionRequest::State(ready));
        assert!(kernel.apply_locomotion(release).result.is_ok());
        for _ in 0..120 {
            kernel.step().unwrap();
            while kernel.take_magic_event().is_some() {}
        }
        assert!(matches!(
            kernel.take_cast_outcome().unwrap().result,
            Ok(CastChange::Completed { .. })
        ));
        assert!(kernel.take_cast_outcome().is_none());
        assert_eq!(
            kernel
                .world()
                .vital(actor, EntityVital::Mana)
                .unwrap()
                .current,
            49
        );
        assert_eq!(
            kernel.world().body(actor).unwrap().accepted().position(),
            position
        );
        assert!(kernel.world().active_slide_gesture(actor).is_none());
    }
}

#[test]
fn each_new_gesture_stops_the_previous_drive_and_accepts_a_fresh_press() {
    let (mut kernel, binding) = casting_gestures(fixture(), 2);
    let actor = binding.actor;
    begin(&mut kernel, binding);
    let first = kernel.world().active_slide_gesture(actor).unwrap();
    let strafe = RawLocomotionState {
        forward: (0x41000003, 0, 1.),
        sidestep: (0x6500000f, 0, 1.),
        ..run()
    };
    let press = |sequence| locomotion::command(binding, sequence, LocomotionRequest::State(strafe));
    assert!(kernel.apply_locomotion(press(2)).result.is_ok());
    for _ in 0..90 {
        kernel.step().unwrap();
        while kernel.take_magic_event().is_some() {}
        if kernel
            .world()
            .active_slide_gesture(actor)
            .is_some_and(|token| token != first)
        {
            break;
        }
    }
    let second = kernel.world().active_slide_gesture(actor).unwrap();
    assert_eq!(first.owner, second.owner);
    assert!(second.sequence > first.sequence);
    let body = kernel.world().body(actor).unwrap();
    let stopped = body.accepted().position();
    assert!(stopped.x > 0.);
    assert!(!body.has_manual_translation());
    kernel.step().unwrap();
    assert_eq!(
        kernel.world().body(actor).unwrap().accepted().position(),
        stopped
    );
    assert_eq!(
        kernel.apply_locomotion(press(2)).result,
        Err(LocomotionRejection::Stale)
    );
    assert!(kernel.apply_locomotion(press(3)).result.is_ok());
    kernel.step().unwrap();
    assert!(kernel.world().body(actor).unwrap().accepted().position().x > stopped.x);
    assert!(kernel.take_cast_outcome().is_none());
}

#[test]
fn running_past_the_gdle_cast_radius_fizzles_once() {
    // GDLE SpellcastingManager.cpp:869,3532. A new drive can move the
    // caster, but crossing six metres costs five mana and loses the spell.
    let (mut kernel, binding) = casting_kernel();
    let actor = binding.actor;
    begin(&mut kernel, binding);
    let input = locomotion::command(binding, 2, LocomotionRequest::State(run()));
    assert!(kernel.apply_locomotion(input).result.is_ok());
    let initial_health = kernel
        .world()
        .vital(actor, EntityVital::Health)
        .unwrap()
        .current;
    for _ in 0..120 {
        kernel.step().unwrap();
        while kernel.take_magic_event().is_some() {}
    }
    assert!(kernel.world().body(actor).unwrap().accepted().position().y >= 6.);
    assert_eq!(
        kernel
            .world()
            .vital(actor, EntityVital::Health)
            .unwrap()
            .current,
        initial_health
    );
    assert_eq!(
        kernel
            .world()
            .vital(actor, EntityVital::Mana)
            .unwrap()
            .current,
        45
    );
    assert!(kernel.take_cast_outcome().is_some());
    assert!(kernel.take_cast_outcome().is_none());
}

#[test]
fn authenticated_jump_blocks_cast_in_same_command_batch_and_while_airborne() {
    for airborne in [false, true] {
        let (mut kernel, binding) = casting_kernel();
        let actor = binding.actor;
        kernel.step().unwrap();
        let jump = locomotion::command(binding, 1, LocomotionRequest::Jump { extent: 1. });
        let stamina = kernel
            .apply_locomotion(jump)
            .result
            .unwrap()
            .stamina
            .unwrap()
            .1;
        assert!(kernel.world().body(actor).unwrap().jump_pending());
        if airborne {
            kernel.step().unwrap();
            assert!(!kernel.world().body(actor).unwrap().accepted().grounded());
        }
        kernel
            .enqueue(Command::Cast {
                context: context(binding, 2),
                request: CastRequest::Targeted {
                    target: actor,
                    spell: 100,
                },
            })
            .unwrap();
        kernel.step().unwrap();
        assert_eq!(
            kernel.take_cast_outcome().unwrap().result,
            Err(CastRejection::Busy)
        );
        assert!(!kernel.world().body(actor).unwrap().accepted().grounded());
        assert_eq!(
            kernel
                .world()
                .vital(actor, EntityVital::Stamina)
                .unwrap()
                .current,
            stamina
        );
        assert_eq!(
            kernel
                .world()
                .vital(actor, EntityVital::Mana)
                .unwrap()
                .current,
            50
        );
    }
}

#[test]
fn cast_turn_ignores_autonomous_yaw_but_fresh_manual_turn_takes_control() {
    // A fresh press can reclaim control from TurnToObject. A position
    // observation is never a manual turn command. See bace-magic's turn tests.
    let target = EntityId(22);
    let (mut k, binding) = casting_kernel_in(fixture_with_world(|world, geometry| {
        let shape = CollisionShape::prepare(
            vec![CollisionSphere {
                center: Vec3::new(0., 0., 0.5),
                radius: 0.5,
            }],
            0.,
            0.,
        )
        .unwrap()
        .with_nominal_dimensions(0.5, 1.)
        .unwrap();
        let body = Body::spawn_geometry(
            geometry,
            GeometrySpawn {
                cell: 0x100,
                position: Vec3::new(-5., 0., 0.),
                shape: Arc::new(shape),
                capabilities: bace_motion::Capabilities {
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
                id: target,
                cell: CellId(0x100),
                body,
            })
            .unwrap();
        world
            .register_combatant(
                target,
                Combatant::new(CombatantProfile {
                    maximum_health: 100,
                    melee_damage: 1,
                    melee_range: 2.,
                    attack_duration: 1.,
                    strike_offsets: vec![0.5],
                    player: false,
                })
                .unwrap()
                .with_resources(
                    Some(VitalPool {
                        current: 100,
                        maximum: 100,
                    }),
                    Some(VitalPool {
                        current: 100,
                        maximum: 100,
                    }),
                )
                .unwrap(),
            )
            .unwrap();
    }));
    k.register_magic_caster(
        target,
        MagicCaster {
            player: false,
            known_spells: Default::default(),
            school_skills: [0; 5],
            magic_defense: 0,
            mana_conversion: 0,
            components_required: false,
            safe_components: false,
        },
    )
    .unwrap();
    k.register_magic_damage_profile(target, bace_magic::MagicDamageProfile::neutral(false))
        .unwrap();
    k.enqueue(Command::Cast {
        context: context(binding, 1),
        request: CastRequest::Targeted { target, spell: 100 },
    })
    .unwrap();
    k.step().unwrap();
    let started = k.take_cast_outcome().unwrap().result;
    assert!(
        matches!(started, Ok(CastChange::Started { .. })),
        "{started:?}"
    );
    let turn = k
        .world()
        .body(binding.actor)
        .unwrap()
        .server_turn()
        .expect("admitted spell turn");
    let submit = |k: &mut Kernel, sequence, request| {
        let outcome = k.apply_locomotion(LocomotionCommand {
            correlation: u64::from(sequence),
            context: context(binding, sequence),
            teleport: 0,
            reported_stop: None,
            manual_heading: Some(0.5),
            request,
        });
        assert!(outcome.result.is_ok(), "{outcome:?}");
    };
    submit(&mut k, 2, LocomotionRequest::ObservePosition);
    let body = k.world().body(binding.actor).unwrap();
    assert_eq!(body.server_turn(), Some(turn));
    assert!(body.accepted().heading_radians() < 0.3);
    submit(
        &mut k,
        3,
        LocomotionRequest::State(RawLocomotionState {
            standing_long_jump: false,
            style: 0x80000049,
            current_hold: 0,
            forward: (0x41000003, 0, 1.),
            sidestep: (0, 0, 1.),
            turn: (0x6500000d, 0, 1.),
        }),
    );
    let body = k.world().body(binding.actor).unwrap();
    assert!(body.server_turn().is_none());
    assert!(body.manual_turning());
    assert_eq!(body.accepted().heading_radians(), 0.5);
    k.step().unwrap();
    assert!(
        k.world()
            .body(binding.actor)
            .unwrap()
            .server_turn()
            .is_none()
    );

    // Once facing the target, a fresh forward drive during the turn
    // must give way to the first server gesture's Ready transition.
    let mut forward = locomotion::command(binding, 4, LocomotionRequest::State(run()));
    forward.manual_heading = Some(std::f32::consts::FRAC_PI_2);
    assert!(k.apply_locomotion(forward).result.is_ok());
    assert!(
        k.world()
            .body(binding.actor)
            .unwrap()
            .has_manual_translation()
    );
    k.step().unwrap();
    assert!(k.world().active_slide_gesture(binding.actor).is_some());
    assert!(
        !k.world()
            .body(binding.actor)
            .unwrap()
            .has_manual_translation()
    );
    assert!(k.take_cast_outcome().is_none());
}

#[test]
fn fresh_cast_cancels_the_idle_stop_before_it_can_move_the_caster() {
    let (mut kernel, binding) = casting_kernel();
    let actor = binding.actor;
    kernel.step().unwrap();
    let mut press = locomotion::command(binding, 1, LocomotionRequest::State(run()));
    press.reported_stop = Some((0x100, [0., 0., 0.]));
    kernel.apply_locomotion(press).result.unwrap();
    for _ in 0..15 {
        kernel.step().unwrap();
    }
    let before = kernel.world().body(actor).unwrap().accepted().position();
    assert!(before.y > 0.8);
    let mut neutral = run();
    neutral.forward = (0x41000003, 0, 1.);
    let mut release = locomotion::command(binding, 2, LocomotionRequest::State(neutral));
    release.reported_stop = Some((0x100, [before.x, before.y - 0.8, before.z]));
    kernel.apply_locomotion(release).result.unwrap();
    for _ in 0..89 {
        kernel.step().unwrap();
    }
    begin(&mut kernel, binding);
    for _ in 0..175 {
        kernel.step().unwrap();
        while kernel.take_magic_event().is_some() {}
        assert_eq!(
            kernel.world().body(actor).unwrap().accepted().position(),
            before
        );
    }
    assert!(matches!(
        kernel.take_cast_outcome().unwrap().result,
        Ok(CastChange::Completed { .. })
    ));
}
