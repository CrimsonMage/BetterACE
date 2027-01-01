//! ACE 47edade3 Player_Inventory.cs:3208,3425–3440. A worn item can
//! be handed directly to a willing NPC without first moving it to a bag.
use super::*;

const HELD: u32 = 0x0100_0000;

fn event(client: &client::Client, start: usize, item: u32, kind: GameEventType) -> bool {
    client.messages[start..].iter().any(|m| {
        GameEventEnvelope::decode(&m.bytes, 1024).is_ok_and(|event| {
            event.event == kind && event.payload.starts_with(&item.to_le_bytes())
        })
    })
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn npc_worn_wand_handin_preserves_equipment_on_rollback_and_retires_on_success() {
    let (mut f, npc) = Box::pin(alcott_with_funds(vec![accept_all_record()], None)).await;
    let me = f.binding.actor;
    let wand = f
        .runtime
        .online_saves
        .inventory_baselines(me.0)
        .into_iter()
        .find(|row| row.entity.state.weenie_id == 12748)
        .unwrap()
        .entity
        .object_id;
    let payload = |fields: &[u32]| {
        fields
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect::<Vec<_>>()
    };
    // ACE Player_Inventory.cs:401–405,3427–3428 sends Pickup on dequip
    // and a containment event for the NPC when the whole item is given.
    let pickup = payload(&[GameMessageOpcode::PickupEvent.0, wand]);
    let removal = payload(&[GameMessageOpcode::InventoryRemoveObject.0, wand]);
    let sound = payload(&[GameMessageOpcode::Sound.0, npc, 0x8e, 1f32.to_bits()]);
    let start = f.client.messages.len();
    send_action(
        &mut f,
        2,
        GameActionType::GetAndWieldItem,
        &payload(&[wand, HELD]),
    );
    tokio::time::timeout(
        Duration::from_secs(30),
        poll_until(&mut f.runtime, &mut f.client, |runtime, client| {
            assert_eq!(runtime.inventory_failure(f.key), None);
            event(client, start, wand, GameEventType::WieldObject)
        }),
    )
    .await
    .expect("wield starter wand");
    let before = f
        .runtime
        .bootstrap
        .store
        .load(wand)
        .await
        .unwrap()
        .unwrap()
        .bytes;
    let equipped = ItemSaveV5::decode_or_migrate(&before, None).unwrap();
    assert!(
        matches!(equipped.placement,ItemPlacementV2::Contained{container,equipped:HELD,..} if container==me.0)
    );

    let saves = f.runtime.saves.handle.clone();
    f.runtime.saves.handle = saves.with_test_valuable_limit(1);
    let rejected = f.client.messages.len();
    let give = payload(&[npc, wand, 1]);
    send_action(&mut f, 3, GameActionType::GiveObjectRequest, &give);
    tokio::time::timeout(
        Duration::from_secs(30),
        poll_until(&mut f.runtime, &mut f.client, |_, client| {
            event(
                client,
                rejected,
                wand,
                GameEventType::InventoryServerSaveFailed,
            )
        }),
    )
    .await
    .expect("undersized save limit cancels worn hand-in");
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
    assert!(!transferred(&f.client, rejected, wand, npc, 0));
    assert!(!f.client.has_delete(wand, rejected));
    assert!(
        !f.client.messages[rejected..]
            .iter()
            .any(|m| m.bytes.starts_with(&pickup) || m.bytes == removal)
    );
    assert_eq!(
        f.runtime
            .bootstrap
            .store
            .load(wand)
            .await
            .unwrap()
            .unwrap()
            .bytes,
        before
    );
    assert_eq!(
        f.runtime
            .online_saves
            .inventory_baseline(me.0, wand)
            .unwrap()
            .placement,
        equipped.placement
    );
    assert!(
        f.runtime
            .players
            .replication(me)
            .unwrap()
            .item_properties
            .contains_key(&EntityId(wand))
    );

    f.runtime.saves.handle = saves;
    let start = f.client.messages.len();
    send_action(&mut f, 4, GameActionType::GiveObjectRequest, &give);
    tokio::time::timeout(
        Duration::from_secs(30),
        poll_until(&mut f.runtime, &mut f.client, |_, client| {
            assert!(!event(
                client,
                start,
                wand,
                GameEventType::InventoryServerSaveFailed
            ));
            transferred(client, start, wand, npc, 0)
                && client.messages[start..]
                    .iter()
                    .any(|m| m.bytes.starts_with(&pickup))
                && client.messages[start..]
                    .iter()
                    .any(|m| m.queue == 10 && m.bytes == sound)
        }),
    )
    .await
    .expect("retry transfers equipped wand to NPC");
    assert_eq!(
        f.client.messages[start..]
            .iter()
            .filter(|m| m.bytes == sound)
            .count(),
        1
    );
    assert!(
        !f.client.messages[start..]
            .iter()
            .any(|m| m.bytes == removal)
    );
    let after = f.runtime.bootstrap.store.load(wand).await.unwrap().unwrap();
    assert_eq!(
        ItemSaveV5::decode_or_migrate(&after.bytes, None)
            .unwrap()
            .placement,
        ItemPlacementV2::Removed
    );
    assert!(f.runtime.online_saves.item_baseline(wand).is_none());
    assert!(
        !f.runtime
            .players
            .replication(me)
            .unwrap()
            .item_properties
            .contains_key(&EntityId(wand))
    );
    f.shutdown().await;
}
