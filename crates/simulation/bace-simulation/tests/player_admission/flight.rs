//! ACE 47edade3 MovementSystem.GetJumpHeight and WeenieObject.InqJumpVelocity.
//! Retail da50a013 ClientCombatSystem::GetPowerBarLevel (0x0056ADE0) bounds
//! jump input. JumpPack::Pack also carries predicted position and velocity.
//! Neither field is available to this authenticated control lane.
use super::locomotion::{admit_locomotion, command, state};
use super::*;
use bace_gameplay_api::locomotion::*;

fn grounded() -> (Kernel, CharacterBinding) {
    let (kernel, input) = fixture();
    let (mut kernel, binding) = admit_locomotion(kernel, input, 1.0);
    kernel.step().unwrap();
    assert!(accepted(&kernel, binding).grounded());
    (kernel, binding)
}

fn accepted(kernel: &Kernel, binding: CharacterBinding) -> AcceptedState {
    kernel.world().body(binding.actor).unwrap().accepted()
}

fn stamina(kernel: &Kernel, binding: CharacterBinding) -> u32 {
    kernel
        .world()
        .vital(binding.actor, EntityVital::Stamina)
        .unwrap()
        .current
}

#[test]
fn malformed_jump_charge_is_atomic_and_valid_endpoints_still_launch() {
    let (mut kernel, binding) = grounded();
    let actor = binding.actor;
    let initial = accepted(&kernel, binding);
    let revision = kernel.world().combatant(actor).unwrap().revision();
    for (sequence, extent) in (1..).zip([
        f32::NEG_INFINITY,
        -f32::MAX,
        -f32::MIN_POSITIVE,
        f32::from_bits(1.0f32.to_bits() + 1),
        f32::MAX,
        f32::INFINITY,
        f32::NAN,
    ]) {
        let jump = command(binding, sequence, LocomotionRequest::Jump { extent });
        assert_eq!(
            kernel.apply_locomotion(jump).result,
            Err(LocomotionRejection::Invalid)
        );
        assert_eq!(accepted(&kernel, binding), initial);
        assert_eq!(
            kernel.world().combatant(actor).unwrap().revision(),
            revision
        );
        assert_eq!(stamina(&kernel, binding), 50);
    }
    kernel.step().unwrap();
    assert_eq!(accepted(&kernel, binding), initial);
    // Non-autonomous zero and autonomous minimum both give a small jump.
    for (sequence, extent, cost) in [(8, 0., 2), (9, 0.001, 3), (10, 1., 6)] {
        let before = stamina(&kernel, binding);
        let jump = command(binding, sequence, LocomotionRequest::Jump { extent });
        assert_eq!(
            kernel.apply_locomotion(jump).result.unwrap().stamina,
            Some((before, before - cost))
        );
        kernel.step().unwrap();
        let launched = accepted(&kernel, binding);
        assert!(!launched.grounded());
        assert!(launched.position().z > 0. && launched.position().z < 0.19);
        for _ in 0..40 {
            if accepted(&kernel, binding).grounded() {
                break;
            }
            kernel.step().unwrap();
        }
        assert!(accepted(&kernel, binding).grounded());
    }
}

#[test]
fn inflated_axis_speeds_never_accelerate_the_authoritative_drive() {
    let (mut kernel, binding) = grounded();
    let initial = accepted(&kernel, binding);
    let mut sequence = 1;
    for speed in [
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NAN,
        f32::MAX,
        -2.,
        1.001,
    ] {
        let raw = state();
        for forged in [
            RawLocomotionState {
                forward: (0x4500_0005, 0, speed),
                ..raw
            },
            RawLocomotionState {
                sidestep: (0x6500_000f, 0, speed),
                ..raw
            },
            RawLocomotionState {
                turn: (0x6500_000d, 0, speed),
                ..raw
            },
        ] {
            let move_to = command(binding, sequence, LocomotionRequest::State(forged));
            assert_eq!(
                kernel.apply_locomotion(move_to).result,
                Err(LocomotionRejection::Invalid)
            );
            sequence += 1;
        }
        kernel.step().unwrap();
        assert_eq!(accepted(&kernel, binding), initial);
    }
    // A burst of legal requests before a tick selects one drive just once.
    let (mut control, owner) = grounded();
    let run = LocomotionRequest::State(state());
    control
        .apply_locomotion(command(owner, 1, run))
        .result
        .unwrap();
    for i in sequence..sequence + 20 {
        kernel
            .apply_locomotion(command(binding, i, run))
            .result
            .unwrap();
        assert_eq!(accepted(&kernel, binding), initial);
    }
    kernel.step().unwrap();
    control.step().unwrap();
    let actual = accepted(&kernel, binding);
    assert_eq!(actual, accepted(&control, owner));
    assert!(actual.position().y > 0.);
}

#[test]
fn repeated_jump_ready_rest_and_heading_reports_cannot_suspend_or_redirect_flight() {
    let (mut kernel, binding) = grounded();
    let (mut control, owner) = grounded();
    let full = LocomotionRequest::Jump { extent: 1. };
    for (k, b) in [(&mut kernel, binding), (&mut control, owner)] {
        k.apply_locomotion(command(b, 1, LocomotionRequest::State(state())))
            .result
            .unwrap();
        k.apply_locomotion(command(b, 2, full)).result.unwrap();
        assert_eq!(stamina(k, b), 44);
    }
    // Distinct fresh sequence numbers also cannot stack pending launches.
    for i in 3..12 {
        assert_eq!(
            kernel.apply_locomotion(command(binding, i, full)).result,
            Err(LocomotionRejection::Invalid)
        );
    }
    let mut peak = 0.0f32;
    let mut landed = None;
    for tick in 1..=45 {
        kernel.step().unwrap();
        control.step().unwrap();
        let actual = accepted(&kernel, binding);
        let expected = accepted(&control, owner);
        assert_eq!(actual.position(), expected.position(), "tick {tick}");
        assert_eq!(actual.velocity(), expected.velocity(), "tick {tick}");
        assert_eq!(actual.grounded(), expected.grounded());
        assert_eq!(stamina(&kernel, binding), 44);
        if actual.grounded() {
            landed = Some(tick);
            break;
        }
        // Jump skill 100 with no burden and scale 1 gives h = 1.635714...
        // and initial vertical speed sqrt(32.06). Check each 30 Hz sample
        // against the free-fall trajectory independently of the control.
        let seconds = f64::from(tick) / 30.;
        let z = 32.06f64.sqrt() * seconds - 4.9 * seconds * seconds;
        assert!(
            (f64::from(actual.position().z) - z).abs() < 0.001,
            "tick {tick}: {actual:?}"
        );
        peak = peak.max(actual.position().z);
        let sequence = 20 + 4 * tick;
        for (i, request) in [
            full,
            LocomotionRequest::State(RawLocomotionState {
                forward: (0x4100_0014, 0, 1.),
                ..state()
            }),
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(
                kernel
                    .apply_locomotion(command(binding, sequence + i as u32, request))
                    .result,
                Err(LocomotionRejection::Invalid)
            );
        }
        let mut report = command(binding, sequence + 2, LocomotionRequest::ObservePosition);
        report.manual_heading = Some(std::f32::consts::PI);
        kernel.apply_locomotion(report).result.unwrap();
        let drive = if tick % 2 == 0 {
            0x4100_0003
        } else {
            0x4500_0006
        };
        let raw = RawLocomotionState {
            forward: (drive, 0, 1.),
            ..state()
        };
        kernel
            .apply_locomotion(command(
                binding,
                sequence + 3,
                LocomotionRequest::State(raw),
            ))
            .result
            .unwrap();
    }
    assert_eq!(landed, Some(35));
    assert!((1.63..=1.636).contains(&peak));
    assert!(accepted(&kernel, binding).position().z.abs() < 0.001);
    kernel
        .apply_locomotion(command(binding, 300, full))
        .result
        .unwrap();
    assert_eq!(stamina(&kernel, binding), 38);
}
