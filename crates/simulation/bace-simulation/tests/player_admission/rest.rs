//! Retained ACE MotionCommand substates from 47edade3, carried only in the
//! authenticated forward command of MoveToState.
use super::locomotion::{admit_locomotion, command, state};
use super::*;
use bace_gameplay_api::locomotion::*;

fn admitted() -> (Kernel, CharacterBinding) {
    let (kernel, input) = fixture();
    let (mut kernel, binding) = admit_locomotion(kernel, input, 1.);
    kernel.step().unwrap();
    (kernel, binding)
}
fn pose(motion: u32) -> LocomotionRequest {
    LocomotionRequest::State(RawLocomotionState {
        forward: (motion, 0, 1.),
        ..state()
    })
}
fn forward(kernel: &Kernel, binding: CharacterBinding) -> u32 {
    kernel
        .world()
        .body(binding.actor)
        .unwrap()
        .locomotion_projection()
        .unwrap()
        .1
        .forward_motion
}

#[test]
fn retained_poses_are_stationary_visible_and_end_on_a_walk_or_ready() {
    let (mut kernel, binding) = admitted();
    let position = kernel
        .world()
        .body(binding.actor)
        .unwrap()
        .accepted()
        .position();
    for (sequence, motion) in (1..).zip([
        0x41000012, 0x41000013, 0x41000014, 0x430000f7, 0x4300013d, 0x4300013e, 0x4300013f,
    ]) {
        let accepted = kernel
            .apply_locomotion(command(binding, sequence, pose(motion)))
            .result
            .unwrap();
        assert_eq!(
            accepted.view.motion.unwrap().unwrap().forward_motion,
            motion
        );
        kernel.refresh_locomotion_actor(binding.actor).unwrap();
        kernel.step().unwrap();
        assert_eq!(forward(&kernel, binding), motion);
        assert_eq!(
            kernel
                .world()
                .body(binding.actor)
                .unwrap()
                .accepted()
                .position(),
            position
        );
    }
    kernel
        .apply_locomotion(command(binding, 8, pose(0x41000003)))
        .result
        .unwrap();
    assert_eq!(forward(&kernel, binding), 0x41000003);
    kernel
        .apply_locomotion(command(binding, 9, pose(0x41000014)))
        .result
        .unwrap();
    kernel
        .apply_locomotion(command(binding, 10, LocomotionRequest::State(state())))
        .result
        .unwrap();
    kernel.step().unwrap();
    assert_eq!(forward(&kernel, binding), 0x44000007);
    assert_ne!(
        kernel
            .world()
            .body(binding.actor)
            .unwrap()
            .accepted()
            .position(),
        position
    );
}

#[test]
fn stale_or_mixed_controls_and_single_kneel_action_cannot_replace_rest() {
    let (mut kernel, binding) = admitted();
    kernel
        .apply_locomotion(command(binding, 1, pose(0x41000013)))
        .result
        .unwrap();
    let mut mixed = state();
    mixed.forward = (0x41000014, 0, 1.);
    mixed.turn = (0x6500000d, 0, 1.);
    for request in [
        pose(0x13000092),
        LocomotionRequest::State(mixed),
        LocomotionRequest::State(RawLocomotionState {
            forward: (0x41000014, 0, f32::NAN),
            ..state()
        }),
    ] {
        assert_eq!(
            kernel
                .apply_locomotion(command(binding, 2, request))
                .result
                .unwrap_err(),
            LocomotionRejection::Invalid
        );
    }
    assert_eq!(
        kernel
            .apply_locomotion(command(binding, 1, pose(0x41000014)))
            .result
            .unwrap_err(),
        LocomotionRejection::Stale
    );
    assert_eq!(forward(&kernel, binding), 0x41000013);
}
#[test]
fn retail_jump_gate_preserves_stamina_and_pose_until_ready() {
    for motion in 0x4100_0012..=0x4100_0014 {
        let (mut kernel, binding) = admitted();
        let jump = LocomotionRequest::Jump { extent: 1. };
        let stamina = |kernel: &Kernel| {
            kernel
                .world()
                .vital(binding.actor, EntityVital::Stamina)
                .unwrap()
                .current
        };
        kernel
            .apply_locomotion(command(binding, 1, pose(motion)))
            .result
            .unwrap();
        let before = stamina(&kernel);
        assert_eq!(
            kernel
                .apply_locomotion(command(binding, 2, jump))
                .result
                .unwrap_err(),
            LocomotionRejection::Invalid
        );
        assert_eq!(stamina(&kernel), before);
        assert_eq!(forward(&kernel, binding), motion);
        kernel
            .apply_locomotion(command(binding, 3, pose(0x41000003)))
            .result
            .unwrap();
        kernel
            .apply_locomotion(command(binding, 4, jump))
            .result
            .unwrap();
        assert!(stamina(&kernel) < before);
    }
}

#[test]
fn jump_ends_kneel_state_and_prevents_reentry_until_authoritative_contact() {
    let (mut kernel, binding) = admitted();
    kernel
        .apply_locomotion(command(binding, 1, pose(0x430000f7)))
        .result
        .unwrap();
    kernel
        .apply_locomotion(command(binding, 2, LocomotionRequest::Jump { extent: 1. }))
        .result
        .unwrap();
    for sequence in 3..=4 {
        assert_eq!(forward(&kernel, binding), 0x41000003);
        assert_eq!(
            kernel
                .apply_locomotion(command(binding, sequence, pose(0x41000014)))
                .result
                .unwrap_err(),
            LocomotionRejection::Invalid
        );
        kernel.step().unwrap();
        assert!(
            !kernel
                .world()
                .body(binding.actor)
                .unwrap()
                .accepted()
                .grounded()
        );
    }
}

#[test]
fn server_rest_requires_stationary_ground_contact_and_preserves_manual_sequence() {
    let (kernel, input) = fixture();
    let mut body = input.actor.body;
    let profile = fixture_locomotion();
    let sit = Some(0x4100_0013);
    let submit = |body: &mut Body, sequence, forward| {
        body.submit_animated_locomotion(
            0,
            sequence,
            profile.clone(),
            bace_motion::LocomotionControls {
                forward,
                ..Default::default()
            },
            1.,
        )
    };
    submit(&mut body, 1, 0.).unwrap();
    assert!(
        body.set_stationary_rest(sit).is_err(),
        "await ground contact"
    );
    body.step_geometry(kernel.world().geometry().unwrap(), 0x100, 1, &[])
        .unwrap();
    body.set_stationary_rest(sit).unwrap();
    assert!(body.resting());
    assert!(!body.locomotion_autonomous());
    assert_eq!(
        body.locomotion_projection().unwrap().1.forward_motion,
        0x4100_0013
    );
    assert!(
        submit(&mut body, 1, 0.).is_err(),
        "old player input remains stale"
    );
    body.set_stationary_rest(None).unwrap();
    assert_eq!(
        body.locomotion_projection().unwrap().1.forward_motion,
        0x4100_0003
    );
    body.set_stationary_rest(sit).unwrap();
    submit(&mut body, 2, 1.).unwrap();
    assert!(!body.resting());
    assert!(body.set_stationary_rest(sit).is_err(), "active walk");
    submit(&mut body, 3, 0.).unwrap();
    body.authorize_jump_command(0, 4, 0.5).unwrap();
    assert!(body.set_stationary_rest(sit).is_err(), "pending jump");
}
