use super::*;
use bace_storage_codec::{PackKey, PackLookup, PackRecord};
use bace_wire::{
    GameActionEnvelope, GameEventEnvelope,
    opcode::{GameActionType, GameEventType, GameMessageOpcode},
};

#[tokio::test]
#[ignore = "requires approved retail DATs and accepted world pack"]
async fn authored_prison_lever_opens_its_linked_door_over_udp() {
    exercise(
        0x7015_7009,
        0x7015_700a,
        0x0157_010e,
        [20.55, -53.15, -5.995],
    )
    .await;
}

#[tokio::test]
#[ignore = "requires approved retail DATs and accepted world pack"]
async fn authored_dungeon_button_opens_its_linked_door_over_udp() {
    exercise(0x701f_3031, 0x701f_3030, 0x01f3_01aa, [100.9, -60.5, 0.005]).await;
}

async fn exercise(switch: u32, door: u32, cell: u32, position: [f32; 3]) {
    let mut fixture = Box::pin(fixture_with_early_action(
        vec![isolated_region(switch, door, cell)],
        0,
        false,
        false,
        false,
        None,
        Some(bace_content::Position {
            obj_cell_id: cell,
            position_x: position[0],
            position_y: position[1],
            position_z: position[2],
            rotation_w: 1.,
            rotation_x: 0.,
            rotation_y: 0.,
            rotation_z: 0.,
        }),
    ))
    .await;
    let actor = fixture.binding.actor.0;
    let send = |fixture: &mut EnteredFixture, sequence, action, payload: &[u8]| {
        let bytes = GameActionEnvelope {
            sequence,
            action,
            payload,
        }
        .encode(64)
        .unwrap();
        fixture
            .client
            .send_message_on_queue(&fixture.runtime, fixture.key, 3, &bytes);
    };
    send(&mut fixture, 1, GameActionType::LoginComplete, &[]);
    tokio::time::timeout(
        Duration::from_secs(20),
        poll_until(
            &mut fixture.runtime,
            &mut fixture.client,
            |runtime, client| {
                runtime.world.as_ref().is_some_and(|world| {
                    world
                        .regions
                        .prepared_region((cell >> 16) as u16)
                        .is_some_and(|region| {
                            region.door_switches.get(&EntityId(switch)) == Some(&EntityId(door))
                        })
                }) && client.has_create(switch, 0)
                    && client.has_create(door, 0)
                    && client.messages.iter().any(|msg| {
                        msg.bytes
                            .starts_with(&GameMessageOpcode::SetState.0.to_le_bytes())
                            && msg.bytes.get(4..8) == Some(&actor.to_le_bytes())
                            && msg.bytes.get(8..12).is_some_and(|bytes| {
                                u32::from_le_bytes(bytes.try_into().unwrap()) & 0x4010 == 0
                            })
                    })
            },
        ),
    )
    .await
    .expect("both authored objects and the player must be ready before Use");
    let start = fixture.client.messages.len();
    send(&mut fixture, 2, GameActionType::Use, &switch.to_le_bytes());
    let use_replies = |client: &client::Client| {
        client.messages[start..]
            .iter()
            .filter_map(|message| {
                let event = GameEventEnvelope::decode(&message.bytes, 4).ok()?;
                (event.event == GameEventType::UseDone && event.object_id == actor).then(|| {
                    (
                        message.queue,
                        u32::from_le_bytes(event.payload.try_into().unwrap()),
                    )
                })
            })
            .collect::<Vec<_>>()
    };
    let door_motion = |client: &client::Client| {
        client.messages[start..].iter().any(|message| {
            message.queue == 10
                && message
                    .bytes
                    .starts_with(&GameMessageOpcode::Motion.0.to_le_bytes())
                && message.bytes.get(4..8) == Some(&door.to_le_bytes())
        })
    };
    tokio::time::timeout(
        Duration::from_secs(20),
        poll_until(
            &mut fixture.runtime,
            &mut fixture.client,
            |runtime, client| {
                door_motion(client)
                    && client.messages[start..].iter().any(|m| {
                        m.queue == 10
                            && m.bytes
                                .starts_with(&GameMessageOpcode::SetState.0.to_le_bytes())
                            && m.bytes.get(4..8) == Some(&door.to_le_bytes())
                            && m.bytes.get(8).is_some_and(|b| b & 4 != 0)
                    })
                    && !use_replies(client).is_empty()
                    && runtime.doors.accepted_physics.is_some_and(|(id, state)| {
                        id == EntityId(door) && state.ethereal && !state.retry_solidity
                    })
            },
        ),
    )
    .await
    .expect("authored switch Use should publish its target's motion and collision hook");
    let settled = std::time::Instant::now() + Duration::from_millis(250);
    poll_until(&mut fixture.runtime, &mut fixture.client, |_, _| {
        std::time::Instant::now() >= settled
    })
    .await;
    assert_eq!(use_replies(&fixture.client), [(9, 0)]);
    fixture.shutdown().await;
}

fn isolated_region(switch: u32, door: u32, cell: u32) -> PackRecord {
    let path = PathBuf::from(
        std::env::var_os("BACE_WORLD_MANIFEST")
            .or_else(|| std::env::var_os("BACE_CREATION_PACK_MANIFEST"))
            .expect("accepted native pack"),
    );
    let manifest = bace_storage_codec::load_manifest(&path, Default::default()).unwrap();
    let generation = manifest
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    let landblock = (cell >> 16) as u16;
    let key = PackKey {
        namespace: 2,
        id: u64::from(landblock),
    };
    let PackLookup::Record(record) = generation.lookup(key).unwrap() else {
        panic!("missing accepted landblock {landblock:#06x}");
    };
    // Restrict the private fixture index to the exact authored placements.
    // Their world rows, source link and DAT geometry come from the accepted
    // inputs. Unrelated encounters and generators are outside this replay.
    let mut index = bace_content_tools::decode_landblock_index(record.bytes()).unwrap();
    assert_eq!(index.landblock, landblock);
    index.instance_ids.retain(|id| *id == switch || *id == door);
    assert_eq!(index.instance_ids.len(), 2);
    index.encounter_ids.clear();
    PackRecord {
        key,
        schema: 1,
        value: Some(bace_content_tools::compile_landblock_index(&index).unwrap()),
    }
}
