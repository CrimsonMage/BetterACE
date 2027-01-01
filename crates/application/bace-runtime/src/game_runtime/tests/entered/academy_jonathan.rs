use super::*;
#[path = "academy_jonathan/barber.rs"]
mod barber;
#[path = "academy_jonathan/handin_bag.rs"]
mod handin_bag;
use bace_wire::opcode::{GameActionType, GameMessageOpcode};

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn academy_jonathan_is_created_from_the_live_linked_generator() {
    let position = bace_content::Position {
        obj_cell_id: 0x8602_01b0,
        position_x: 21.77,
        position_y: -21.74,
        position_z: 0.005,
        rotation_w: 1.0,
        rotation_x: 0.0,
        rotation_y: 0.0,
        rotation_z: 0.0,
    };
    let mut fixture = Box::pin(fixture_with_early_action(
        Vec::new(),
        0,
        false,
        false,
        false,
        None,
        Some(position),
    ))
    .await;
    let ready = bace_wire::GameActionEnvelope {
        sequence: 1,
        action: GameActionType::LoginComplete,
        payload: &[],
    }
    .encode(64)
    .unwrap();
    fixture
        .client
        .send_message_on_queue(&fixture.runtime, fixture.key, 3, &ready);
    tokio::time::timeout(
        Duration::from_secs(45),
        poll_until(
            &mut fixture.runtime,
            &mut fixture.client,
            |runtime, client| {
                client.messages.iter().any(|message| {
                    if message.queue != 10
                        || !message
                            .bytes
                            .starts_with(&GameMessageOpcode::ObjectCreate.0.to_le_bytes())
                    {
                        return false;
                    }
                    let Some(bytes) = message.bytes.get(4..8) else {
                        return false;
                    };
                    let id = EntityId(u32::from_le_bytes(bytes.try_into().unwrap()));
                    message.bytes.windows(8).any(|name| name == b"Jonathan")
                        && runtime
                            .npc
                            .appraisal_source(id)
                            .is_some_and(|source| source.weenie_id == 29324)
                })
            },
        ),
    )
    .await
    .expect("Jonathan must spawn and become visible from the native Academy link");
    fixture.shutdown().await;
}

#[tokio::test]
#[ignore = "requires approved retail DATs and accepted world pack"]
async fn academy_exit_destination_admits_its_doors_and_guards() {
    use bace_storage_codec::{PackKey, PackLimits, PackLookup, load_manifest};
    let path = PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let generation = load_manifest(&path, PackLimits::default())
        .unwrap()
        .open(path.parent().unwrap(), PackLimits::default())
        .unwrap();
    let PackLookup::Record(record) = generation
        .lookup(PackKey {
            namespace: 1,
            id: 29324,
        })
        .unwrap()
    else {
        panic!("authored Academy Jonathan missing");
    };
    let jonathan: bace_content::WeenieV1 = bace_content_tools::decode(record.bytes()).unwrap();
    let exit = jonathan
        .properties
        .emotes
        .iter()
        .flat_map(|emote| emote.actions.iter())
        .find(|action| action.r#type == 63 && action.obj_cell_id == Some(0xa9b4_0019))
        .expect("Jonathan's authored sanctuary position");
    let destination = bace_content::Position {
        obj_cell_id: exit.obj_cell_id.unwrap(),
        position_x: exit.origin_x.unwrap(),
        position_y: exit.origin_y.unwrap(),
        // A landed unit-scale player shares the portal path's 5 mm clearance.
        position_z: exit.origin_z.unwrap() + 0.005,
        rotation_w: exit.angles_w.unwrap(),
        rotation_x: exit.angles_x.unwrap(),
        rotation_y: exit.angles_y.unwrap(),
        rotation_z: exit.angles_z.unwrap(),
    };
    let mut fixture = Box::pin(fixture_with_early_action(
        Vec::new(),
        0,
        false,
        false,
        false,
        None,
        Some(destination),
    ))
    .await;
    tokio::time::timeout(
        Duration::from_secs(15),
        poll_until(&mut fixture.runtime, &mut fixture.client, |runtime, _| {
            runtime.world.as_ref().is_some_and(|world| {
                world.regions.prepared_region(0xa9b4).is_some()
                    && world.regions.is_active_door(EntityId(0x7a9b_4000))
                    && world.regions.is_active_door(EntityId(0x7a9b_4003))
            }) && [EntityId(0x7a9b_46af), EntityId(0x7a9b_46b0)]
                .into_iter()
                .all(|guard| {
                    runtime
                        .npc
                        .appraisal_source(guard)
                        .is_some_and(|source| source.weenie_id == 37518)
                })
        }),
    )
    .await
    .expect("Academy exit landblock must admit its authored doors and guards");
    fixture.shutdown().await;
}

#[tokio::test]
#[ignore = "requires approved retail DATs and accepted world pack"]
async fn academy_jonathan_exit_awards_authored_experience_and_logs_off() {
    let mut fixture = Box::pin(fixture_with_early_action(
        Vec::new(),
        0,
        false,
        false,
        false,
        None,
        Some(bace_content::Position {
            obj_cell_id: 0x8602_01b0,
            position_x: 20.881,
            position_y: -20.637,
            position_z: 0.005,
            rotation_w: 1.0,
            rotation_x: 0.0,
            rotation_y: 0.0,
            rotation_z: 0.0,
        }),
    ))
    .await;
    let key = fixture.key;
    let actor = fixture.binding.actor.0;
    send_action(&mut fixture, 1, GameActionType::LoginComplete, &[]);
    poll_until(
        &mut fixture.runtime,
        &mut fixture.client,
        |runtime, client| visible_npc(runtime, client, 29324).is_some(),
    )
    .await;
    let jonathan = visible_npc(&fixture.runtime, &fixture.client, 29324).unwrap();
    send_action(
        &mut fixture,
        2,
        GameActionType::Use,
        &jonathan.to_le_bytes(),
    );
    poll_until(&mut fixture.runtime, &mut fixture.client, |runtime, _| {
        academy_exit_token(runtime, actor).is_some()
    })
    .await;
    let token = academy_exit_token(&fixture.runtime, actor).unwrap();
    let mut give = bace_wire::Writer::new();
    give.u32(jonathan);
    give.u32(token);
    give.u32(1);
    let start = fixture.client.messages.len();
    send_action(
        &mut fixture,
        3,
        GameActionType::GiveObjectRequest,
        &give.into_bytes(),
    );
    poll_until(&mut fixture.runtime, &mut fixture.client, |_, client| {
        client.messages[start..].iter().any(|message| {
            message
                .bytes
                .starts_with(&GameMessageOpcode::PlayerTeleport.0.to_le_bytes())
        })
    })
    .await;
    send_action(&mut fixture, 4, GameActionType::LoginComplete, &[]);
    poll_until(&mut fixture.runtime, &mut fixture.client, |runtime, _| {
        runtime
            .saves()
            .baseline(actor)
            .is_some_and(|(saved, _, _)| {
                saved
                    .player
                    .entity
                    .state
                    .properties
                    .int64s
                    .iter()
                    .any(|property| property.id == 1 && property.value == 11000)
            })
    })
    .await;
    assert!(academy_exit_token(&fixture.runtime, actor).is_none());

    // Give ordinary playtime/position capture a full cadence after the award.
    let awarded_at = std::time::Instant::now();
    poll_until(&mut fixture.runtime, &mut fixture.client, |_, _| {
        awarded_at.elapsed() >= Duration::from_secs(6)
    })
    .await;
    fixture.client.send_message_on_queue(
        &fixture.runtime,
        key,
        9,
        &GameMessageOpcode::CharacterLogOff.0.to_le_bytes(),
    );
    tokio::time::timeout(
        Duration::from_secs(30),
        poll_until(&mut fixture.runtime, &mut fixture.client, |runtime, _| {
            runtime
                .sessions
                .get(&key)
                .is_some_and(|session| session.loading.is_none())
        }),
    )
    .await
    .unwrap_or_else(|_| panic!("{}", fixture.runtime.logout_probe(key)));
    let lease = fixture
        .runtime
        .bootstrap
        .store
        .character_lease(actor)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(lease.state, bace_persistence::OwnershipState::Offline);
    fixture.shutdown().await;
}

#[tokio::test]
#[ignore = "requires approved retail DATs and accepted world pack"]
async fn holtburg_alcott_use_releases_the_player_for_logoff() {
    let (mut fixture, alcott) = Box::pin(alcott_gear_fixture()).await;
    let key = fixture.key;
    let actor = fixture.binding.actor.0;
    send_action(&mut fixture, 2, GameActionType::Use, &alcott.to_le_bytes());
    let used_at = std::time::Instant::now();
    poll_until(&mut fixture.runtime, &mut fixture.client, |_, _| {
        used_at.elapsed() >= Duration::from_secs(10)
    })
    .await;
    fixture.client.send_message_on_queue(
        &fixture.runtime,
        key,
        9,
        &GameMessageOpcode::CharacterLogOff.0.to_le_bytes(),
    );
    tokio::time::timeout(
        Duration::from_secs(30),
        poll_until(&mut fixture.runtime, &mut fixture.client, |runtime, _| {
            runtime
                .sessions
                .get(&key)
                .is_some_and(|session| session.loading.is_none())
        }),
    )
    .await
    .unwrap_or_else(|_| panic!("{}", fixture.runtime.logout_probe(key)));
    let lease = fixture
        .runtime
        .bootstrap
        .store
        .character_lease(actor)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(lease.state, bace_persistence::OwnershipState::Offline);
    let stored = fixture
        .runtime
        .bootstrap
        .store
        .load(actor)
        .await
        .unwrap()
        .unwrap();
    let saved = bace_storage_codec::PlayerSaveV6::decode_or_migrate(&stored.bytes).unwrap();
    assert!(saved.contracts.iter().any(|contract| contract.id == 185));
    assert!(
        saved
            .player
            .entity
            .state
            .properties
            .int64s
            .iter()
            .any(|property| { property.id == 1 && property.value == 7000 })
    );
    fixture.shutdown().await;
}

#[tokio::test]
#[ignore = "requires approved retail DATs and accepted world pack"]
async fn holtburg_fresh_world_owner_rebuilds_alcotts_worn_equipment() {
    let (fresh, _) = Box::pin(alcott_gear_fixture()).await;
    fresh.shutdown().await;
}

async fn alcott_gear_fixture() -> (EnteredFixture, u32) {
    alcott_fixture_with_records(Vec::new()).await
}

async fn alcott_fixture_with_records(
    records: Vec<bace_storage_codec::PackRecord>,
) -> (EnteredFixture, u32) {
    alcott_with_funds(records, None).await
}
async fn alcott_with_funds(
    records: Vec<bace_storage_codec::PackRecord>,
    currency: Option<u32>,
) -> (EnteredFixture, u32) {
    let position = bace_content::Position {
        obj_cell_id: 0xa9b4_0019,
        position_x: 84.438,
        position_y: 9.866,
        position_z: 94.005,
        rotation_w: 0.9969,
        rotation_x: 0.0,
        rotation_y: 0.0,
        rotation_z: -0.0785,
    };
    let mut fixture = Box::pin(fixture_with_early_action(
        records,
        0,
        false,
        false,
        false,
        currency,
        Some(position),
    ))
    .await;
    send_action(&mut fixture, 1, GameActionType::LoginComplete, &[]);
    poll_until(
        &mut fixture.runtime,
        &mut fixture.client,
        |runtime, client| {
            visible_npc(runtime, client, 44895)
                .and_then(|source| alcott_worn_items(runtime, source))
                .is_some_and(|items| !items.is_empty())
        },
    )
    .await;
    let alcott = visible_npc(&fixture.runtime, &fixture.client, 44895).unwrap();
    let items = alcott_worn_items(&fixture.runtime, alcott).unwrap();
    assert_eq!(items, vec![(72, 0), (82, 0), (107, 0), (127, 0), (130, 0)]);
    (fixture, alcott)
}

fn alcott_worn_items(runtime: &GameRuntime, source: u32) -> Option<Vec<(u32, i64)>> {
    let mut items: Vec<_> = runtime
        .world
        .as_ref()?
        .regions
        .container_children(EntityId(source))
        .ok()?
        .into_iter()
        .filter(|item| {
            matches!(
                item.item.placement,
                Some(bace_storage_codec::ItemPlacementV2::Contained { equipped, .. }) if equipped != 0
            )
        })
        .map(|item| (item.item.entity.state.weenie_id, item.item.persisted_version))
        .collect();
    items.sort_unstable();
    Some(items)
}

fn send_action(
    fixture: &mut EnteredFixture,
    sequence: u32,
    action: GameActionType,
    payload: &[u8],
) {
    let request = bace_wire::GameActionEnvelope {
        sequence,
        action,
        payload,
    }
    .encode(64)
    .unwrap();
    fixture
        .client
        .send_message_on_queue(&fixture.runtime, fixture.key, 3, &request);
}

fn visible_npc(runtime: &GameRuntime, client: &client::Client, wcid: u32) -> Option<u32> {
    client.messages.iter().find_map(|message| {
        if message.queue != 10
            || !message
                .bytes
                .starts_with(&GameMessageOpcode::ObjectCreate.0.to_le_bytes())
        {
            return None;
        }
        let id = u32::from_le_bytes(message.bytes.get(4..8)?.try_into().ok()?);
        runtime
            .npc
            .appraisal_source(EntityId(id))
            .is_some_and(|source| source.weenie_id == wcid)
            .then_some(id)
    })
}

fn academy_exit_token(runtime: &GameRuntime, actor: u32) -> Option<u32> {
    runtime
        .saves()
        .inventory_baselines(actor)
        .iter()
        .find(|item| item.entity.state.weenie_id == 29335)
        .map(|item| item.entity.object_id)
}

#[tokio::test]
#[ignore = "requires approved retail DATs and accepted world pack"]
async fn holtburg_alcott_contract_is_private_and_abandon_preserves_the_quest() {
    use bace_wire::{GameEventEnvelope, opcode::GameEventType};
    let (mut fixture, alcott) = Box::pin(alcott_gear_fixture()).await;
    let key = fixture.key;
    let actor = fixture.binding.actor.0;
    let tracked = |client: &client::Client, delete: u8| {
        client.messages.iter().any(|message|{
            let Ok(event)=GameEventEnvelope::decode(&message.bytes,128) else {return false;};
            message.queue==9 && event.object_id==actor && event.event==GameEventType::SendClientContractTracker
                // DAT 185 tracks LifestoneFound1111. Alcott stamps it before AddContract.
                && event.payload==[0,0,0,0,185,0,0,0,2,0,0,0,
                    0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,delete,0,0,0,0,0,0,0]
        })
    };
    send_action(&mut fixture, 2, GameActionType::Use, &alcott.to_le_bytes());
    tokio::time::timeout(
        Duration::from_secs(45),
        poll_until(
            &mut fixture.runtime,
            &mut fixture.client,
            |runtime, client| {
                tracked(client, 0)
                    && runtime
                        .saves()
                        .baseline(actor)
                        .is_some_and(|(saved, _, _)| {
                            saved.contracts.iter().any(|row| row.id == 185)
                                && saved
                                    .player
                                    .quests
                                    .iter()
                                    .any(|q| q.name.eq_ignore_ascii_case("ToTheBarkeep"))
                        })
            },
        ),
    )
    .await
    .expect("Alcott did not grant the authored tracker");
    send_action(
        &mut fixture,
        3,
        GameActionType::AbandonContract,
        &185u32.to_le_bytes(),
    );
    tokio::time::timeout(
        Duration::from_secs(15),
        poll_until(&mut fixture.runtime, &mut fixture.client, |_, client| {
            tracked(client, 1)
        }),
    )
    .await
    .expect("no delete tracker after abandonment");
    fixture.client.send_message_on_queue(
        &fixture.runtime,
        key,
        9,
        &GameMessageOpcode::CharacterLogOff.0.to_le_bytes(),
    );
    tokio::time::timeout(
        Duration::from_secs(30),
        poll_until(&mut fixture.runtime, &mut fixture.client, |runtime, _| {
            runtime
                .sessions
                .get(&key)
                .is_some_and(|s| s.loading.is_none())
        }),
    )
    .await
    .unwrap();
    let stored = fixture
        .runtime
        .bootstrap
        .store
        .load(actor)
        .await
        .unwrap()
        .unwrap();
    let saved = bace_storage_codec::PlayerSaveV6::decode_or_migrate(&stored.bytes).unwrap();
    assert!(saved.contracts.iter().all(|row| row.id != 185));
    for flag in ["LifestoneFound1111", "ToTheBarkeep"] {
        assert!(
            saved
                .player
                .quests
                .iter()
                .any(|q| q.name.eq_ignore_ascii_case(flag) && q.completions == 1)
        );
    }
    fixture.shutdown().await;
}

#[path = "academy_jonathan/treasure.rs"]
mod treasure;
