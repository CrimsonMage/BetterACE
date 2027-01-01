//! ACE Player_Inventory:1447 calls OnDrop only after a successful TryDropItem.
use super::*;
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
        let stamp = bace_emotes::DropStamp::prepare(&load(id)).unwrap();
        assert_eq!(stamp.template(), id as u32);
        assert_eq!(stamp.quest(), format!("MemoryGameDropped{name}"));
    }
    assert!(bace_emotes::DropStamp::prepare(&load(6385)).is_none());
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
    let verify = || async {
        let row = store.load(actor.0).await.unwrap().unwrap();
        let saved = PlayerSaveV6::decode_or_migrate(&row.bytes).unwrap();
        assert_eq!(stamp(&saved), Some(1));
    };
    verify().await;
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
    verify().await;
    fixture.shutdown().await;
}
