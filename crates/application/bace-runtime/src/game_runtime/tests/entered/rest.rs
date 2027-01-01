//! Authenticated raw MoveToState against the accepted retail motion table.
//! Only the offline fixture sets starting pools, heartbeat rates and Int237.
use super::*;
use bace_replication::SequenceKind as K;
use bace_wire::{
    GameActionEnvelope, WirePosition, Writer,
    opcode::{GameActionType, GameMessageOpcode},
};

fn wounded(saved: &mut bace_storage_codec::PlayerSaveV6) {
    let props = &mut saved.player.entity.state.properties;
    for row in &mut props.secondary_attributes {
        if matches!(row.id, 1 | 3 | 5) {
            row.value.current_level = 1;
        }
    }
    for (id, rate) in [(1, 3.), (3, 0.5), (4, 1.), (5, 1.)] {
        crate::game_inventory::set(&mut props.floats, id, rate);
    }
    crate::game_inventory::set(&mut props.ints, 237, 1);
}

async fn pose(f: &mut EnteredFixture, sequence: u32, command: u32) {
    let actor = f.binding.actor;
    let view = f
        .runtime
        .visibility
        .service
        .test_accepted_view(actor)
        .unwrap();
    let (sin, cos) = (view.heading_radians * 0.5).sin_cos();
    let mut payload = Writer::new();
    payload.u32(4);
    payload.u32(command);
    WirePosition {
        cell: view.cell,
        origin: view.position,
        rotation: [cos, 0., 0., sin],
    }
    .write(&mut payload);
    let replica = f.runtime.players.replication(actor).unwrap();
    let force = replica.properties.current(K::ObjectForcePosition, 0);
    for kind in [
        K::ObjectInstance,
        K::ObjectServerControl,
        K::ObjectTeleport,
        K::ObjectForcePosition,
    ] {
        payload.u16(replica.properties.current(kind, 0));
    }
    payload.bytes(&[1, 0, 0, 0]);
    let action = GameActionEnvelope {
        sequence,
        action: GameActionType::MoveToState,
        payload: &payload.into_bytes(),
    }
    .encode(1024)
    .unwrap();
    f.client
        .send_message_on_queue(&f.runtime, f.key, 3, &action);
    tokio::time::timeout(
        std::time::Duration::from_secs(15),
        poll_until(&mut f.runtime, &mut f.client, |runtime, _| {
            runtime
                .visibility
                .service
                .test_accepted_view(actor)
                .is_some_and(|view| {
                    view.motion
                        .as_ref()
                        .ok()
                        .and_then(Option::as_ref)
                        .is_some_and(|m| m.forward_motion == command)
                })
        }),
    )
    .await
    .unwrap_or_else(|_| panic!("rest command {command:#x} did not reach accepted visibility"));
    assert_eq!(
        f.runtime
            .players
            .replication(actor)
            .unwrap()
            .properties
            .current(K::ObjectForcePosition, 0),
        force
    );
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn resting_poses_and_sleeping_augmentation_reach_the_udp_player() {
    let mut f = Box::pin(fixture_with_region_preload(
        Vec::new(),
        0,
        false,
        false,
        false,
        None,
        None,
        4,
        None,
        Some(wounded),
    ))
    .await;
    let actor = f.binding.actor;
    poll_until(&mut f.runtime, &mut f.client, |runtime, _| {
        runtime
            .visibility
            .service
            .test_accepted_view(actor)
            .is_some_and(|v| v.grounded && !v.held)
    })
    .await;
    let start = f.client.messages.len();
    pose(&mut f, 1, 0x4100_0014).await;
    // Creature_Vitals.VitalHeartBeat. Sleeping triples health and stamina,
    // then FasterRegen rank one doubles all three pools, including mana.
    tokio::time::timeout(
        std::time::Duration::from_secs(15),
        poll_until(&mut f.runtime, &mut f.client, |_, client| {
            let mut seen = [1; 3];
            for message in &client.messages[start..] {
                let bytes = &message.bytes;
                if bytes.len() != 13
                    || bytes[..4]
                        != GameMessageOpcode::PrivateUpdateAttribute2ndLevel
                            .0
                            .to_le_bytes()
                {
                    continue;
                }
                let id = u32::from_le_bytes(bytes[5..9].try_into().unwrap());
                if matches!(id, 2 | 4 | 6) {
                    seen[(id / 2 - 1) as usize] =
                        u32::from_le_bytes(bytes[9..13].try_into().unwrap());
                }
            }
            seen[0] >= 4 && seen[1] >= 7 && seen[2] >= 3
        }),
    )
    .await
    .expect("three private vital updates after sleeping");
    for (i, command) in [
        0x4100_0012,
        0x4100_0013,
        0x4300_00f7,
        0x4300_013d,
        0x4300_013e,
        0x4300_013f,
    ]
    .into_iter()
    .enumerate()
    {
        pose(&mut f, i as u32 + 2, command).await;
    }
    f.shutdown().await;
}
