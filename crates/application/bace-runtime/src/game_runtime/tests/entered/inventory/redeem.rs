//! Pinned ACE CraftTool Use -> Give + DeleteSelf, via authenticated queue 3.
use super::*;
use bace_storage_codec::{ItemPlacementV2, ItemSaveV5, PackKey, PackLookup, PackRecord};

fn starter_item(id: u64) -> PackRecord {
    let path = PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let generation = bace_storage_codec::load_manifest(&path, Default::default())
        .unwrap()
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    let PackLookup::Record(row) = generation.lookup(PackKey { namespace: 1, id }).unwrap() else {
        panic!("missing item {id}")
    };
    let mut source = bace_content_tools::decode(row.bytes()).unwrap();
    source.weenie_id = 12748;
    source.class_name = "fixtureitem".into();
    PackRecord {
        key: PackKey {
            namespace: 1,
            id: 12748,
        },
        schema: 1,
        value: Some(bace_content_tools::compile_template(&source).unwrap()),
    }
}

async fn activate(template: u64) -> (EnteredFixture, u32, u32, usize) {
    let mut f = Box::pin(fixture_with_start_area(vec![starter_item(template)], 0)).await;
    let key = f.key;
    let actor = f.binding.actor.0;
    let id = StarterInventory::load(&f.runtime, key).wand;
    let start = f.client.messages.len();
    let req = bace_wire::GameActionEnvelope {
        sequence: 1,
        action: GameActionType::Use,
        payload: &id.to_le_bytes(),
    }
    .encode(1024)
    .unwrap();
    f.client.send_message_on_queue(&f.runtime, key, 3, &req);
    tokio::time::timeout(
        Duration::from_secs(35),
        poll_until(&mut f.runtime, &mut f.client, |runtime, client| {
            runtime.healing_kit_failure(key).is_some()
                || client.messages[start..]
                    .iter()
                    .any(|m| m.queue == 9 && m.bytes.get(12..16) == Some(&0x1c7u32.to_le_bytes()))
        }),
    )
    .await
    .unwrap();
    assert_eq!(f.runtime.healing_kit_failure(key), None);
    let done = f.client.messages[start..]
        .iter()
        .find(|m| m.queue == 9 && m.bytes.get(12..16) == Some(&0x1c7u32.to_le_bytes()))
        .unwrap();
    assert_eq!(done.bytes.get(16..20), Some(&0u32.to_le_bytes()[..]));
    assert!(
        f.runtime
            .online_saves
            .inventory_baseline(actor, id)
            .is_none()
    );
    (f, actor, id, start)
}

#[tokio::test]
#[ignore = "requires approved retail DATs and accepted world pack"]
async fn authenticated_silveran_redeem_commits_once() {
    let (mut f, actor, id, start) = Box::pin(activate(41718)).await;
    let items = f.runtime.online_saves.inventory_baselines(actor);
    let rewards: Vec<_> = items
        .iter()
        .filter(|i| i.entity.state.weenie_id == 33111)
        .collect();
    assert_eq!(rewards.len(), 1);
    let grant_id = rewards[0].entity.object_id;
    // Queue 10 may arrive in a later datagram than queue 9's UseDone.
    tokio::time::timeout(
        Duration::from_secs(20),
        poll_until(&mut f.runtime, &mut f.client, |_, client| {
            client.has_create(grant_id, start)
        }),
    )
    .await
    .expect("reward ObjectCreate");

    let store = f.runtime.bootstrap.store.clone();
    let saved = store.load(grant_id).await.unwrap().unwrap();
    let item = ItemSaveV5::decode(&saved.bytes).unwrap();
    assert_eq!(item.entity.state.weenie_id, 33111);
    assert!(matches!(item.placement,ItemPlacementV2::Contained{container,..} if container==actor));
    if let Some(old) = store.load(id).await.unwrap() {
        assert_eq!(
            ItemSaveV5::decode(&old.bytes).unwrap().placement,
            ItemPlacementV2::Removed
        );
    }
    f.shutdown().await;
}

#[tokio::test]
#[ignore = "requires approved retail DATs and accepted world pack"]
async fn authenticated_attunement_activation_stamps_once() {
    let (f, actor, id, start) = Box::pin(activate(44293)).await;
    assert!(f.client.messages[start..].iter().any(|message| {
        let Ok(event) = bace_wire::GameEventEnvelope::decode(&message.bytes, 128) else {
            return false;
        };
        message.queue == 9
            && event.object_id == actor
            && event.event == GameEventType::SendClientContractTracker
            && event.payload.get(4..8) == Some(&50u32.to_le_bytes()[..])
    }));
    assert!(f.client.messages[start..].iter().any(|message| {
        let Ok(event) = bace_wire::GameEventEnvelope::decode(&message.bytes, 128) else {
            return false;
        };
        message.queue == 9
            && event.object_id == actor
            && event.event == GameEventType::MagicUpdateEnchantment
            && event.payload.get(..2) == Some(&0x8064u16.to_le_bytes()[..])
            && event.payload.get(28..32) == Some(&id.to_le_bytes()[..])
    }));
    let store = f.runtime.bootstrap.store.clone();
    let row = store.load(actor).await.unwrap().unwrap();
    let saved = bace_storage_codec::PlayerSaveV6::decode_or_migrate(&row.bytes).unwrap();
    assert_eq!(saved.contracts.iter().filter(|c| c.id == 50).count(), 1);
    assert!(saved.player.quests.iter().any(|q|q.name.eq_ignore_ascii_case("SandMiniOne_CanEnter_0511")&&q.completions==1));
    assert!(
        saved
            .enchantments
            .iter()
            .any(|e| e.spell_id == 0x8064 && e.caster_object_id == id)
    );
    if let Some(row) = store.load(id).await.unwrap() {
        assert_eq!(
            ItemSaveV5::decode(&row.bytes).unwrap().placement,
            ItemPlacementV2::Removed
        );
    }
    f.shutdown().await;
}
