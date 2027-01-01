//! ACE 47edade3 Player_Inventory.cs:217–249, 3417–3448.
//! The private pack overlay enables AiAcceptEverything on a nearby NPC.
use super::*;
use bace_storage_codec::{ItemPlacementV2, ItemSaveV5, PackKey, PackLookup, PackRecord};
use bace_wire::{GameEventEnvelope, opcode::GameEventType};

fn accept_all_record() -> PackRecord {
    let path = PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let generation = bace_storage_codec::load_manifest(&path, Default::default())
        .unwrap()
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    let key = PackKey {
        namespace: 1,
        id: 44895,
    };
    let PackLookup::Record(record) = generation.lookup(key).unwrap() else {
        panic!("missing Alcott")
    };
    let mut alcott = bace_content_tools::decode(record.bytes()).unwrap();
    alcott.properties.bools.retain(|p| p.id != 79);
    alcott.properties.bools.push(bace_content::Property {
        id: 79,
        value: true,
    });
    alcott.properties.bools.sort_by_key(|p| p.id);
    PackRecord {
        key,
        schema: 1,
        value: Some(bace_content_tools::compile_template(&alcott).unwrap()),
    }
}

fn transferred(client: &client::Client, start: usize, item: u32, to: u32, kind: u32) -> bool {
    let fields = [item, to, 0, kind]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect::<Vec<_>>();
    client.messages[start..].iter().any(|m| {
        GameEventEnvelope::decode(&m.bytes, 1024).is_ok_and(|event| {
            event.event == GameEventType::InventoryPutObjInContainer && event.payload == fields
        })
    })
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn npc_pack_handin_removes_one_visible_bag_and_retires_contents() {
    let (mut f, npc) = Box::pin(alcott_with_funds(vec![accept_all_record()], Some(273))).await;
    let me = f.binding.actor;
    let items = f.runtime.online_saves.inventory_baselines(me.0);
    let bag = items.iter().find(|row| matches!(row.placement,Some(ItemPlacementV2::Contained {container, pack_slot:true, equipped:0,..}) if container == me.0)).unwrap().entity.object_id;
    let coins = items
        .iter()
        .find(|i| {
            i.entity.state.weenie_id == 273
                && i.entity
                    .state
                    .properties
                    .ints
                    .iter()
                    .any(|p| p.id == 12 && p.value == 100)
        })
        .unwrap()
        .entity
        .object_id;
    let bag_name = items
        .iter()
        .find(|row| row.entity.object_id == bag)
        .unwrap()
        .entity
        .state
        .properties
        .strings
        .iter()
        .find(|p| p.id == 1)
        .unwrap()
        .value
        .clone();
    let target = f
        .runtime
        .visibility
        .service
        .registered_object_name(EntityId(npc))
        .unwrap();
    let chat = format!("You give {target} {bag_name}.");
    // ACE GameMessageSound.cs and Sound.ReceiveItem, sent by the NPC.
    let sound = [GameMessageOpcode::Sound.0, npc, 0x8e, 1f32.to_bits()]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect::<Vec<_>>();
    drop(items);
    let payload = |fields: [u32; 3]| {
        fields
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect::<Vec<_>>()
    };
    let start = f.client.messages.len();
    send_action(
        &mut f,
        2,
        GameActionType::PutItemInContainer,
        &payload([coins, bag, 0]),
    );
    tokio::time::timeout(
        Duration::from_secs(30),
        poll_until(&mut f.runtime, &mut f.client, |runtime, client| {
            assert_eq!(runtime.inventory_failure(f.key), None);
            transferred(client, start, coins, bag, 0)
        }),
    )
    .await
    .expect("move stack into bag");
    // A permanent byte-limit failure must release both reservations.
    // Retry exactly the same loaded bag after restoring the normal budget.
    // Creation can leave a V1 bag alongside its migrated V5 stack. Compare
    // the stored bytes directly, without guessing a legacy placement.
    let mut before = Vec::new();
    for id in [bag, coins] {
        before.push((
            id,
            f.runtime
                .bootstrap
                .store
                .load(id)
                .await
                .unwrap()
                .unwrap()
                .bytes,
        ));
    }
    let saves = f.runtime.saves.handle.clone();
    f.runtime.saves.handle = saves.with_test_valuable_limit(1);
    let rejected = f.client.messages.len();
    send_action(
        &mut f,
        3,
        GameActionType::GiveObjectRequest,
        &payload([npc, bag, 1]),
    );
    tokio::time::timeout(
        Duration::from_secs(30),
        poll_until(&mut f.runtime, &mut f.client, |_, client| {
            client.messages[rejected..].iter().any(|m| {
                GameEventEnvelope::decode(&m.bytes, 1024).is_ok_and(|event| {
                    event.event == GameEventType::InventoryServerSaveFailed
                        && event.payload.starts_with(&bag.to_le_bytes())
                })
            })
        }),
    )
    .await
    .expect("oversized hand-in releases player");
    assert!(
        f.runtime
            .npc_failure()
            .is_some_and(|s| s.contains("canceled before submission"))
    );
    assert!(
        !f.client.messages[rejected..]
            .iter()
            .any(|m| m.bytes == sound)
    );
    for (id, bytes) in before {
        assert!(
            f.runtime
                .online_saves
                .inventory_baseline(me.0, id)
                .is_some()
        );
        let row = f.runtime.bootstrap.store.load(id).await.unwrap().unwrap();
        assert_eq!(row.bytes, bytes);
    }
    f.runtime.saves.handle = saves;

    let start = f.client.messages.len();
    send_action(
        &mut f,
        4,
        GameActionType::GiveObjectRequest,
        &payload([npc, bag, 1]),
    );
    tokio::time::timeout(
        Duration::from_secs(30),
        poll_until(&mut f.runtime, &mut f.client, |runtime, client| {
            assert!(
                runtime
                    .npc_failure()
                    .is_none_or(|s| s.contains("canceled before submission"))
            );
            transferred(client, start, bag, npc, 1)
                && client.messages[start..]
                    .iter()
                    .any(|m| m.queue == 10 && m.bytes == sound)
                && client.messages[start..].iter().any(|m| {
                    if m.queue != 9
                        || !m
                            .bytes
                            .starts_with(&GameMessageOpcode::ServerMessage.0.to_le_bytes())
                    {
                        return false;
                    }
                    let mut reader = bace_wire::Reader::new(&m.bytes[4..]);
                    reader.string16(4096).is_ok_and(|text| text == chat) && reader.u32() == Ok(0)
                })
        }),
    )
    .await
    .expect("give loaded bag to NPC");
    let messages = &f.client.messages[start..];
    assert_eq!(messages.iter().filter(|m| m.bytes == sound).count(), 1);
    let removed = messages
        .iter()
        .filter(|m| {
            m.bytes
                .starts_with(&GameMessageOpcode::InventoryRemoveObject.0.to_le_bytes())
        })
        .map(|m| u32::from_le_bytes(m.bytes[4..8].try_into().unwrap()))
        .collect::<Vec<_>>();
    assert_eq!(removed, [bag]);
    for property in [5_u32, 20] {
        assert!(
            messages.iter().any(|m| m
                .bytes
                .starts_with(&GameMessageOpcode::PrivateUpdatePropertyInt.0.to_le_bytes())
                && m.bytes[5..9] == property.to_le_bytes()),
            "missing private Int {property}"
        );
    }
    for id in [bag, coins] {
        let row = f.runtime.bootstrap.store.load(id).await.unwrap().unwrap();
        let durable = ItemSaveV5::decode_or_migrate(&row.bytes, None).unwrap();
        assert_eq!(durable.placement, ItemPlacementV2::Removed);
        assert!(f.runtime.online_saves.item_baseline(id).is_none());
        assert!(
            !f.runtime
                .players
                .replication(me)
                .unwrap()
                .item_properties
                .contains_key(&EntityId(id))
        );
    }
    f.shutdown().await;
}

#[path = "handin_bag/worn.rs"]
mod worn;
