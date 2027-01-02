use bace_gameplay_api::{ActionContext, SessionId, locomotion::*};
use bace_session::*;
use bace_types::{AccountId, EntityId};
use bace_wire::{MovementEpochs, opcode::GameActionType};
fn binding() -> ActionContext {
    ActionContext {
        actor: EntityId(9),
        account: AccountId(8),
        session: SessionId(7),
        sequence: 0,
    }
}
#[test]
fn manual_heading_is_the_signed_yaw_and_ignores_origin() {
    let h = std::f32::consts::FRAC_1_SQRT_2;
    let mut position = bace_wire::WirePosition {
        cell: 0x1234_0100,
        origin: [1000., -1000., 50.],
        rotation: [h, 0., 0., -h],
    };
    let heading = |position| {
        LocomotionObservations::Position {
            position,
            contact: true,
        }
        .manual_heading()
    };
    assert_eq!(heading(position), Some(-std::f32::consts::FRAC_PI_2));
    position.rotation = [-h, 0., 0., h];
    assert_eq!(heading(position), Some(-std::f32::consts::FRAC_PI_2));
    position.rotation = [0.; 4];
    assert_eq!(heading(position), None);
    position.rotation[0] = f32::NAN;
    assert_eq!(heading(position), None);
}
#[test]
fn pinned_gdle_movement_stamps_admit_valid_controls_and_reject_stale_teleports() {
    // Golden decisions from pinned GDLE ClientEvents.cpp MoveToState at
    // 3905-3940, AutonomousPosition at 4125-4167, and MathLib.cpp 365-372.
    let current = MovementEpochs {
        instance: 10,
        server_control: 20,
        teleport: 30,
        force_position: 40,
    };
    let mut client = MovementEpochs {
        instance: 99,
        server_control: 99,
        ..current
    };
    assert!(movement_epochs_compatible(
        GameActionType::MoveToState,
        client,
        current
    ));
    assert!(!movement_epochs_compatible(
        GameActionType::AutonomousPosition,
        client,
        current
    ));
    client.instance = current.instance;
    assert!(movement_epochs_compatible(
        GameActionType::AutonomousPosition,
        client,
        current
    ));
    client.teleport = 29;
    assert!(!movement_epochs_compatible(
        GameActionType::MoveToState,
        client,
        current
    ));
    client.teleport = 31;
    assert!(movement_epochs_compatible(
        GameActionType::MoveToState,
        client,
        current
    ));
    client.teleport = 30;
    client.force_position = 39;
    assert!(!movement_epochs_compatible(
        GameActionType::AutonomousPosition,
        client,
        current
    ));
    client.force_position = 41;
    assert!(movement_epochs_compatible(
        GameActionType::AutonomousPosition,
        client,
        current
    ));
    // GDLE compares 16-bit stamps with wrap-around, so ffff is older than 0.
    client.teleport = u16::MAX;
    let wrapped = MovementEpochs {
        teleport: 0,
        ..current
    };
    assert!(!movement_epochs_compatible(
        GameActionType::MoveToState,
        client,
        wrapped
    ));
    client.teleport = 0;
    let wrapped = MovementEpochs {
        teleport: u16::MAX,
        ..current
    };
    assert!(movement_epochs_compatible(
        GameActionType::MoveToState,
        client,
        wrapped
    ));
    // Jump's stronger admitted boundary is unchanged by this movement policy.
    assert!(!movement_epochs_compatible(
        GameActionType::Jump,
        client,
        wrapped
    ));
}
fn hex(text: &str) -> Vec<u8> {
    text.as_bytes()
        .chunks_exact(2)
        .map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap())
        .collect()
}
#[test]
fn original_csharp_wire_prefixes_bind_actor_and_keep_observations_separate() {
    for line in include_str!("fixtures/locomotion.csv")
        .lines()
        .filter(|l| !l.trim_start().starts_with('#'))
    {
        let (kind, bytes) = line.split_once(',').unwrap();
        let bytes = hex(bytes);
        let output =
            decode_locomotion(SessionState::WorldConnected, binding(), &bytes, 512).unwrap();
        assert_eq!(output.context.actor, EntityId(9));
        assert_eq!(output.context.sequence, 42);
        assert_eq!(output.epochs.unwrap().teleport, 0x5566);
        assert!(movement_epochs_match(
            output.epochs.unwrap(),
            output.epochs.unwrap()
        ));
        let mut wrong = output.epochs.unwrap();
        wrong.instance = 0;
        assert!(!movement_epochs_match(output.epochs.unwrap(), wrong));
        match kind {
            "jumps" => {
                assert_eq!(output.request, LocomotionRequest::Jump { extent: 0.75 });
                assert!(matches!(
                    output.observations,
                    LocomotionObservations::Jump {
                        object: 0x50000002,
                        spell: 123,
                        ..
                    }
                ));
            }
            "autonomous" => assert_eq!(output.request, LocomotionRequest::ObservePosition),
            "raw" => assert_eq!(
                output.request,
                LocomotionRequest::State(RawLocomotionState {
                    standing_long_jump: true,
                    style: 0x8000003d,
                    current_hold: 1,
                    forward: (0x41000003, 0, 1.),
                    sidestep: (0, 0, 1.),
                    turn: (0, 0, 1.)
                })
            ),
            _ => panic!(),
        }
        assert_eq!(
            decode_locomotion(SessionState::AuthConnected, binding(), &bytes, 512),
            Err(DispatchError::WrongState)
        );
        for n in 0..bytes.len() {
            assert!(
                decode_locomotion(SessionState::WorldConnected, binding(), &bytes[..n], 512)
                    .is_err()
            );
        }
        let mut extra = bytes;
        extra.push(0xa5);
        assert!(decode_locomotion(SessionState::WorldConnected, binding(), &extra, 512).is_err());
    }
}
#[test]
fn nonfinite_reported_velocity_or_extent_is_rejected_before_a_command_exists() {
    let line = include_str!("fixtures/locomotion.csv")
        .lines()
        .find(|l| l.starts_with("jumps,"))
        .unwrap();
    let original = hex(line.split_once(',').unwrap().1);
    for offset in [12, 16, 20, 24] {
        let mut bytes = original.clone();
        bytes[offset..offset + 4].copy_from_slice(&f32::NAN.to_bits().to_le_bytes());
        assert!(decode_locomotion(SessionState::WorldConnected, binding(), &bytes, 512).is_err());
    }
}
#[test]
fn source_position_jump_and_non_autonomous_extent_route_without_inventing_epochs() {
    for line in include_str!("../../bace-wire/tests/fixtures/physical_jump.csv")
        .lines()
        .filter(|l| !l.starts_with('#'))
    {
        let row: Vec<_> = line.split(',').collect();
        let raw = hex(row[3]);
        let mut packet = 0xf7b1u32.to_le_bytes().to_vec();
        if row[0] == "position" {
            packet.extend(42u32.to_le_bytes());
            packet.extend(0xf61bu32.to_le_bytes());
            packet.extend(raw);
        } else {
            packet.extend(raw);
        }
        let output =
            decode_locomotion(SessionState::WorldConnected, binding(), &packet, 128).unwrap();
        assert_eq!(
            output.request,
            LocomotionRequest::Jump {
                extent: row[2].parse().unwrap()
            }
        );
        assert_eq!(output.context.actor, EntityId(9));
        if row[0] == "position" {
            assert_eq!(output.epochs.unwrap().teleport, 0x5566);
            assert!(
                matches!(output.observations,LocomotionObservations::JumpPosition{position,..} if position.cell==0x12340100)
            );
        } else {
            assert!(output.epochs.is_none());
            assert_eq!(
                output.observations,
                LocomotionObservations::NonAutonomousJump
            );
        }
    }
}

#[test]
fn standing_charge_and_contact_bits_are_independent() {
    // Extend the ACE C# prefix with the raw SidestepCommand field.
    let source = include_str!("fixtures/locomotion.csv")
        .lines()
        .find_map(|l| l.strip_prefix("raw,"))
        .unwrap();
    let mut bytes = hex(source);
    bytes[12] = 0x20;
    bytes.splice(16..16, 0x6500_000fu32.to_le_bytes());
    let flags = bytes.len() - 4;
    for bits in 0..4 {
        bytes[flags] = bits;
        let output =
            decode_locomotion(SessionState::WorldConnected, binding(), &bytes, 512).unwrap();
        let LocomotionRequest::State(raw) = output.request else {
            panic!()
        };
        assert_eq!(raw.standing_long_jump, bits & 2 != 0);
        assert_eq!(raw.sidestep, (0x6500_000f, 0, 1.));
        let LocomotionObservations::State { contact, .. } = output.observations else {
            panic!()
        };
        assert_eq!(contact, bits & 1 != 0);
    }
}
