use super::*;
use bace_wire::opcode::{GameActionType, GameMessageOpcode as Message};

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn shortcut_and_layout_survive_routine_save_and_reentry() {
    let mut fixture = Box::pin(fixture()).await;
    let actor = fixture.binding.actor.0;
    let key = fixture.key;
    let store = fixture.runtime.bootstrap.store.clone();
    let item = fixture.runtime.sessions[&key]
        .loading
        .as_ref()
        .unwrap()
        .loaded
        .inventory
        .first()
        .expect("starter item")
        .entity
        .object_id;
    assert!(fixture.client.has_create(item, 0));
    let metadata = &fixture.runtime.sessions[&key]
        .loading
        .as_ref()
        .unwrap()
        .loaded
        .player
        .player
        .metadata;
    let changed_options = metadata.options1 ^ 2;
    let options2 = metadata.options2;
    let before_login_complete = layout_upload(1, changed_options, options2, &[1, 2, 3, 4], false);
    fixture
        .client
        .send_message_on_queue(&fixture.runtime, key, 3, &before_login_complete);
    let ready = bace_wire::GameActionEnvelope {
        sequence: 2,
        action: GameActionType::LoginComplete,
        payload: &[],
    }
    .encode(64)
    .unwrap();
    fixture
        .client
        .send_message_on_queue(&fixture.runtime, key, 3, &ready);

    let slot = 2u32;
    let mut shortcut = Vec::with_capacity(12);
    shortcut.extend_from_slice(&slot.to_le_bytes());
    shortcut.extend_from_slice(&item.to_le_bytes());
    shortcut.extend_from_slice(&0u32.to_le_bytes()); // spell ID and layer
    let add = bace_wire::GameActionEnvelope {
        sequence: 3,
        action: GameActionType::AddShortCut,
        payload: &shortcut,
    }
    .encode(1024)
    .unwrap();
    fixture
        .client
        .send_message_on_queue(&fixture.runtime, key, 3, &add);

    // Let the five-second routine lane write the character without a logout.
    poll_until(&mut fixture.runtime, &mut fixture.client, |runtime, _| {
        runtime
            .online_saves
            .baseline(actor)
            .is_some_and(|(saved, _, _)| {
                saved.ui.shortcuts.iter().any(|s| {
                    s.index == slot && s.object_id == item && s.spell_id == 0 && s.layer == 0
                })
            })
    })
    .await;
    let first = store.load(actor).await.unwrap().unwrap();
    let first_saved = bace_storage_codec::PlayerSaveV6::decode(&first.bytes).unwrap();
    assert_eq!(first_saved.ui.shortcuts.len(), 1);
    assert_eq!(first_saved.ui.shortcuts[0].object_id, item);
    assert!(first_saved.ui.gameplay_options.is_empty());
    assert_eq!(first_saved.player.metadata.options1, changed_options ^ 2);

    // These opaque test blocks exercise embedded zero bytes and UDP fragmentation.
    // The pinned ACE reader copies the complete 0x0200 suffix without interpreting it.
    let first_layout: Vec<u8> = (0..=255).cycle().take(1536).collect();
    let last_layout: Vec<u8> = (0..=255).rev().cycle().take(2048).collect();
    let set = layout_upload(4, changed_options, options2, &first_layout, false);
    fixture
        .client
        .send_message_on_queue(&fixture.runtime, key, 3, &set);
    poll_until(&mut fixture.runtime, &mut fixture.client, |runtime, _| {
        runtime
            .online_saves
            .baseline(actor)
            .is_some_and(|(saved, _, _)| saved.ui.gameplay_options == first_layout)
    })
    .await;
    assert_eq!(fixture.runtime.progression_failure(key), None);
    let second = store.load(actor).await.unwrap().unwrap();
    assert!(second.persisted_version > first.persisted_version);
    let second_saved = bace_storage_codec::PlayerSaveV6::decode(&second.bytes).unwrap();
    assert_eq!(second_saved.ui.shortcuts, first_saved.ui.shortcuts);
    assert_eq!(second_saved.ui.gameplay_options, first_layout);
    assert_eq!(second_saved.player.metadata.options1, changed_options);

    // Retail calls CPlayerModule::SaveToServer before requesting logoff.
    // Send both without waiting for the next routine save.
    let logoff_start = fixture.client.messages.len();
    let last = layout_upload(5, changed_options, options2, &last_layout, true);
    fixture
        .client
        .send_message_on_queue(&fixture.runtime, key, 3, &last);
    fixture.client.send_message(
        &fixture.runtime,
        key,
        &Message::CharacterLogOff.0.to_le_bytes(),
    );
    poll_until(&mut fixture.runtime, &mut fixture.client, |_, client| {
        client.messages[logoff_start..].iter().any(|message| {
            message.queue == 9
                && message
                    .bytes
                    .starts_with(&Message::CharacterList.0.to_le_bytes())
        })
    })
    .await;
    let lease = store.character_lease(actor).await.unwrap().unwrap();
    assert_eq!(lease.state, bace_persistence::OwnershipState::Offline);
    let offline = store.load(actor).await.unwrap().unwrap();
    assert!(offline.persisted_version > second.persisted_version);
    let saved = bace_storage_codec::PlayerSaveV6::decode(&offline.bytes).unwrap();
    assert_eq!(saved.ui.gameplay_options, last_layout);
    assert_eq!(saved.ui.shortcuts, first_saved.ui.shortcuts);

    let entry_start = fixture.client.messages.len();
    let account_name = fixture.runtime.sessions[&key].account.name.clone();
    let mut enter = bace_wire::Writer::new();
    enter.u32(Message::CharacterEnterWorld.0);
    enter.u32(actor);
    enter.string16(account_name.as_str()).unwrap();
    fixture
        .client
        .send_message(&fixture.runtime, key, &enter.into_bytes());
    poll_until(
        &mut fixture.runtime,
        &mut fixture.client,
        |runtime, client| {
            runtime.players.entered(EntityId(actor)) && client.has_entry_packets(actor, entry_start)
        },
    )
    .await;
    fixture.client.assert_entry_order(actor, entry_start);
    let description = fixture
        .client
        .messages
        .iter()
        .skip(entry_start)
        .find(|message| {
            message.queue == 9
                && message.bytes.get(..4) == Some(&Message::GameEvent.0.to_le_bytes())
                && message.bytes.get(12..16)
                    == Some(
                        &bace_wire::opcode::GameEventType::PlayerDescription
                            .0
                            .to_le_bytes(),
                    )
        })
        .expect("reentry PlayerDescription");
    // ACE PlayerDescription orders flags, options1, shortcuts, eight spell
    // bars, filters, options2, then the exact layout without a length prefix.
    let mut expected = bace_wire::Writer::new();
    for word in [0x661, changed_options, 1] {
        expected.u32(word);
    }
    expected.bytes(&shortcut);
    for word in [0, 0, 0, 0, 0, 0, 0, 0, 0x3fff, options2] {
        expected.u32(word);
    }
    expected.bytes(&last_layout);
    let expected = expected.into_bytes();
    assert_eq!(
        description
            .bytes
            .windows(expected.len())
            .filter(|part| *part == expected)
            .count(),
        1
    );
    fixture.shutdown().await;
}

fn layout_upload(
    sequence: u32,
    options1: u32,
    options2: u32,
    layout: &[u8],
    timestamp: bool,
) -> Vec<u8> {
    let mut payload = bace_wire::Writer::new();
    // ACE consumes the shortcuts in full options but keeps AddShortCut ownership.
    let flags = 0x661 | if timestamp { 0x100 } else { 0 };
    for word in [flags, options1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x3fff, options2] {
        payload.u32(word);
    }
    if timestamp {
        payload.u32(8); // GenericQualitiesData string table
        payload.u16(1);
        payload.u16(8);
        payload.u32(1); // Timestamp format
        payload.string16("%H:%M").unwrap();
    }
    payload.bytes(layout);
    bace_wire::GameActionEnvelope {
        sequence,
        action: GameActionType::SetCharacterOptions,
        payload: &payload.into_bytes(),
    }
    .encode(4096)
    .unwrap()
}
