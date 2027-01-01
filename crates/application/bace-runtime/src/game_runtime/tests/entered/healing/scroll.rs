//! ACE Scroll.ActOnUse and Player_Spells.LearnSpellWithNetworking.
//! Compare the event/script payloads with the pinned staff_spellbook.csv oracle.
use super::*;

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn scroll_use_teaches_and_consumes_in_one_commit() {
    use_scroll(false).await;
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn known_scroll_reports_without_destroying_or_relearning() {
    use_scroll(true).await;
}

async fn use_scroll(known: bool) {
    fn unknown(saved: &mut bace_storage_codec::PlayerSaveV6) {
        saved
            .player
            .entity
            .state
            .properties
            .spell_book
            .retain(|p| p.id != 1);
    }
    fn known_book(saved: &mut bace_storage_codec::PlayerSaveV6) {
        unknown(saved);
        saved
            .player
            .entity
            .state
            .properties
            .spell_book
            .push(bace_content::Property { id: 1, value: 1.0 });
    }
    // Preserve the authored WCID 1557 Strength Other I scroll in the private starter slot.
    let mut fixture = Box::pin(fixture_with_region_preload(
        vec![food_record(1557)],
        0,
        false,
        false,
        false,
        None,
        None,
        4,
        None,
        Some(if known { known_book } else { unknown }),
    ))
    .await;
    let key = fixture.key;
    let actor = fixture.binding.actor.0;
    let source = fixture.runtime.sessions[&key]
        .loading
        .as_ref()
        .unwrap()
        .loaded
        .inventory
        .iter()
        .find(|row| row.entity.state.weenie_id == 12748)
        .unwrap();
    let id = source.entity.object_id;
    assert_eq!(source.entity.state.weenie_type, 34);
    let start = fixture.client.messages.len();
    let request = bace_wire::GameActionEnvelope {
        sequence: 1,
        action: bace_wire::opcode::GameActionType::Use,
        payload: &id.to_le_bytes(),
    }
    .encode(1024)
    .unwrap();
    fixture
        .client
        .send_message_on_queue(&fixture.runtime, key, 3, &request);
    // The server enqueues these effects together, but transport delivers queue
    // 10 independently of queue 9. Await both before checking the payloads.
    let script = [0xf755u32, actor, 0x1c, 1f32.to_bits()]
        .map(u32::to_le_bytes)
        .concat();
    tokio::time::timeout(
        std::time::Duration::from_secs(60),
        poll_until(&mut fixture.runtime, &mut fixture.client, |_, client| {
            client.messages[start..]
                .iter()
                .any(|m| m.queue == 9 && m.bytes.get(12..16) == Some(&0x1c7u32.to_le_bytes()))
                && (known
                    || client.messages[start..]
                        .iter()
                        .any(|m| m.queue == 10 && m.bytes == script))
        }),
    )
    .await
    .unwrap_or_else(|_| {
        panic!(
            "scroll UseDone timeout: {:?}",
            fixture.runtime.healing_kit_failure(key)
        )
    });
    let messages = &fixture.client.messages[start..];
    let done = messages
        .iter()
        .position(|m| m.queue == 9 && m.bytes.get(12..16) == Some(&0x1c7u32.to_le_bytes()))
        .unwrap();
    assert_eq!(
        messages[done].bytes.get(16..20),
        Some(&[0u8; 4][..]),
        "{:?}",
        fixture.runtime.healing_kit_failure(key)
    );
    let motion = messages
        .iter()
        .position(|m| m.bytes.starts_with(&0xf74cu32.to_le_bytes()))
        .expect("Reading");
    let learned = messages
        .iter()
        .position(|m| m.queue == 9 && m.bytes.get(12..) == Some(&[0xc1, 2, 0, 0, 1, 0, 0, 0][..]));
    let purple = messages
        .iter()
        .position(|m| m.queue == 10 && m.bytes == script);
    let says = |text: &[u8]| {
        messages
            .iter()
            .any(|m| m.bytes.windows(text.len()).any(|w| w == text))
    };
    assert_eq!(says(b"You already know that spell!"), known);
    assert_eq!(says(b"The scroll is destroyed."), !known);
    if known {
        assert!(learned.is_none() && purple.is_none());
    } else {
        let learned = learned.expect("MagicUpdateSpell");
        let purple = purple.expect("SkillUpPurple");
        assert!(motion < purple && learned < done);
        assert!(says(b"You learn the Strength Other I spell.\n"));
    }
    let saved = fixture
        .runtime
        .bootstrap
        .store
        .load(actor)
        .await
        .unwrap()
        .unwrap();
    let player = bace_storage_codec::PlayerSaveV6::decode_or_migrate(&saved.bytes).unwrap();
    assert_eq!(
        player
            .player
            .entity
            .state
            .properties
            .spell_book
            .iter()
            .filter(|p| p.id == 1)
            .count(),
        1
    );
    assert_eq!(
        fixture
            .runtime
            .online_saves
            .inventory_baseline(actor, id)
            .is_some(),
        known
    );
    // Confirm the next loading lease sees the same book and inventory.
    use bace_wire::opcode::GameMessageOpcode as Message;
    let logoff_start = fixture.client.messages.len();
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
    let entry_start = fixture.client.messages.len();
    let mut enter = bace_wire::Writer::new();
    enter.u32(Message::CharacterEnterWorld.0);
    enter.u32(actor);
    enter
        .string16(fixture.runtime.sessions[&key].account.name.as_str())
        .unwrap();
    fixture
        .client
        .send_message(&fixture.runtime, key, &enter.into_bytes());
    poll_until(
        &mut fixture.runtime,
        &mut fixture.client,
        |runtime, client| {
            runtime.players.entered(fixture.binding.actor)
                && client.has_entry_packets(actor, entry_start)
        },
    )
    .await;
    fixture.client.assert_entry_order(actor, entry_start);
    let restored = &fixture.runtime.sessions[&key]
        .loading
        .as_ref()
        .unwrap()
        .loaded;
    assert_eq!(
        restored
            .inventory
            .iter()
            .any(|item| item.entity.object_id == id),
        known
    );
    assert_eq!(
        restored.player.player.entity.state.properties.spell_book,
        player.player.entity.state.properties.spell_book
    );
    fixture.shutdown().await;
}
