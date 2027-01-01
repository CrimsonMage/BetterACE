//! ACE Player_Inventory:1447 calls OnDrop only after a successful TryDropItem.
use super::*;
use bace_emotes::{ItemQuestAction, ItemQuestProgram, ItemTrigger};
use bace_storage_codec::{
    ItemPlacementV2, ItemSaveV5, PackKey, PackLookup, PackRecord, PlayerSaveV6,
};

fn memory_game_item() -> PackRecord {
    let path = PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let generation = bace_storage_codec::load_manifest(&path, Default::default())
        .unwrap()
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    let load = |id| {
        let PackLookup::Record(row) = generation.lookup(PackKey { namespace: 1, id }).unwrap()
        else {
            panic!("missing item {id}");
        };
        bace_content_tools::decode(row.bytes()).unwrap()
    };
    for (id, name) in [
        (29613, "Axe"),
        (29616, "Mace"),
        (29619, "Spear"),
        (29620, "Sword"),
    ] {
        let stamp = ItemQuestProgram::prepare(&load(id), ItemTrigger::Drop).unwrap();
        assert_eq!(stamp.template(), id as u32);
        assert_eq!(
            stamp.actions()[0].name(),
            format!("MemoryGameDropped{name}")
        );
        let pickup = ItemQuestProgram::prepare(&load(id), ItemTrigger::Pickup).unwrap();
        assert_eq!(
            pickup.actions(),
            &[ItemQuestAction::Erase(format!("MemoryGameDropped{name}"))]
        );
    }
    for id in (33485..=33495).chain(33502..=33512) {
        let pickup = ItemQuestProgram::prepare(&load(id), ItemTrigger::Pickup).unwrap();
        assert_eq!(
            pickup.actions(),
            &[
                ItemQuestAction::Stamp("PlayerReceivedSilveranToken".into()),
                ItemQuestAction::Erase("CanPickupSilveranToken".into()),
            ]
        );
    }
    assert!(ItemQuestProgram::prepare(&load(6385), ItemTrigger::Drop).is_none());
    // Private starter slot, retain all authored item qualities and scripts.
    let mut item = load(29613);
    item.weenie_id = 12748;
    item.class_name = "fixturememoryaxe".into();
    PackRecord {
        key: PackKey {
            namespace: 1,
            id: 12748,
        },
        schema: 1,
        value: Some(bace_content_tools::compile_template(&item).unwrap()),
    }
}

fn send(f: &mut EnteredFixture, sequence: u32, action: GameActionType, payload: &[u8]) {
    let bytes = bace_wire::GameActionEnvelope {
        sequence,
        action,
        payload,
    }
    .encode(512)
    .unwrap();
    f.client.send_message_on_queue(&f.runtime, f.key, 3, &bytes);
}

#[tokio::test]
#[ignore = "requires approved retail DATs and accepted world pack"]
async fn memory_game_drop_stamps_once_alongside_the_persisted_ground_item() {
    let mut fixture = Box::pin(fixture_with_start_area(vec![memory_game_item()], 0)).await;
    let key = fixture.key;
    let actor = fixture.binding.actor;
    let item = StarterInventory::load(&fixture.runtime, key).wand;
    let store = fixture.runtime.bootstrap.store.clone();
    send(&mut fixture, 1, GameActionType::LoginComplete, &[]);
    poll_until(
        &mut fixture.runtime,
        &mut fixture.client,
        |runtime, client| {
            client.has_create(item, 0)
                && runtime
                    .visibility
                    .service
                    .test_accepted_view(actor)
                    .is_some_and(|v| v.grounded && !v.held)
        },
    )
    .await;
    let stamp = |saved: &PlayerSaveV6| {
        saved
            .player
            .quests
            .iter()
            .find(|q| q.name.eq_ignore_ascii_case("MemoryGameDroppedAxe"))
            .map(|q| q.completions)
    };
    assert_eq!(
        stamp(fixture.runtime.saves().baseline(actor.0).unwrap().0),
        None
    );
    send(
        &mut fixture,
        2,
        GameActionType::DropItem,
        &item.to_le_bytes(),
    );
    tokio::time::timeout(
        Duration::from_secs(35),
        poll_until(&mut fixture.runtime, &mut fixture.client, |runtime, _| {
            assert_eq!(runtime.inventory_failure(key), None);
            runtime
                .saves()
                .baseline(actor.0)
                .is_some_and(|(saved, _, _)| stamp(saved) == Some(1))
        }),
    )
    .await
    .expect("durable ground item and quest stamp");
    let row = store.load(item).await.unwrap().unwrap();
    let saved = ItemSaveV5::decode(&row.bytes).unwrap();
    assert!(matches!(saved.placement, ItemPlacementV2::World(_)));
    let verify = |expected| {
        let store = store.clone();
        async move {
            let row = store.load(actor.0).await.unwrap().unwrap();
            let saved = PlayerSaveV6::decode_or_migrate(&row.bytes).unwrap();
            assert_eq!(stamp(&saved), expected);
        }
    };
    verify(Some(1)).await;
    let ready = std::time::Instant::now() + Duration::from_secs(2);
    poll_until(&mut fixture.runtime, &mut fixture.client, |_, _| {
        std::time::Instant::now() >= ready
    })
    .await;
    let payload = [
        item.to_le_bytes(),
        actor.0.to_le_bytes(),
        0u32.to_le_bytes(),
    ]
    .concat();
    send(
        &mut fixture,
        3,
        GameActionType::PutItemInContainer,
        &payload,
    );
    tokio::time::timeout(
        Duration::from_secs(35),
        poll_until(&mut fixture.runtime, &mut fixture.client, |runtime, _| {
            assert_eq!(runtime.inventory_failure(key), None);
            runtime
                .saves()
                .baseline(actor.0)
                .is_some_and(|(saved, _, _)| stamp(saved).is_none())
        }),
    )
    .await
    .expect("pickup removes the saved flag");
    let row = store.load(item).await.unwrap().unwrap();
    let saved = ItemSaveV5::decode(&row.bytes).unwrap();
    assert!(
        matches!(saved.placement, ItemPlacementV2::Contained { container, .. } if container == actor.0)
    );
    verify(None).await;
    fixture.client.send_message_on_queue(
        &fixture.runtime,
        key,
        9,
        &bace_wire::opcode::GameMessageOpcode::CharacterLogOff
            .0
            .to_le_bytes(),
    );
    poll_until(&mut fixture.runtime, &mut fixture.client, |runtime, _| {
        runtime
            .sessions
            .get(&key)
            .is_some_and(|s| s.loading.is_none())
    })
    .await;
    // Logout must retain the simulation's adopted quest state.
    verify(None).await;
    fixture.shutdown().await;
}

#[tokio::test]
#[ignore = "requires approved retail DATs and accepted world pack"]
async fn academy_pickup_popup_follows_committed_placement_once() {
    let path = PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let generation = bace_storage_codec::load_manifest(&path, Default::default())
        .unwrap()
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    let record = memory_game_item();
    let mut item = bace_content_tools::decode(record.value.as_ref().unwrap()).unwrap();
    for id in [12710, 13089, 13239, 13240, 13241, 29336, 12709] {
        let PackLookup::Record(row) = generation.lookup(PackKey { namespace: 1, id }).unwrap()
        else {
            panic!("missing {id}")
        };
        let template = bace_content_tools::decode(row.bytes()).unwrap();
        let popup = template
            .properties
            .emotes
            .into_iter()
            .find(|row| row.category == 10)
            .unwrap();
        assert_eq!(popup.actions.len(), 1);
        assert_eq!(popup.actions[0].r#type, 68);
        item.properties.emotes = vec![popup];
    }
    let expected = item.properties.emotes[0].actions[0]
        .message
        .clone()
        .unwrap();
    let (mut fixture, key, start, item) = replay_pickup(record, item).await;
    let placement = std::cell::Cell::new(None);
    let received = std::cell::Cell::new(None);
    tokio::time::timeout(
        Duration::from_secs(35),
        poll_until(&mut fixture.runtime, &mut fixture.client, |r, c| {
            assert_eq!(r.inventory_failure(key), None);
            let mut count = 0;
            for message in &c.messages[start..] {
                let Ok(event) = bace_wire::GameEventEnvelope::decode(&message.bytes, 4096) else {
                    continue;
                };
                if event.event == GameEventType::InventoryPutObjInContainer
                    && event.payload.starts_with(&item.to_le_bytes())
                {
                    placement.set(placement.get().or(Some(r.last_elapsed)));
                }
                if event.event == GameEventType::PopupString
                    && event
                        .payload
                        .windows(expected.len())
                        .any(|w| w == expected.as_bytes())
                {
                    assert!(placement.get().is_some());
                    received.set(received.get().or(Some(r.last_elapsed)));
                    count += 1;
                }
            }
            assert!(count <= 1);
            received
                .get()
                .is_some_and(|when| r.last_elapsed.saturating_sub(when) >= Duration::from_secs(1))
        }),
    )
    .await
    .expect("academy pickup delivered the delayed popup");
    assert!(
        received
            .get()
            .unwrap()
            .saturating_sub(placement.get().unwrap())
            >= Duration::from_millis(650)
    );
    fixture.shutdown().await;
}

async fn replay_pickup(
    mut record: PackRecord,
    item: bace_content::WeenieV1,
) -> (EnteredFixture, SessionKey, usize, u32) {
    record.value = Some(bace_content_tools::compile_template(&item).unwrap());
    let mut fixture = Box::pin(fixture_with_start_area(vec![record], 0)).await;
    let key = fixture.key;
    let actor = fixture.binding.actor;
    let item = StarterInventory::load(&fixture.runtime, key).wand;
    send(&mut fixture, 1, GameActionType::LoginComplete, &[]);
    poll_until(&mut fixture.runtime, &mut fixture.client, |r, c| {
        c.has_create(item, 0)
            && r.visibility
                .service
                .test_accepted_view(actor)
                .is_some_and(|v| v.grounded && !v.held)
    })
    .await;
    send(
        &mut fixture,
        2,
        GameActionType::DropItem,
        &item.to_le_bytes(),
    );
    poll_until(&mut fixture.runtime, &mut fixture.client, |r, _| {
        assert_eq!(r.inventory_failure(key), None);
        r.saves().item_baseline(item).is_none()
    })
    .await;
    let ready = std::time::Instant::now() + Duration::from_secs(2);
    poll_until(&mut fixture.runtime, &mut fixture.client, |_, _| {
        std::time::Instant::now() >= ready
    })
    .await;
    let start = fixture.client.messages.len();
    let payload = [
        item.to_le_bytes(),
        actor.0.to_le_bytes(),
        0u32.to_le_bytes(),
    ]
    .concat();
    send(
        &mut fixture,
        3,
        GameActionType::PutItemInContainer,
        &payload,
    );

    (fixture, key, start, item)
}

#[tokio::test]
#[ignore = "requires approved retail DATs and accepted world pack"]
async fn color_puzzle_pickup_commits_the_riddle_shown_to_the_player() {
    let path = PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let generation = bace_storage_codec::load_manifest(&path, Default::default())
        .unwrap()
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    let PackLookup::Record(row) = generation
        .lookup(PackKey {
            namespace: 1,
            id: 29649,
        })
        .unwrap()
    else {
        panic!("missing Color Puzzle clue card")
    };
    let card = bace_content_tools::decode(row.bytes()).unwrap();
    let choices = [
        (0., "short end", "Violet"),
        (0.15, "yesterday", "Red"),
        (0.30, "starts after", "Violet"),
        (0.43, "I doing", "Indigo"),
        (0.57, "when I yell", "Yellow"),
        (0.71, "sad", "Blue"),
        (0.85, "a fruit", "Orange"),
        (0.99, "green", "Green"),
    ];
    for (draw, clue, color) in choices {
        let script =
            ItemQuestProgram::prepare_transition(&card, ItemTrigger::Pickup, draw).unwrap();
        assert!(script.direct().unwrap().contains(clue));
        assert_eq!(script.actions().len(), 8);
        assert_eq!(
            script.actions()[7],
            ItemQuestAction::Stamp(format!("ColorPuzzle{color}Riddle"))
        );
    }
    let record = memory_game_item();
    let mut item = bace_content_tools::decode(record.value.as_ref().unwrap()).unwrap();
    item.properties.emotes = card.properties.emotes;
    let (mut fixture, key, start, _) = replay_pickup(record, item).await;
    let matches = |client: &client::Client| {
        client.messages[start..]
            .iter()
            .filter_map(|message| {
                choices
                    .iter()
                    .find(|(_, clue, _)| {
                        message
                            .bytes
                            .windows(clue.len())
                            .any(|b| b == clue.as_bytes())
                    })
                    .map(|(_, _, color)| *color)
            })
            .collect::<Vec<_>>()
    };
    tokio::time::timeout(
        Duration::from_secs(35),
        poll_until(&mut fixture.runtime, &mut fixture.client, |r, c| {
            assert_eq!(r.inventory_failure(key), None);
            !matches(c).is_empty()
        }),
    )
    .await
    .expect("riddle text after committed pickup");
    let selected = matches(&fixture.client);
    assert_eq!(selected.len(), 1);
    let row = fixture
        .runtime
        .bootstrap
        .store
        .load(fixture.binding.actor.0)
        .await
        .unwrap()
        .unwrap();
    let saved = PlayerSaveV6::decode_or_migrate(&row.bytes).unwrap();
    let quests = saved
        .player
        .quests
        .iter()
        .filter(|q| q.name.to_ascii_lowercase().starts_with("colorpuzzle"))
        .collect::<Vec<_>>();
    assert_eq!(quests.len(), 1);
    assert!(
        quests[0]
            .name
            .eq_ignore_ascii_case(&format!("ColorPuzzle{}Riddle", selected[0]))
    );
    fixture.shutdown().await;
}
