use super::*;

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn character_logoff_refreshes_roster_and_reenters_on_the_same_udp_session() {
    use bace_wire::opcode::GameMessageOpcode as Op;

    let mut fixture = Box::pin(fixture_with_early_action(
        Vec::new(),
        0,
        false,
        false,
        false,
        None,
        None,
    ))
    .await;
    let key = fixture.key;
    let actor = fixture.binding.actor;
    let original = fixture.runtime.players.loaded(key).unwrap().clone();
    assert_eq!(original.identity.alias, actor);
    assert!(original.identity.guid.is_durable());
    let account = fixture.runtime.sessions[&key].account.name.clone();
    let start = fixture.client.messages.len();
    let request = Op::CharacterLogOff.0.to_le_bytes();
    fixture.client.send_message(&fixture.runtime, key, &request);
    fixture.client.send_message(&fixture.runtime, key, &request);
    let final_messages = |client: &client::Client| {
        client.messages[start..]
            .iter()
            .filter_map(|message| {
                let opcode = u32::from_le_bytes(message.bytes.get(..4)?.try_into().ok()?);
                let is_roster = [Op::CharacterLogOff.0, Op::CharacterList.0, Op::ServerName.0]
                    .contains(&opcode);
                let is_interrogation = opcode == Op::DDD_Interrogation.0;
                (is_roster || is_interrogation).then_some((message.queue, opcode))
            })
            .collect::<Vec<_>>()
    };
    tokio::time::timeout(
        Duration::from_secs(12),
        poll_until(&mut fixture.runtime, &mut fixture.client, |_, client| {
            final_messages(client).len() >= 3
        }),
    )
    .await
    .expect("durable character logoff must return to the roster without reconnecting");
    assert_eq!(
        final_messages(&fixture.client),
        vec![
            (9, Op::CharacterLogOff.0),
            (9, Op::CharacterList.0),
            (9, Op::ServerName.0),
        ]
    );
    assert_eq!(
        fixture
            .runtime
            .bootstrap
            .store
            .character_lease(actor.0)
            .await
            .unwrap()
            .unwrap()
            .state,
        bace_persistence::OwnershipState::Offline
    );
    assert!(!fixture.runtime.sessions[&key].disconnected);

    let reentry_start = fixture.client.messages.len();
    let mut enter = bace_wire::Writer::new();
    enter.u32(Op::CharacterEnterWorld.0);
    enter.u32(actor.0);
    enter.string16(account.as_str()).unwrap();
    fixture
        .client
        .send_message(&fixture.runtime, key, &enter.into_bytes());
    tokio::time::timeout(
        Duration::from_secs(15),
        poll_until(
            &mut fixture.runtime,
            &mut fixture.client,
            |runtime, client| {
                runtime.players.entered(actor) && client.has_entry_packets(actor.0, reentry_start)
            },
        ),
    )
    .await
    .expect("the same authenticated UDP session must accept another character selection");
    let loading = fixture.runtime.sessions[&key].loading.as_ref().unwrap();
    assert_eq!(loading.receipt.unwrap().total_logins, 2);
    assert_eq!(loading.loaded.identity, original.identity);
    assert!(fixture.client.has_create(actor.0, reentry_start));
    assert_eq!(
        loading
            .loaded
            .inventory
            .iter()
            .map(|item| item.identity)
            .collect::<Vec<_>>(),
        original
            .inventory
            .iter()
            .map(|item| item.identity)
            .collect::<Vec<_>>()
    );
    assert_eq!(final_messages(&fixture.client).len(), 3);
    fixture.shutdown().await;
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn academy_stair_lip_saved_pose_reaches_world_entry_and_durable_logout() {
    let position = bace_content::Position {
        obj_cell_id: 0x8602_01b6,
        position_x: 22.99762,
        position_y: -40.01252,
        position_z: 0.351095,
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
        Some(position.clone()),
    ))
    .await;
    assert!(fixture.runtime.players.entered(fixture.binding.actor));
    fixture.client.send_message(
        &fixture.runtime,
        fixture.key,
        &bace_wire::opcode::GameMessageOpcode::CharacterLogOff
            .0
            .to_le_bytes(),
    );
    let key = fixture.key;
    let actor = fixture.binding.actor;
    poll_until(&mut fixture.runtime, &mut fixture.client, |runtime, _| {
        runtime
            .sessions
            .get(&key)
            .is_none_or(|s| s.loading.is_none())
            && !runtime.players.entered(actor)
    })
    .await;
    let store = &fixture.runtime.bootstrap.store;
    let lease = store.character_lease(actor.0).await.unwrap().unwrap();
    assert_eq!(lease.state, bace_persistence::OwnershipState::Offline);
    let stored = store.load(actor.0).await.unwrap().unwrap();
    let saved = bace_storage_codec::PlayerSaveV6::decode_or_migrate(&stored.bytes).unwrap();
    let location = &saved
        .player
        .entity
        .state
        .properties
        .positions
        .iter()
        .find(|p| p.id == 1)
        .unwrap()
        .value;
    assert_eq!(location.obj_cell_id, position.obj_cell_id);
    assert!((location.position_z - position.position_z).abs() < 0.001);
    fixture.shutdown().await;
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn academy_practice_door_obstruction_releases_use_after_object_refresh() {
    // The straight approach from the yard reaches use range through the wall.
    academy_practice_door_use(0x8602_01b0, 24.52, -22.3, 0x0036).await;
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn academy_practice_door_opens_across_the_hall_cell_boundary() {
    // The hall position has a clear reach to the door in the adjacent cell.
    academy_practice_door_use(0x8602_01b1, 23.55, -28.55, 0).await;
}

async fn academy_practice_door_use(cell: u32, x: f32, y: f32, expected: u32) {
    use bace_wire::opcode::{GameActionType, GameEventType, GameMessageOpcode};
    let position = bace_content::Position {
        obj_cell_id: cell,
        position_x: x,
        position_y: y,
        position_z: 0.005,
        rotation_w: -std::f32::consts::FRAC_1_SQRT_2,
        rotation_x: 0.0,
        rotation_y: 0.0,
        rotation_z: std::f32::consts::FRAC_1_SQRT_2,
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
    let actor = fixture.binding.actor.0;
    let start = fixture.client.messages.len();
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
    poll_until(&mut fixture.runtime, &mut fixture.client, |_, client| {
        client.messages[start..].iter().any(|message| {
            message
                .bytes
                .starts_with(&GameMessageOpcode::SetState.0.to_le_bytes())
                && message.bytes.get(4..8) == Some(&actor.to_le_bytes())
                && message.bytes.get(8..12).is_some_and(|bytes| {
                    u32::from_le_bytes(bytes.try_into().unwrap()) & 0x4010 == 0
                })
        })
    })
    .await;

    let start = fixture.client.messages.len();
    for target in [actor, 0x7fff_ffff] {
        let mut request = bace_wire::Writer::new();
        request.u32(GameMessageOpcode::ForceObjectDescSend.0);
        request.u32(target);
        fixture.client.send_message_on_queue(
            &fixture.runtime,
            fixture.key,
            10,
            &request.into_bytes(),
        );
    }
    let use_door = bace_wire::GameActionEnvelope {
        sequence: 2,
        action: GameActionType::Use,
        payload: &0x7860_202c_u32.to_le_bytes(),
    }
    .encode(64)
    .unwrap();
    fixture
        .client
        .send_message_on_queue(&fixture.runtime, fixture.key, 3, &use_door);
    let use_reply = |client: &client::Client| {
        client.messages[start..].iter().find_map(|message| {
            let event = bace_wire::GameEventEnvelope::decode(&message.bytes, 4).ok()?;
            (event.event == GameEventType::UseDone && event.object_id == actor)
                .then(|| u32::from_le_bytes(event.payload.try_into().unwrap()))
        })
    };
    poll_until(&mut fixture.runtime, &mut fixture.client, |_, client| {
        use_reply(client).is_some()
    })
    .await;
    assert_eq!(
        use_reply(&fixture.client),
        Some(expected),
        "practice door Use result"
    );
    let appearances: Vec<_> = fixture.client.messages[start..]
        .iter()
        .filter(|message| {
            message
                .bytes
                .starts_with(&GameMessageOpcode::ObjDescEvent.0.to_le_bytes())
        })
        .collect();
    assert_eq!(appearances.len(), 1);
    assert_eq!(appearances[0].queue, 10);
    assert_eq!(
        appearances[0].bytes.get(4..8),
        Some(actor.to_le_bytes().as_slice())
    );
    fixture.shutdown().await;
}
