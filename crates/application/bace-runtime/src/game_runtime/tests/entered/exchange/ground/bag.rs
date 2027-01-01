//! ACE 47edade3 Player_Inventory: a ground bag has one visible body.
//! On acquisition ViewContents and the children's descriptions go privately
//! to the new owner, including when the previous owner gets the bag back.
use super::*;

struct Peer<'a> {
    client: &'a mut client::Client,
    key: SessionKey,
    actor: EntityId,
    sequence: u32,
}
impl Peer<'_> {
    fn send(&mut self, runtime: &GameRuntime, opcode: A, fields: &[u32]) {
        self.client.send_message_on_queue(
            runtime,
            self.key,
            3,
            &action(self.sequence, opcode, fields),
        );
        self.sequence += 1;
    }
}

async fn saved(runtime: &GameRuntime, item: u32) -> ItemSaveV5 {
    let row = runtime.bootstrap.store.load(item).await.unwrap().unwrap();
    ItemSaveV5::decode_or_migrate(&row.bytes, None).unwrap()
}

async fn assert_child(runtime: &GameRuntime, bag: u32, coins: u32) {
    let saved = saved(runtime, coins).await;
    assert!(
        matches!(saved.placement, ItemPlacementV2::Contained {container, equipped: 0, pack_slot: false, slot: 0} if container == bag)
    );
    assert_eq!(saved.entity.state.weenie_id, 273);
    assert!(
        saved
            .entity
            .state
            .properties
            .ints
            .iter()
            .any(|p| p.id == 12 && p.value == 100)
    );
}

async fn pass(
    runtime: &mut GameRuntime,
    from: &mut Peer<'_>,
    to: &mut Peer<'_>,
    bag: u32,
    coins: u32,
) {
    let drop_start = from.client.messages.len();
    let watch_start = to.client.messages.len();
    from.send(runtime, A::DropItem, &[bag]);
    tokio::time::timeout(
        Duration::from_secs(35),
        poll_until_pair(runtime, from.client, to.client, |r, a, b| {
            assert_eq!(r.inventory_failure(from.key), None);
            placed(a, drop_start, E::InventoryPutObjectIn3D, bag) && b.has_create(bag, watch_start)
        }),
    )
    .await
    .expect("one visible ground bag");
    let root = saved(runtime, bag).await;
    let ItemPlacementV2::World(ref position) = root.placement else {
        panic!("bag must be on ground")
    };
    assert_create(to.client, watch_start, bag, position);
    assert!(!from.client.has_create(bag, drop_start));
    assert!(!to.client.has_create(coins, watch_start));
    assert_child(runtime, bag, coins).await;
    for id in [bag, coins] {
        assert!(runtime.online_saves.item_baseline(id).is_none());
    }
    let pickup_start = to.client.messages.len();
    to.send(runtime, A::PutItemInContainer, &[bag, to.actor.0, 0]);
    tokio::time::timeout(
        Duration::from_secs(35),
        poll_until_pair(runtime, from.client, to.client, |r, a, b| {
            assert_eq!(r.inventory_failure(to.key), None);
            a.has_delete(bag, drop_start)
                && placed(b, pickup_start, E::InventoryPutObjInContainer, bag)
                && event(b, pickup_start, E::ViewContents).is_some()
        }),
    )
    .await
    .expect("bag removal, private placement and contents");
    // Let the pickup motion and all reliable output finish before re-dropping.
    let ready_at = std::time::Instant::now() + Duration::from_secs(2);
    poll_until_pair(runtime, from.client, to.client, |r, _, _| {
        std::time::Instant::now() >= ready_at
            && r.visibility
                .service
                .test_accepted_view(to.actor)
                .is_some_and(|v| v.grounded && !v.held)
    })
    .await;
    let contents = event(to.client, pickup_start, E::ViewContents).unwrap();
    assert_eq!(&contents[..4], &bag.to_le_bytes());
    assert_eq!(&contents[8..12], &coins.to_le_bytes());
    assert!(!to.client.has_delete(bag, pickup_start));
    assert!(
        to.client.has_create(coins, pickup_start),
        "missing private child description"
    );
    assert!(
        matches!(saved(runtime, bag).await.placement, ItemPlacementV2::Contained {container, pack_slot:true, equipped:0,..} if container == to.actor.0)
    );
    assert_child(runtime, bag, coins).await;
    for id in [bag, coins] {
        assert_eq!(
            runtime.online_saves.item_baseline(id).unwrap().0,
            to.actor.0
        );
        assert!(
            runtime
                .players
                .replication(to.actor)
                .unwrap()
                .item_properties
                .contains_key(&EntityId(id))
        );
        assert!(
            !runtime
                .players
                .replication(from.actor)
                .unwrap()
                .item_properties
                .contains_key(&EntityId(id)),
            "old owner retained sequences for {id:#x}"
        );
    }
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn two_players_swap_bag_and_nested_stack_on_ground_twice() {
    let mut f = Box::pin(fixture_with_trade_funds(vec![], 0, 273)).await;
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
    drop(items);
    let ready = action(1, A::LoginComplete, &[]);
    f.client.send_message_on_queue(&f.runtime, f.key, 3, &ready);
    poll_until(&mut f.runtime, &mut f.client, |r, c| {
        c.has_create(bag, 0)
            && r.visibility
                .service
                .test_accepted_view(me)
                .is_some_and(|v| v.grounded && !v.held)
    })
    .await;
    let start = f.client.messages.len();
    f.client.send_message_on_queue(
        &f.runtime,
        f.key,
        3,
        &action(2, A::PutItemInContainer, &[coins, bag, 0]),
    );
    poll_until(&mut f.runtime, &mut f.client, |r, c| {
        assert_eq!(r.inventory_failure(f.key), None);
        placed(c, start, E::InventoryPutObjInContainer, coins)
    })
    .await;
    assert_child(&f.runtime, bag, coins).await;
    let (mut second, key, other, _, _) =
        Box::pin(inventory::enter_second_player(&mut f, false)).await;
    second.send_message_on_queue(&f.runtime, key, 3, &ready);
    poll_until_pair(&mut f.runtime, &mut f.client, &mut second, |r, _, _| {
        r.visibility
            .service
            .test_accepted_view(other)
            .is_some_and(|v| v.grounded && !v.held)
    })
    .await;
    let mut first = Peer {
        client: &mut f.client,
        key: f.key,
        actor: me,
        sequence: 3,
    };
    let mut other = Peer {
        client: &mut second,
        key,
        actor: other,
        sequence: 2,
    };
    pass(&mut f.runtime, &mut first, &mut other, bag, coins).await;
    pass(&mut f.runtime, &mut other, &mut first, bag, coins).await;
    second.disconnect(&f.runtime, key);
    poll_until_pair(&mut f.runtime, &mut f.client, &mut second, |r, _, _| {
        !r.sessions.contains_key(&key)
    })
    .await;
    drop(second);
    f.shutdown().await;
}
