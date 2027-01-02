//! ACE 47edade3 Creature_Tick.cs 19–48: a worn item expires on the
//! creature heartbeat. Its permanent enchantment must cease with the item.
use crate::game_runtime::tests::entered::{fixture_with_start_area, poll_until};
use bace_inventory::lifespan::Lifespan;
use bace_storage_codec::{
    ItemPlacementV2, ItemSaveV5, PackKey, PackLookup, PackRecord, PlayerSaveV6,
};
use bace_wire::{
    GameActionEnvelope,
    opcode::{GameActionType, GameEventType},
};

fn wand() -> PackRecord {
    use crate::game_inventory::set;
    let path = std::path::PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let generation = bace_storage_codec::load_manifest(&path, Default::default())
        .unwrap()
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    let key = PackKey {
        namespace: 1,
        id: 12748,
    };
    let PackLookup::Record(row) = generation.lookup(key).unwrap() else {
        panic!("missing starter wand")
    };
    let mut wand = bace_content_tools::decode(row.bytes()).unwrap();
    let p = &mut wand.properties;
    for (id, value) in [(107, 100), (108, 100), (267, 3600)] {
        set(&mut p.ints, id, value);
    }
    // Strength Self I on the owner's registry, not an instant use spell.
    p.spell_book = vec![bace_content::Property { id: 2, value: 2.0 }];
    PackRecord {
        key,
        schema: 1,
        value: Some(bace_content_tools::compile_template(&wand).unwrap()),
    }
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn equipped_lifespan_expires_wand_and_retires_passive_spell() {
    let mut f = Box::pin(fixture_with_start_area(vec![wand()], 0)).await;
    let key = f.key;
    let actor = f.binding.actor.0;
    let inventory = f.runtime.online_saves.inventory_baselines(actor);
    let wand = inventory
        .iter()
        .find(|i| i.entity.state.weenie_id == 12748)
        .unwrap();
    let id = wand.entity.object_id;
    let expires = Lifespan::from_item(&wand.entity.state)
        .unwrap()
        .due_millis();
    let request = GameActionEnvelope {
        sequence: 4,
        action: GameActionType::GetAndWieldItem,
        payload: &[id, 0x0100_0000].map(u32::to_le_bytes).concat(),
    }
    .encode(1024)
    .unwrap();
    let start = f.client.messages.len();
    f.client.send_message_on_queue(&f.runtime, key, 3, &request);
    poll_until(&mut f.runtime, &mut f.client, |r, c| {
        assert_eq!(r.inventory_failure(key), None);
        c.messages[start..].iter().any(|m| {
            m.bytes.get(12..16) == Some(&GameEventType::WieldObject.0.to_le_bytes())
                && m.bytes.get(16..20) == Some(&id.to_le_bytes())
        })
    })
    .await;
    let store = f.runtime.bootstrap.store.clone();
    let held = store.load(actor).await.unwrap().unwrap();
    let equipped = PlayerSaveV6::decode_or_migrate(&held.bytes).unwrap();
    assert!(
        equipped
            .enchantments
            .iter()
            .any(|e| e.caster_object_id == id && e.spell_id == 2 && e.duration == -1.0)
    );
    assert!(matches!(
        f.runtime
            .online_saves
            .inventory_baseline(actor, id)
            .unwrap()
            .placement,
        ItemPlacementV2::Contained {
            equipped: 0x0100_0000,
            ..
        }
    ));
    let start = f.client.messages.len();
    let revision = f
        .runtime
        .online_saves
        .inventory_baseline(actor, id)
        .unwrap()
        .entity
        .mutation_revision;
    // Advance only the injected UTC clock. No synthetic player dequip packet.
    f.runtime.clock.unix_millis = expires;
    let notice = b"crumbles to dust.";
    poll_until(&mut f.runtime, &mut f.client, |r, c| {
        assert_eq!(r.inventory_failure(key), None);
        !r.inventory_ingress_blocked(key)
            && r.online_saves.inventory_baseline(actor, id).is_none()
            && c.messages[start..]
                .iter()
                .any(|m| m.bytes.windows(notice.len()).any(|w| w == notice))
    })
    .await;
    let saved = store.load(actor).await.unwrap().unwrap();
    let player = PlayerSaveV6::decode_or_migrate(&saved.bytes).unwrap();
    assert!(!player.enchantments.iter().any(|e| e.caster_object_id == id));
    let removed = store.load(id).await.unwrap().unwrap();
    let item = ItemSaveV5::decode_or_migrate(&removed.bytes, None).unwrap();
    assert_eq!(item.placement, ItemPlacementV2::Removed);
    assert_eq!(item.entity.mutation_revision, revision + 1);
    assert!(!f.client.messages[start..].iter().any(|m| {
        m.bytes.get(12..16) == Some(&GameEventType::InventoryPutObjInContainer.0.to_le_bytes())
            && m.bytes.get(16..20) == Some(&id.to_le_bytes())
    }));
    f.shutdown().await;
}
