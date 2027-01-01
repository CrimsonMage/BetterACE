//! Authenticated controls and jump authorization, including commands admitted
//! before physics consumes the current step's requested movement.
use super::locomotion::{admit_locomotion, command, state};
use super::*;
use bace_gameplay_api::locomotion::*;
const TARGET: EntityId = EntityId(22);
const STYLE: u32 = 0x8000_003c;

fn melee(distance: f32) -> (Kernel, CharacterBinding) {
    let (mut kernel, mut input) = fixture_with_world(|world, geometry| {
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
                position: Vec3::new(0., distance, 0.),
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
                id: TARGET,
                cell: CellId(0x100),
                body,
            })
            .unwrap();
        world
            .register_combatant(
                TARGET,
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
                    None,
                )
                .unwrap(),
            )
            .unwrap();
    });
    kernel
        .configure_combat_random_shared(
            Arc::new(bace_random::RandomRoot::new([9; 32], 1).unwrap()),
            1,
        )
        .unwrap();
    kernel
        .register_physical_combat(TARGET, Arc::new(prepared(false)))
        .unwrap();
    input.combatant.set_mode(2);
    Arc::make_mut(&mut input.locomotion).profile.style = STYLE;
    let unarmed = Arc::make_mut(&mut input.physical);
    unarmed.style = STYLE;
    unarmed.maneuvers[0].style = STYLE;
    unarmed.maneuvers[0].attack_type = 1;
    input.physical_motions = fixture_physical_motions(STYLE);
    Arc::make_mut(&mut input.physical_source).profile = input.physical.clone();
    let (mut kernel, binding) = admit_locomotion(kernel, input, 1.);
    kernel.step().unwrap();
    (kernel, binding)
}

fn attack(binding: CharacterBinding, sequence: u32) -> Command {
    Command::Combat {
        context: command(binding, sequence, LocomotionRequest::ObservePosition).context,
        request: CombatRequest::TargetedMelee {
            target: TARGET,
            height: 2,
            power: 0.5,
        },
    }
}

fn controls() -> RawLocomotionState {
    RawLocomotionState {
        style: STYLE,
        ..state()
    }
}
fn approaching(kernel: &Kernel, binding: CharacterBinding) -> bool {
    kernel
        .world()
        .body(binding.actor)
        .unwrap()
        .server_move()
        .is_some()
}
fn assert_cancelled_once(kernel: &mut Kernel) {
    let mut cancellations = 0;
    for _ in 0..30 {
        while let Some(event) = kernel.take_physical_combat_event() {
            match event {
                PhysicalCombatEvent::AttackCancelled { .. } => cancellations += 1,
                PhysicalCombatEvent::Impact { .. } | PhysicalCombatEvent::Fault { .. } => {
                    panic!("{event:?}")
                }
                _ => {}
            }
        }
        kernel.step().unwrap();
    }
    assert_eq!(cancellations, 1);
}

#[test]
fn translation_or_takeoff_rejects_new_attack_even_before_the_next_sweep() {
    let mut strafe = controls();
    strafe.forward = (0x41000003, 0, 1.);
    strafe.sidestep = (0x6500000f, 0, 1.);
    strafe.turn = (0x6500000d, 0, 1.);
    for request in [
        LocomotionRequest::State(controls()),
        LocomotionRequest::State(strafe),
        LocomotionRequest::Jump { extent: 1. },
    ] {
        let (mut kernel, binding) = melee(2.);
        kernel
            .apply_locomotion(command(binding, 1, request))
            .result
            .unwrap();
        kernel.enqueue(attack(binding, 2)).unwrap();
        kernel.step().unwrap();
        assert_eq!(
            kernel.take_combat_outcome().unwrap().result,
            Err(CombatRejection::Busy)
        );
        assert!(kernel.take_physical_combat_event().is_none());
        if matches!(request, LocomotionRequest::Jump { .. }) {
            assert!(
                !kernel
                    .world()
                    .body(binding.actor)
                    .unwrap()
                    .accepted()
                    .grounded()
            );
            kernel.enqueue(attack(binding, 3)).unwrap();
            kernel.step().unwrap();
            assert_eq!(
                kernel.take_combat_outcome().unwrap().result,
                Err(CombatRejection::Busy)
            );
        }
    }
}

#[test]
fn authorized_jump_cancels_the_active_approach_after_validation_only() {
    let (mut kernel, binding) = melee(8.);
    kernel.enqueue(attack(binding, 1)).unwrap();
    kernel.step().unwrap();
    assert!(kernel.take_combat_outcome().unwrap().result.is_ok());
    assert!(approaching(&kernel, binding));
    let jump = command(binding, 2, LocomotionRequest::Jump { extent: 1. });
    let mut stale = jump;
    stale.teleport = 1;
    assert_eq!(
        kernel.apply_locomotion(stale).result.unwrap_err(),
        LocomotionRejection::Stale
    );
    assert!(approaching(&kernel, binding));
    let accepted = kernel.apply_locomotion(jump).result.unwrap();
    let (before, after) = accepted.stamina.unwrap();
    assert!(before > after);
    let body = kernel.world().body(binding.actor).unwrap();
    assert!(body.jump_pending());
    assert!(body.server_move().is_none());
    assert_cancelled_once(&mut kernel);
}

#[test]
fn rejected_and_turn_only_input_preserve_the_attack_until_valid_strafe() {
    let (mut kernel, binding) = melee(2.);
    kernel.enqueue(attack(binding, 1)).unwrap();
    kernel.step().unwrap();
    assert!(kernel.take_combat_outcome().unwrap().result.is_ok());
    assert!(matches!(
        kernel.take_physical_combat_event(),
        Some(PhysicalCombatEvent::Motion { .. })
    ));
    let mut turn = controls();
    turn.forward = (0x41000003, 0, 1.);
    turn.turn = (0x6500000d, 0, 1.);
    kernel
        .apply_locomotion(command(binding, 2, LocomotionRequest::State(turn)))
        .result
        .unwrap();
    let mut strafe = turn;
    strafe.sidestep = (0x6500000f, 0, 1.);
    assert_eq!(
        kernel
            .apply_locomotion(command(binding, 2, LocomotionRequest::State(strafe)))
            .result
            .unwrap_err(),
        LocomotionRejection::Stale
    );
    assert!(kernel.take_physical_combat_event().is_none());
    kernel
        .apply_locomotion(command(binding, 3, LocomotionRequest::State(strafe)))
        .result
        .unwrap();
    assert_cancelled_once(&mut kernel);
}

#[test]
fn valid_turn_keeps_the_queued_approach_until_a_translation() {
    let (mut kernel, binding) = melee(8.);
    kernel.enqueue(attack(binding, 1)).unwrap();
    kernel.step().unwrap();
    assert!(kernel.take_combat_outcome().unwrap().result.is_ok());
    assert!(approaching(&kernel, binding));
    let mut turn = controls();
    turn.forward = (0x41000003, 0, 1.);
    turn.turn = (0x6500000d, 0, 1.);
    kernel
        .apply_locomotion(command(binding, 2, LocomotionRequest::State(turn)))
        .result
        .unwrap();
    kernel.step().unwrap();
    let event = kernel.take_physical_combat_event();
    assert!(event.is_none(), "{event:?}");
    assert!(approaching(&kernel, binding));
    kernel
        .apply_locomotion(command(binding, 3, LocomotionRequest::State(controls())))
        .result
        .unwrap();
    assert!(!approaching(&kernel, binding));
    assert_cancelled_once(&mut kernel);
}

#[test]
fn accepted_ready_allows_a_new_swing_after_walking() {
    let (mut kernel, binding) = melee(2.);
    kernel
        .apply_locomotion(command(binding, 1, LocomotionRequest::State(controls())))
        .result
        .unwrap();
    kernel.step().unwrap();
    assert!(
        kernel
            .world()
            .body(binding.actor)
            .unwrap()
            .has_manual_translation()
    );
    kernel.enqueue(attack(binding, 2)).unwrap();
    kernel.step().unwrap();
    assert_eq!(
        kernel.take_combat_outcome().unwrap().result,
        Err(CombatRejection::Busy)
    );
    let mut ready = controls();
    ready.forward = (0x41000003, 0, 1.);
    kernel
        .apply_locomotion(command(binding, 3, LocomotionRequest::State(ready)))
        .result
        .unwrap();
    kernel.enqueue(attack(binding, 4)).unwrap();
    kernel.step().unwrap();
    assert!(kernel.take_combat_outcome().unwrap().result.is_ok());
    assert!(matches!(
        kernel.take_physical_combat_event(),
        Some(PhysicalCombatEvent::Motion { .. })
    ));
    assert!(
        !kernel
            .world()
            .body(binding.actor)
            .unwrap()
            .has_manual_translation()
    );
}
