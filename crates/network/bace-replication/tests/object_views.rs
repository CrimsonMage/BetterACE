use bace_gameplay_api::visibility::*;
use bace_replication::{
    BatchLimits, ObjectProjection, SequenceKind as K, Sequences, physics_sequences,
    project_accepted_server_motion, project_server_motion,
};
use bace_types::EntityId;
use bace_wire::*;
fn limits() -> ObjectCodecLimits {
    ObjectCodecLimits {
        max_message_bytes: 4096,
        max_model_entries: 255,
        max_children: 128,
        max_restrictions: 128,
        max_motion_commands: 64,
        max_string_bytes: 128,
    }
}
fn source() -> ObjectDescription {
    ObjectDescription {
        object_id: 2,
        model: ObjectModel::default(),
        physics: PhysicsDescription {
            state: 0x404410,
            options: PhysicsOptions::default(),
            sequences: physics_sequences(&Sequences::new(10).unwrap()),
        },
        game: ObjectGameData {
            name: "fixture".into(),
            class_id: 1,
            icon_id: 0x06000001,
            item_type: 16,
            description_flags: 0,
            options: ObjectGameOptions::default(),
        },
    }
}
fn view() -> AcceptedObjectView {
    AcceptedObjectView {
        entity: EntityId(2),
        cell: 0x10100001,
        position: [1., 2., 3.],
        velocity: [0.; 3],
        heading_radians: 0.,
        grounded: true,
        epoch: 0,
        held: false,
        motion: Ok(Some(AcceptedObjectMotion {
            cast_substate: None,
            autonomous: false,
            style: 0x8000003c,
            forward_motion: 0x41000003,
            forward_rate: 1.,
            sidestep_rate: 0.,
            turn_rate: 0.,
            actions: vec![AcceptedMotionAction {
                domain: AcceptedMotionDomain::Physical,
                owner: 10,
                sequence: 1,
                motion: 0x40000068,
                speed: 1.5,
            }],
            goal: None,
        })),
    }
}
#[test]
fn frozen_accepted_action_uses_the_canonical_server_motion_counter() {
    let accepted = view();
    let movement = project_accepted_server_motion(&accepted).unwrap();
    let MotionBody::State { state, .. } = &movement.body else {
        panic!("accepted action became a different movement body");
    };
    assert_eq!(state.commands[0].raw_command, 0x68);
    assert_eq!(state.commands[0].speed, 1.5);
    let mut sequences = Sequences::new(10).unwrap();
    let packet = project_server_motion(
        accepted.entity.0,
        &movement,
        &mut sequences,
        BatchLimits {
            max_messages: 1,
            max_bytes: 4096,
            max_message_bytes: 4096,
            max_string_bytes: 128,
        },
    )
    .unwrap();
    assert_eq!(&packet.bytes[4..8], &accepted.entity.0.to_le_bytes());
    assert_eq!(sequences.current(K::Motion, 0), 2);
    let mut unsupported = accepted;
    unsupported
        .motion
        .as_mut()
        .unwrap()
        .as_mut()
        .unwrap()
        .autonomous = true;
    assert!(project_accepted_server_motion(&unsupported).is_err());
}
#[test]
fn source_action_counter_is_assigned_once_and_failed_projection_is_atomic() {
    let mut counters = Sequences::new(10).unwrap();
    let source = source();
    let mut bad = limits();
    bad.max_message_bytes = 1;
    assert!(ObjectProjection::prepare(&source, view(), None, &mut counters, bad).is_err());
    assert_eq!(counters.current(K::Motion, 0), 1);
    let first = ObjectProjection::prepare(&source, view(), None, &mut counters, limits()).unwrap();
    assert_eq!(counters.current(K::Motion, 0), 2);
    let mut next = view();
    next.position[0] = 5.;
    next.velocity = [3., 0., 0.];
    let second =
        ObjectProjection::prepare(&source, next, Some(&first), &mut counters, limits()).unwrap();
    assert_eq!(counters.current(K::Motion, 0), 2);
    assert_eq!(counters.current(K::ObjectPosition, 0), 1);
    let updates = second.refresh_messages(limits()).unwrap();
    let position = PositionUpdate::decode(&updates[1].bytes).unwrap();
    assert_eq!(position.pack.position.origin, [5., 2., 3.]);
    assert_eq!(position.pack.velocity, Some([3., 0., 0.]));
    assert_eq!(position.pack.position_sequence, 1);
    let Some(PhysicsMovement::Motion(motion)) = &second.description.physics.options.movement else {
        panic!()
    };
    let MotionBody::State { state, .. } = &motion.body else {
        panic!()
    };
    assert_eq!(state.commands[0].sequence, 2);
    assert_eq!(state.commands[0].speed, 1.5);
    assert_eq!(
        first.create,
        ObjectProjection::prepare(
            &source,
            view(),
            Some(&first),
            &mut Sequences::new(10).unwrap(),
            limits()
        )
        .unwrap()
        .create
    );
}
#[test]
fn autonomous_run_and_turn_keep_the_previous_server_control_stamp() {
    let mut counters = Sequences::new(10).unwrap();
    let source = source();
    let server = ObjectProjection::prepare(&source, view(), None, &mut counters, limits()).unwrap();
    let server_control = counters.current(K::ObjectServerControl, 0);
    let mut running = view();
    let movement = running.motion.as_mut().unwrap().as_mut().unwrap();
    movement.autonomous = true;
    movement.forward_motion = 0x44000007;
    movement.forward_rate = 1.25;
    movement.turn_rate = -1.5;
    movement.actions.clear();
    let projected =
        ObjectProjection::prepare(&source, running, Some(&server), &mut counters, limits())
            .unwrap();
    let motion = projected.motion_message(limits()).unwrap().unwrap();
    // Pinned ACE MovementData.Write holds ObjectServerControl while advancing
    // ObjectMovement on an autonomous Motion event.
    assert_eq!(&motion.bytes[12..14], &server_control.to_le_bytes());
    assert_eq!(motion.bytes[14], 1);
    assert_eq!(counters.current(K::ObjectServerControl, 0), server_control);
    assert_eq!(counters.current(K::ObjectMovement, 0), 1);
    let Some(PhysicsMovement::Motion(movement)) = &projected.description.physics.options.movement
    else {
        panic!("missing run-and-turn movement state");
    };
    assert!(matches!(
        &movement.body,
        MotionBody::State { state, .. }
            if state.forward_command == Some(7) && state.turn_speed == Some(-1.5)
    ));
}

#[test]
fn held_body_is_frozen_without_faking_idle_or_erasing_velocity() {
    let mut counters = Sequences::new(10).unwrap();
    let first =
        ObjectProjection::prepare(&source(), view(), None, &mut counters, limits()).unwrap();
    let mut held = view();
    held.held = true;
    held.velocity = [1., 2., 3.];
    let result =
        ObjectProjection::prepare(&source(), held, Some(&first), &mut counters, limits()).unwrap();
    assert_ne!(result.description.physics.state & 0x1000000, 0);
    assert_eq!(
        result.description.physics.options.velocity,
        Some([1., 2., 3.])
    );
    assert_eq!(
        result.description.physics.options.movement,
        first.description.physics.options.movement
    );
    assert_eq!(counters.current(K::ObjectState, 0), 1);
}
#[test]
fn accepted_goal_and_teleport_are_projected_from_their_owner() {
    let mut value = view();
    value.epoch = 3;
    value.motion.as_mut().unwrap().as_mut().unwrap().goal = Some(AcceptedMovementGoal {
        control_owner: 4,
        control_sequence: 5,
        goal: ServerMovementGoal::MoveToObject {
            target: EntityId(7),
            parameters: AcceptedMoveParameters {
                flags: 0x1f09eff0,
                distance_to_object: 0.5,
                min_distance: 0.1,
                fail_distance: 15.,
                speed: 1.5,
                walk_run_threshold: 15.,
                desired_heading: 0.,
            },
            run_rate: 1.2,
        },
        target_position: Some((0x10100002, [9., 8., 7.])),
    });
    let mut counters = Sequences::new(10).unwrap();
    let result =
        ObjectProjection::prepare(&source(), value, None, &mut counters, limits()).unwrap();
    assert_eq!(result.description.physics.sequences.teleport, 3);
    let Some(PhysicsMovement::Motion(m)) = &result.description.physics.options.movement else {
        panic!()
    };
    assert!(
        matches!(&m.body,MotionBody::MoveToObject{target:7,cell:0x10100002,origin,parameters,run_rate} if *origin==[9.,8.,7.]&&parameters.flags==0x1f09eff0&&*run_rate==1.2)
    );
}

#[test]
fn canonical_portal_flags_survive_immutable_initial_blueprint_without_repeating_state_update() {
    let source = source();
    let mut counters = Sequences::new(10).unwrap();
    let first = ObjectProjection::prepare(&source, view(), None, &mut counters, limits()).unwrap();
    let before = counters.current(K::ObjectState, 0);
    let materialized = ObjectProjection::prepare_with_public_state(
        &source,
        view(),
        Some(&first),
        &mut counters,
        limits(),
        false,
        Some(8),
    )
    .unwrap();
    assert_eq!(materialized.description.physics.state, 8);
    assert_eq!(source.physics.state, 0x404410);
    assert_eq!(
        counters.current(K::ObjectState, 0),
        before,
        "portal already projected its state stamp"
    );
    assert!(
        materialized
            .updates
            .iter()
            .all(|m| u32::from_le_bytes(m.bytes[..4].try_into().unwrap()) != 0xf74b)
    );
}

fn slide() -> AcceptedObjectView {
    let mut player = view();
    let motion = player.motion.as_mut().unwrap().as_mut().unwrap();
    motion.style = 0x8000_0049;
    motion.autonomous = true;
    motion.forward_motion = 0x4500_0005;
    motion.forward_rate = -0.65;
    motion.sidestep_rate = -1.;
    motion.turn_rate = 1.5;
    motion.actions[0] = AcceptedMotionAction {
        domain: AcceptedMotionDomain::Casting,
        owner: 10,
        sequence: 1,
        motion: 0x1300_0132,
        speed: 2.,
    };
    player
}

// ACE 47edade3 Network/Motion/MovementData.cs:184–210,
// InterpretedMotionState.cs:127–158, MotionItem.cs:91–105.
// State masks 7 and 127 plus one command. GDLE 353cbab5
// SpellcastingManager.cpp:163–170,335–360 starts the gesture at 2x.
// The next state is autonomous, the continuing command is server-owned.
const CAST_STOP: [u8; 40] = [
    0x4c, 0xf7, 0, 0, 2, 0, 0, 0, 0, 0, 1, 0, 1, 0, 0, 0, 0, 0, 0x49, 0, 0x87, 0, 0, 0, 0x49, 0, 3,
    0, 0, 0, 0x80, 0x3f, 0x32, 1, 2, 0, 0, 0, 0, 0x40,
];
const SLIDING: [u8; 52] = [
    0x4c, 0xf7, 0, 0, 2, 0, 0, 0, 0, 0, 2, 0, 1, 0, 1, 0, 0, 0, 0x49, 0, 0xff, 0, 0, 0, 0x49, 0, 5,
    0, 15, 0, 13, 0, 0x66, 0x66, 0x26, 0xbf, 0, 0, 0x80, 0xbf, 0, 0, 0xc0, 0x3f, 0x32, 1, 2, 0, 0,
    0, 0, 0x40,
];

#[test]
fn first_cast_precedes_coalesced_slide_and_owner_can_recover_its_stop() {
    for existing in [false, true] {
        let mut counters = Sequences::new(10).unwrap();
        let mut ready = view();
        ready
            .motion
            .as_mut()
            .unwrap()
            .as_mut()
            .unwrap()
            .actions
            .clear();
        let old = existing.then(|| {
            ObjectProjection::prepare(&source(), ready, None, &mut counters, limits()).unwrap()
        });
        let first =
            ObjectProjection::prepare(&source(), slide(), old.as_ref(), &mut counters, limits())
                .unwrap();
        assert_eq!(first.updates.len(), 1);
        assert_eq!(first.updates[0].queue, 10);
        assert_eq!(first.updates[0].bytes, CAST_STOP);
        assert!(first.missed_cast_stop_message(limits()).unwrap().is_none());
        let next =
            ObjectProjection::prepare(&source(), slide(), Some(&first), &mut counters, limits())
                .unwrap();
        assert_eq!(next.updates.len(), 1);
        assert_eq!(next.updates[0].bytes, SLIDING);
        let mut missed = CAST_STOP;
        missed[10] = 2; // current movement stamp, same server-control and action stamps
        assert_eq!(
            next.missed_cast_stop_message(limits())
                .unwrap()
                .unwrap()
                .bytes,
            missed
        );
        assert_eq!(
            next.motion_message(limits()).unwrap().unwrap().bytes,
            SLIDING
        );
        let repeated =
            ObjectProjection::prepare(&source(), slide(), Some(&next), &mut counters, limits())
                .unwrap();
        assert!(repeated.updates.is_empty());
        assert_eq!(counters.current(K::Motion, 0), 2);
        assert_eq!(counters.current(K::ObjectServerControl, 0), 1);
        let mut changed = slide();
        changed.motion.as_mut().unwrap().as_mut().unwrap().actions[0].sequence += 1;
        let second =
            ObjectProjection::prepare(&source(), changed, Some(&repeated), &mut counters, limits())
                .unwrap();
        let mut expected = CAST_STOP;
        expected[10] = 3;
        expected[12] = 2;
        expected[34] = 3;
        assert_eq!(second.updates[0].bytes, expected);
    }
}

#[test]
fn only_cast_actions_can_claim_a_gesture_stop_and_failure_is_atomic() {
    let mut counters = Sequences::new(10).unwrap();
    let mut bad = slide();
    bad.motion.as_mut().unwrap().as_mut().unwrap().turn_rate = f32::NAN;
    assert!(ObjectProjection::prepare(&source(), bad, None, &mut counters, limits()).is_err());
    let mut narrow = limits();
    narrow.max_motion_commands = 0;
    assert!(ObjectProjection::prepare(&source(), slide(), None, &mut counters, narrow).is_err());
    assert_eq!(counters.current(K::Motion, 0), 1);
    assert_eq!(counters.current(K::ObjectMovement, 0), 0);
    assert_eq!(counters.current(K::ObjectServerControl, 0), 0);
    let mut other = slide();
    other.motion.as_mut().unwrap().as_mut().unwrap().actions[0].domain =
        AcceptedMotionDomain::Physical;
    let p = ObjectProjection::prepare(&source(), other, None, &mut counters, limits()).unwrap();
    assert_eq!(p.motion_message(limits()).unwrap().unwrap().bytes[14], 1);
    assert!(p.missed_cast_stop_message(limits()).unwrap().is_none());
}

fn substate_slide(sequence: u64) -> AcceptedObjectView {
    let mut player = slide();
    let m = player.motion.as_mut().unwrap().as_mut().unwrap();
    m.cast_substate = Some(AcceptedMotionAction {
        motion: 0x4000_0039,
        sequence,
        ..m.actions.pop().unwrap()
    });
    player
}

// Armor Self I has a source substate instead of a queued action. ACE
// InterpretedMotionState.cs:127–158 encodes style, forward and speed
// with state mask 7 and zero commands. The slide has mask 127.
const ARMOR_STOP: [u8; 32] = [
    0x4c, 0xf7, 0, 0, 2, 0, 0, 0, 0, 0, 1, 0, 1, 0, 0, 0, 0, 0, 0x49, 0, 7, 0, 0, 0, 0x49, 0, 0x39,
    0, 0, 0, 0, 0x40,
];

#[test]
fn cast_substate_precedes_slide_once_and_owner_recovers_source_without_an_action() {
    for early_input in [false, true] {
        let mut counters = Sequences::new(10).unwrap();
        let mut ready = slide();
        ready
            .motion
            .as_mut()
            .unwrap()
            .as_mut()
            .unwrap()
            .actions
            .clear();
        let old =
            ObjectProjection::prepare(&source(), ready, None, &mut counters, limits()).unwrap();
        let mut input = substate_slide(1);
        if !early_input {
            let m = input.motion.as_mut().unwrap().as_mut().unwrap();
            m.autonomous = false;
            m.forward_motion = 0x4000_0039;
            m.forward_rate = 2.;
            m.sidestep_rate = 0.;
            m.turn_rate = 0.;
        }
        let first =
            ObjectProjection::prepare(&source(), input, Some(&old), &mut counters, limits())
                .unwrap();
        assert_eq!(first.updates.len(), 1);
        assert_eq!(first.updates[0].bytes, ARMOR_STOP);
        assert!(first.missed_cast_stop_message(limits()).unwrap().is_none());
        let next = ObjectProjection::prepare(
            &source(),
            substate_slide(1),
            Some(&first),
            &mut counters,
            limits(),
        )
        .unwrap();
        let mut slide_bytes = SLIDING[..44].to_vec();
        slide_bytes[20] = 127;
        assert_eq!(next.updates.len(), 1);
        assert_eq!(next.updates[0].bytes, slide_bytes);
        let mut missed = ARMOR_STOP;
        missed[10] = 2;
        assert_eq!(
            next.missed_cast_stop_message(limits())
                .unwrap()
                .unwrap()
                .bytes,
            missed
        );
        let repeated = ObjectProjection::prepare(
            &source(),
            substate_slide(1),
            Some(&next),
            &mut counters,
            limits(),
        )
        .unwrap();
        assert!(repeated.updates.is_empty());
        let second = ObjectProjection::prepare(
            &source(),
            substate_slide(2),
            Some(&repeated),
            &mut counters,
            limits(),
        )
        .unwrap();
        let mut expected = ARMOR_STOP;
        expected[10] = 3;
        expected[12] = 2;
        assert_eq!(second.updates[0].bytes, expected);
        assert_eq!(counters.current(K::Motion, 0), 1);
        assert_eq!(counters.current(K::ObjectServerControl, 0), 2);
    }
}

#[test]
fn invalid_cast_substate_cannot_claim_server_control() {
    let mut counters = Sequences::new(10).unwrap();
    for invalid in 0..5 {
        let mut player = substate_slide(1);
        let m = player.motion.as_mut().unwrap().as_mut().unwrap();
        let gesture = m.cast_substate.as_mut().unwrap();
        match invalid {
            0 => gesture.speed = f32::NAN,
            1 => gesture.speed = 0.,
            2 => gesture.domain = AcceptedMotionDomain::Physical,
            3 => gesture.motion = 0x1300_0132,
            _ => m.autonomous = false, // server motion contradicts the source
        }
        assert!(
            ObjectProjection::prepare(&source(), player, None, &mut counters, limits()).is_err()
        );
    }
    assert_eq!(counters.current(K::Motion, 0), 1);
    assert_eq!(counters.current(K::ObjectMovement, 0), 0);
    assert_eq!(counters.current(K::ObjectServerControl, 0), 0);
}
