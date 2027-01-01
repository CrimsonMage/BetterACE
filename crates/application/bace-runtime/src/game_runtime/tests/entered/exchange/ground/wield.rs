//! ACE 47edade3 Player_Inventory.cs:1620–1630,1854 and Creature_Equipment.cs:334.
//! The cursed coin has distinguishable direct messages in both categories.
use super::*;

const COIN: u32 = 27435;
const HELD: u32 = 0x0100_0000;

fn broadcasts(c: &client::Client, start: usize) -> Vec<usize> {
    let expected = [
        "The snake wraps itself around your fingers, preventing you from dropping the coin.",
        r#""You cannot discard my curse so easily. You are charged with a mission to help those in need and I will see that you fulfill it.""#,
        "A small green snake which is coiled around the coin grips it covetously and flicks its tongue at you.",
        r#""My coin will not fulfill the ache of wretched greed. My curse on those who take my coin and mistake that ache with need.""#,
    ].map(|text| bace_wire::ChatMessage::System {
        text: text.into(),
        chat_type: bace_wire::ChatMessageType::Broadcast as u32,
    }.encode().unwrap());
    c.messages[start..]
        .iter()
        .filter(|m| m.queue == 9)
        .filter_map(|m| expected.iter().position(|bytes| m.bytes == *bytes))
        .collect()
}

// The real coin is attuned. Use a private pack override for this transfer
// test, leaving slot, model, quantities and all authored emotes intact.
fn transferable_coin() -> bace_storage_codec::PackRecord {
    use bace_storage_codec::{PackKey, PackLookup, PackRecord};
    let path = PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let generation = bace_storage_codec::load_manifest(&path, Default::default())
        .unwrap()
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    let key = PackKey {
        namespace: 1,
        id: COIN.into(),
    };
    let PackLookup::Record(row) = generation.lookup(key).unwrap() else {
        panic!("missing coin")
    };
    let mut coin = bace_content_tools::decode(row.bytes()).unwrap();
    assert!(
        coin.properties
            .ints
            .iter()
            .any(|p| p.id == 114 && p.value == 1)
    );
    coin.properties.ints.retain(|p| !matches!(p.id, 33 | 114));
    PackRecord {
        key,
        schema: 1,
        value: Some(bace_content_tools::compile_template(&coin).unwrap()),
    }
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn two_players_wield_ground_coin_without_bag_transfer() {
    Box::pin(direct_wield(COIN)).await;
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn two_players_wield_ground_training_wand() {
    Box::pin(direct_wield(12748)).await;
}

async fn direct_wield(template: u32) {
    let mut f = if template == COIN {
        Box::pin(fixture_with_trade_funds(vec![transferable_coin()], 0, COIN)).await
    } else {
        Box::pin(fixture()).await
    };
    let me = f.binding.actor;
    let item = f
        .runtime
        .online_saves
        .inventory_baselines(me.0)
        .into_iter()
        .find(|i| i.entity.state.weenie_id == template)
        .unwrap()
        .entity
        .object_id;
    let ready = action(1, A::LoginComplete, &[]);
    f.client.send_message_on_queue(&f.runtime, f.key, 3, &ready);
    poll_until(&mut f.runtime, &mut f.client, |r, c| {
        c.has_create(item, 0)
            && r.visibility
                .service
                .test_accepted_view(me)
                .is_some_and(|v| v.grounded && !v.held)
    })
    .await;
    let start = f.client.messages.len();
    f.client
        .send_message_on_queue(&f.runtime, f.key, 3, &action(2, A::DropItem, &[item]));
    tokio::time::timeout(
        Duration::from_secs(35),
        poll_until(&mut f.runtime, &mut f.client, |r, c| {
            assert_eq!(r.inventory_failure(f.key), None);
            placed(c, start, E::InventoryPutObjectIn3D, item)
        }),
    )
    .await
    .expect("drop the item");
    let pos = pose(&f.runtime, item, template).await;
    let (mut second, key, other, _, _) =
        Box::pin(inventory::enter_second_player(&mut f, false)).await;
    second.send_message_on_queue(&f.runtime, key, 3, &ready);
    poll_until_pair(&mut f.runtime, &mut f.client, &mut second, |r, _, c| {
        c.has_create(item, 0)
            && r.visibility
                .service
                .test_accepted_view(other)
                .is_some_and(|v| v.grounded && !v.held)
    })
    .await;
    assert_create(&second, 0, item, &pos);
    let a = f.client.messages.len();
    let b = second.messages.len();
    second.send_message_on_queue(
        &f.runtime,
        key,
        3,
        &action(2, A::GetAndWieldItem, &[item, 1]),
    );
    tokio::time::timeout(
        Duration::from_secs(35),
        poll_until_pair(&mut f.runtime, &mut f.client, &mut second, |_, _, c| {
            placed(c, b, E::InventoryServerSaveFailed, item)
        }),
    )
    .await
    .unwrap_or_else(|_| {
        panic!(
            "invalid slot failed to reply: {:?}",
            f.runtime.inventory_failure(key)
        )
    });
    assert_eq!(pose(&f.runtime, item, template).await, pos);
    assert!(!f.client.has_delete(item, a) && !second.has_delete(item, b));
    assert!(broadcasts(&second, b).is_empty());
    let b = second.messages.len();
    second.send_message_on_queue(
        &f.runtime,
        key,
        3,
        &action(3, A::GetAndWieldItem, &[item, HELD]),
    );
    let parent = [M::ParentEvent.0, other.0, item, 1, 1]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect::<Vec<_>>();
    let attached = |c: &client::Client, i: usize| {
        c.messages[i..]
            .iter()
            .any(|m| m.queue == 10 && m.bytes.starts_with(&parent))
    };
    tokio::time::timeout(
        Duration::from_secs(35),
        poll_until_pair(&mut f.runtime, &mut f.client, &mut second, |r, c, d| {
            assert!(
                !placed(d, b, E::InventoryServerSaveFailed, item),
                "valid wield rejected: {:?}",
                r.inventory_failure(key)
            );
            placed(d, b, E::WieldObject, item)
                && c.has_delete(item, a)
                && c.has_create(item, a)
                && sound(c, a, other.0, 0x8f)
                && sound(d, b, other.0, 0x8f)
                && attached(c, a)
                && attached(d, b)
        }),
    )
    .await
    .unwrap_or_else(|_|panic!("wield failure {:?}, event {:?}, observer delete/create {:?}, sounds {:?}, parents {:?}",
        f.runtime.inventory_failure(key),event(&second,b,E::WieldObject),
        (f.client.has_delete(item,a),f.client.has_create(item,a)),
        (sound(&f.client,a,other.0,0x8f),sound(&second,b,other.0,0x8f)),
        (attached(&f.client,a),attached(&second,b))));
    let header = [M::ObjectDelete.0.to_le_bytes(), item.to_le_bytes()].concat();
    let deleted = f
        .client
        .messages
        .iter()
        .rposition(|m| m.bytes.starts_with(&header))
        .unwrap();
    assert!(
        f.client.has_create(item, deleted + 1),
        "the attached child must outlive the ground object"
    );
    assert_eq!(
        event(&second, b, E::WieldObject).unwrap(),
        [item.to_le_bytes(), HELD.to_le_bytes()].concat()
    );
    assert!(!placed(&second, b, E::InventoryPutObjInContainer, item));
    assert!(!second.has_delete(item, b) && !second.has_create(item, b));
    if template == COIN {
        assert_eq!(broadcasts(&second, b), [0, 1, 2, 3]);
    }
    assert!(broadcasts(&f.client, a).is_empty());
    let row = f.runtime.bootstrap.store.load(item).await.unwrap().unwrap();
    let saved = ItemSaveV5::decode_or_migrate(&row.bytes, None).unwrap();
    assert!(
        matches!(saved.placement,ItemPlacementV2::Contained {container,equipped:HELD,..} if container==other.0)
    );
    assert_eq!(
        f.runtime.online_saves.item_baseline(item).unwrap().0,
        other.0
    );
    second.disconnect(&f.runtime, key);
    poll_until_pair(&mut f.runtime, &mut f.client, &mut second, |r, _, _| {
        !r.sessions.contains_key(&key)
    })
    .await;
    drop(second);
    f.shutdown().await;
}
