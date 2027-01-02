//! ACE Player_Inventory.cs 1067–1095 and 1437–1448. Exercise both owners
//! across a real UDP visibility boundary, including late entry.
#[path = "ground/bag.rs"]
mod bag;
#[path = "ground/wield.rs"]
mod wield;
use super::*;
use bace_wire::opcode::GameMessageOpcode as M;
use std::time::Duration;

fn assert_create(client: &client::Client, start: usize, item: u32, pos: &bace_content::Position) {
    let header = [M::ObjectCreate.0.to_le_bytes(), item.to_le_bytes()].concat();
    let creates = client.messages[start..]
        .iter()
        .filter(|m| m.queue == 10 && m.bytes.starts_with(&header))
        .collect::<Vec<_>>();
    assert_eq!(creates.len(), 1, "one ground create");
    let position = [
        pos.obj_cell_id.to_le_bytes(),
        pos.position_x.to_le_bytes(),
        pos.position_y.to_le_bytes(),
        pos.position_z.to_le_bytes(),
    ]
    .concat();
    assert!(
        creates[0]
            .bytes
            .windows(position.len())
            .any(|window| window == position),
        "ground object must carry the accepted cell and coordinates"
    );
}

// ACE.Entity/Enum/Sound.cs 148–149 and GameMessageSound.cs.
fn sound(c: &client::Client, start: usize, actor: u32, effect: u32) -> bool {
    let bytes = [
        0xf750u32.to_le_bytes(),
        actor.to_le_bytes(),
        effect.to_le_bytes(),
        1f32.to_le_bytes(),
    ]
    .concat();
    c.messages[start..]
        .iter()
        .any(|m| m.queue == 10 && m.bytes == bytes)
}

fn placed(c: &client::Client, start: usize, kind: E, item: u32) -> bool {
    event(c, start, kind).is_some_and(|p| p.starts_with(&item.to_le_bytes()))
}

async fn pose(runtime: &GameRuntime, item: u32, template: u32) -> bace_content::Position {
    let row = runtime.bootstrap.store.load(item).await.unwrap().unwrap();
    let saved = ItemSaveV5::decode_or_migrate(&row.bytes, None).unwrap();
    assert_eq!(saved.entity.state.weenie_id, template);
    assert!(runtime.online_saves.item_baseline(item).is_none());
    match &saved.placement {
        ItemPlacementV2::World(pos) => pos.clone(),
        _ => panic!("missing world placement"),
    }
}

async fn deadline(runtime: &GameRuntime, item: u32) -> Option<u64> {
    let row = runtime.bootstrap.store.load(item).await.unwrap().unwrap();
    let saved = ItemSaveV5::decode_or_migrate(&row.bytes, None).unwrap();
    crate::game_inventory::ground::deadline(item, &saved.entity.state)
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn two_players_observe_drop_pickup_and_late_entry() {
    let mut f = Box::pin(fixture_with_trade_funds(vec![], 0, 273)).await;
    let me = f.binding.actor;
    let item = f
        .runtime
        .online_saves
        .inventory_baselines(me.0)
        .into_iter()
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
            placed(c, start, E::InventoryPutObjectIn3D, item) && sound(c, start, me.0, 0x90)
        }),
    )
    .await
    .expect("dropper receives move-to-world");
    let pos = pose(&f.runtime, item, 273).await;
    let first_due = deadline(&f.runtime, item).await.unwrap();
    assert!(
        !f.runtime
            .players
            .replication(me)
            .unwrap()
            .item_properties
            .contains_key(&EntityId(item))
    );
    let (mut second, key, other, _, _) =
        Box::pin(inventory::enter_second_player(&mut f, false)).await;
    second.send_message_on_queue(&f.runtime, key, 3, &ready);
    tokio::time::timeout(
        Duration::from_secs(30),
        poll_until_pair(&mut f.runtime, &mut f.client, &mut second, |_, _, c| {
            c.has_create(item, 0)
        }),
    )
    .await
    .expect("late entrant sees ground item");
    assert!(
        !f.client.has_create(item, start),
        "dropper already owns item"
    );
    assert_create(&second, 0, item, &pos);
    poll_until_pair(&mut f.runtime, &mut f.client, &mut second, |r, _, _| {
        r.visibility
            .service
            .test_accepted_view(other)
            .is_some_and(|v| v.grounded && !v.held)
    })
    .await;
    let a = f.client.messages.len();
    let b = second.messages.len();
    second.send_message_on_queue(
        &f.runtime,
        key,
        3,
        &action(2, A::PutItemInContainer, &[item, other.0, 0]),
    );
    tokio::time::timeout(
        Duration::from_secs(35),
        poll_until_pair(&mut f.runtime, &mut f.client, &mut second, |r, c, d| {
            assert_eq!(r.inventory_failure(key), None);
            c.has_delete(item, a)
                && placed(d, b, E::InventoryPutObjInContainer, item)
                && sound(c, a, other.0, 0x8f)
                && sound(d, b, other.0, 0x8f)
        }),
    )
    .await
    .expect("other player picks up and first observer sees removal");
    assert!(
        !second.has_create(item, b),
        "picker already knows visible root"
    );
    assert_stack(&f.runtime, item, other.0, 100).await;
    assert_eq!(deadline(&f.runtime, item).await, None);
    let ready_at = std::time::Instant::now() + Duration::from_secs(2);
    poll_until_pair(&mut f.runtime, &mut f.client, &mut second, |_, _, _| {
        std::time::Instant::now() >= ready_at
    })
    .await;
    poll_until_pair(&mut f.runtime, &mut f.client, &mut second, |r, _, _| {
        r.visibility
            .service
            .test_accepted_view(other)
            .is_some_and(|v| v.grounded && !v.held)
    })
    .await;
    assert!(!second.has_delete(item, b), "picker retains object in bag");
    let a = f.client.messages.len();
    let b = second.messages.len();
    second.send_message_on_queue(&f.runtime, key, 3, &action(3, A::DropItem, &[item]));
    tokio::time::timeout(
        Duration::from_secs(35),
        poll_until_pair(&mut f.runtime, &mut f.client, &mut second, |r, c, d| {
            assert_eq!(r.inventory_failure(key), None);
            c.has_create(item, a)
                && placed(d, b, E::InventoryPutObjectIn3D, item)
                && sound(c, a, other.0, 0x90)
                && sound(d, b, other.0, 0x90)
        }),
    )
    .await
    .expect("nearby observer sees new drop");
    assert!(!second.has_create(item, b), "second dropper retains item");
    assert!(deadline(&f.runtime, item).await.unwrap() > first_due);
    assert_create(&f.client, a, item, &pose(&f.runtime, item, 273).await);
    poll_until_pair(&mut f.runtime, &mut f.client, &mut second, |r, _, _| {
        r.visibility
            .service
            .test_accepted_view(other)
            .is_some_and(|v| v.grounded && !v.held)
    })
    .await;
    let a = f.client.messages.len();
    let b = second.messages.len();
    f.client.send_message_on_queue(
        &f.runtime,
        f.key,
        3,
        &action(3, A::PutItemInContainer, &[item, me.0, 0]),
    );
    tokio::time::timeout(
        Duration::from_secs(35),
        poll_until_pair(&mut f.runtime, &mut f.client, &mut second, |r, c, d| {
            assert_eq!(r.inventory_failure(f.key), None);
            d.has_delete(item, b)
                && placed(c, a, E::InventoryPutObjInContainer, item)
                && sound(c, a, me.0, 0x8f)
                && sound(d, b, me.0, 0x8f)
        }),
    )
    .await
    .expect("first player recovers item and second observer sees removal");
    assert!(
        !f.client.has_delete(item, a),
        "picker retains object in bag"
    );
    assert!(
        !f.client.has_create(item, a),
        "returning picker knows visible root"
    );
    assert!(
        !f.runtime
            .players
            .replication(other)
            .unwrap()
            .item_properties
            .contains_key(&EntityId(item))
    );
    assert_stack(&f.runtime, item, me.0, 100).await;
    // Both sessions request the same stack before either sees a reply.
    let ready_at = std::time::Instant::now() + Duration::from_secs(2);
    poll_until_pair(&mut f.runtime, &mut f.client, &mut second, |r, _, _| {
        std::time::Instant::now() >= ready_at
            && [me, other].into_iter().all(|actor| {
                r.visibility
                    .service
                    .test_accepted_view(actor)
                    .is_some_and(|v| v.grounded && !v.held)
            })
    })
    .await;
    let a = f.client.messages.len();
    let b = second.messages.len();
    f.client
        .send_message_on_queue(&f.runtime, f.key, 3, &action(4, A::DropItem, &[item]));
    tokio::time::timeout(
        Duration::from_secs(35),
        poll_until_pair(&mut f.runtime, &mut f.client, &mut second, |_, c, d| {
            placed(c, a, E::InventoryPutObjectIn3D, item) && d.has_create(item, b)
        }),
    )
    .await
    .expect("third drop visible to both players");
    let ready_at = std::time::Instant::now() + Duration::from_secs(2);
    poll_until_pair(&mut f.runtime, &mut f.client, &mut second, |_, _, _| {
        std::time::Instant::now() >= ready_at
    })
    .await;
    let a = f.client.messages.len();
    let b = second.messages.len();
    f.client.send_message_on_queue(
        &f.runtime,
        f.key,
        3,
        &action(5, A::PutItemInContainer, &[item, me.0, 0]),
    );
    second.send_message_on_queue(
        &f.runtime,
        key,
        3,
        &action(4, A::PutItemInContainer, &[item, other.0, 0]),
    );
    let acquired =
        |c: &client::Client, start| placed(c, start, E::InventoryPutObjInContainer, item);
    let rejected = |c: &client::Client, start| {
        placed(c, start, E::InventoryServerSaveFailed, item) && c.has_delete(item, start)
    };
    tokio::time::timeout(
        Duration::from_secs(35),
        poll_until_pair(&mut f.runtime, &mut f.client, &mut second, |_, c, d| {
            (acquired(c, a) && rejected(d, b)) || (rejected(c, a) && acquired(d, b))
        }),
    )
    .await
    .expect("one placement and one rejection for the disputed stack");
    assert_ne!(acquired(&f.client, a), acquired(&second, b));
    let winner = if acquired(&f.client, a) { me } else { other };
    assert_stack(&f.runtime, item, winner.0, 100).await;
    for actor in [me, other] {
        assert_eq!(
            f.runtime
                .online_saves
                .inventory_baseline(actor.0, item)
                .is_some(),
            actor == winner
        );
    }
    second.disconnect(&f.runtime, key);
    poll_until_pair(&mut f.runtime, &mut f.client, &mut second, |r, _, _| {
        !r.sessions.contains_key(&key)
    })
    .await;
    drop(second);
    f.shutdown().await;
}
