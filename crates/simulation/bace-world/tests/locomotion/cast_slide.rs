//! A cast uses either an action-list command or a forward substate.
use super::*;
#[test]
fn only_a_rootless_cast_projects_manual_slide_alongside_the_server_action() {
    use bace_gameplay_api::visibility::{AcceptedMotionAction, AcceptedMotionDomain};
    let actor = EntityId(1);
    for (domain, root, slide, substate) in [
        (MotionDomain::Casting, 0., true, false),
        (MotionDomain::Casting, 0., true, true),
        (MotionDomain::Casting, 0.1, false, false),
        (MotionDomain::Physical, 0., false, false),
        (MotionDomain::Casting, 0.1, false, true),
        (MotionDomain::Physical, 0., false, true),
    ] {
        let (mut world, style) = fixture(false);
        world.body_mut(actor).unwrap().stop_motion_to_ready();
        let ready = world.source_motion_state(actor).unwrap();
        let clip = |animation, y| ExecutionClip {
            animation,
            frame_count: 8,
            low: 0,
            high: -1,
            framerate: 30.,
            frames: vec![
                RootFrame {
                    translation: Vec3::new(0., y, 0.),
                    heading: 0.,
                };
                8
            ]
            .into(),
            hooks: vec![].into(),
        };
        // Armor Self I uses the 0x39 substate in the retail replay.
        let mut casting = ready;
        if substate {
            casting.substate = 0x4000_0039;
            casting.speed = 2.;
        }
        let chain = PreparedMotionChain::prepare(
            vec![clip(1, root), clip(2, 0.)],
            1,
            1,
            style.profile.ready,
            if substate {
                casting.substate
            } else {
                0x1300_0132
            },
            2.,
        )
        .unwrap()
        .with_source_transition(SourceMotionTransition {
            before: ready,
            after: casting,
            continues_cycle: false,
        })
        .unwrap();
        let token = MotionToken {
            domain,
            owner: 7,
            sequence: 1,
        };
        world.begin_motion(actor, token, Arc::new(chain)).unwrap();
        let projection = |world: &World| {
            world
                .accepted_object_view(actor)
                .unwrap()
                .motion
                .unwrap()
                .unwrap()
        };
        let stationary = projection(&world);
        assert!(!stationary.autonomous);
        assert_eq!(stationary.sidestep_rate, 0.);
        assert_eq!(stationary.turn_rate, 0.);
        assert_eq!(stationary.actions.len(), usize::from(!substate));
        assert_eq!(stationary.forward_motion, casting.substate);
        let expected_substate = (slide && substate).then_some(AcceptedMotionAction {
            domain: AcceptedMotionDomain::Casting,
            owner: 7,
            sequence: 1,
            motion: 0x4000_0039,
            speed: 2.,
        });
        assert_eq!(stationary.cast_substate, expected_substate);

        world
            .body_mut(actor)
            .unwrap()
            .submit_animated_axes(
                0,
                2,
                style.clone(),
                LocomotionAxes {
                    sidestep: 1.,
                    turn: -1.,
                    sidestep_run: true,
                    turn_run: true,
                    ..Default::default()
                },
                1.25,
                None,
            )
            .unwrap();
        let moving = projection(&world);
        if !slide {
            assert_eq!(moving, stationary);
            continue;
        }
        // ACE MovementData.cs:120–156 encodes rates and commands together.
        assert_eq!(moving.sidestep_rate, 1.56);
        assert_eq!(moving.turn_rate, -1.5);
        assert_eq!(moving.actions, stationary.actions);
        assert_eq!(moving.cast_substate, expected_substate);
        assert_eq!(moving.forward_motion, ready.substate);
        if !substate {
            assert_eq!(moving.actions[0].domain, AcceptedMotionDomain::Casting);
        }
        assert!(moving.autonomous);
        world.tick().unwrap();
        assert_eq!(projection(&world), moving);
        assert_eq!(world.source_motion_state(actor), Some(casting));
        if substate {
            // A slow release can outlive the gesture. No second server
            // command for 0x39 may appear at the callback boundary.
            for _ in 0..10 {
                world.tick().unwrap();
            }
            assert!(world.active_slide_gesture(actor).is_none());
            assert_eq!(projection(&world), moving);
            world.body_mut(actor).unwrap().stop_motion_to_ready();
            let stopped = projection(&world);
            assert!(!stopped.autonomous);
            assert_eq!(stopped.cast_substate, None);
            assert_eq!(stopped.forward_motion, ready.substate);
            assert_eq!(stopped.sidestep_rate, 0.);
            continue;
        }
        assert_eq!(world.source_motion_token(actor), Some(token));
        world
            .body_mut(actor)
            .unwrap()
            .submit_animated_axes(0, 3, style, LocomotionAxes::default(), 1.25, None)
            .unwrap();
        assert_eq!(
            projection(&world),
            bace_gameplay_api::visibility::AcceptedObjectMotion {
                autonomous: true,
                ..stationary
            }
        );
        assert!(world.has_pending_action_motion(actor));
    }
}
