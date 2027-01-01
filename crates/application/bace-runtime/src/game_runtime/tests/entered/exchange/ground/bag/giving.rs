//! ACE Player_Inventory.cs:3238–3257,3329–3359, Player_Trade.cs:238–265.
//! Two ordinary authenticated sessions, SQLite ownership, no client teleport.
use super::*;
use bace_replication::SequenceKind as K;

fn control(runtime: &mut GameRuntime, peer: &mut Peer<'_>, motion: u32) {
    let view = runtime
        .visibility
        .service
        .test_accepted_view(peer.actor)
        .unwrap();
    let (sin, cos) = (view.heading_radians * 0.5).sin_cos();
    let mut payload = bace_wire::Writer::new();
    payload.u32(4);
    payload.u32(motion);
    bace_wire::WirePosition {
        cell: view.cell,
        origin: view.position,
        rotation: [cos, 0., 0., sin],
    }
    .write(&mut payload);
    let replica = runtime.players.replication(peer.actor).unwrap();
    for kind in [
        K::ObjectInstance,
        K::ObjectServerControl,
        K::ObjectTeleport,
        K::ObjectForcePosition,
    ] {
        payload.u16(replica.properties.current(kind, 0));
    }
    payload.bytes(&[1, 0, 0, 0]);
    let request = bace_wire::GameActionEnvelope {
        sequence: peer.sequence,
        action: A::MoveToState,
        payload: &payload.into_bytes(),
    }
    .encode(1024)
    .unwrap();
    peer.sequence += 1;
    peer.client
        .send_message_on_queue(runtime, peer.key, 3, &request);
}

fn distance(runtime: &GameRuntime, first: EntityId, second: EntityId) -> f32 {
    let [a, b] = [first, second].map(|id| {
        runtime
            .visibility
            .service
            .test_accepted_view(id)
            .unwrap()
            .position
    });
    (a[0] - b[0]).hypot(a[1] - b[1])
}

// A starter item may still have its original V1 save. Compare the exact
// bytes for operations that must not even trigger placement migration.
async fn bytes(runtime: &GameRuntime, item: u32) -> Vec<u8> {
    runtime
        .bootstrap
        .store
        .load(item)
        .await
        .unwrap()
        .unwrap()
        .bytes
        .to_vec()
}

async fn untouched_bag(
    runtime: &GameRuntime,
    owner: EntityId,
    bag: u32,
    coins: u32,
    before: Vec<u8>,
) {
    assert_eq!(bytes(runtime, bag).await, before);
    assert_child(runtime, bag, coins).await;
    for id in [bag, coins] {
        assert_eq!(runtime.online_saves.item_baseline(id).unwrap().0, owner.0);
    }
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn player_give_walks_to_recipient_and_manual_control_cancels_before_transfer() {
    let (mut f, mut second, key, other, bag, coins) = Box::pin(loaded_bag()).await;
    let me = f.binding.actor;
    let runtime = &mut f.runtime;
    let before = bytes(runtime, bag).await;
    let mut a = Peer {
        client: &mut f.client,
        key: f.key,
        actor: me,
        sequence: 3,
    };
    let mut b = Peer {
        client: &mut second,
        key,
        actor: other,
        sequence: 2,
    };
    b.send(runtime, A::SetSingleCharacterOption, &[6, 1]);
    control(runtime, &mut b, 0x4500_0005);
    tokio::time::timeout(
        Duration::from_secs(10),
        poll_until_pair(runtime, a.client, b.client, |r, _, _| {
            distance(r, me, other) > 4.
        }),
    )
    .await
    .expect("recipient walked away");
    control(runtime, &mut b, 0x4100_0003);
    let start = a.client.messages.len();
    let give = [other.0, bag, 1];
    let initial = distance(runtime, me, other);
    a.send(runtime, A::GiveObjectRequest, &give);
    tokio::time::timeout(
        Duration::from_secs(10),
        poll_until_pair(runtime, a.client, b.client, |r, c, _| {
            assert_eq!(event(c, start, E::InventoryServerSaveFailed), None);
            distance(r, me, other) < initial - 0.2
        }),
    )
    .await
    .expect("giver followed server movement");
    control(runtime, &mut a, 0x4100_0003);
    poll_until_pair(runtime, a.client, b.client, |_, c, _| {
        assert!(!c.has_delete(bag, start));
        placed(c, start, E::InventoryServerSaveFailed, bag)
    })
    .await;
    assert_eq!(
        event(a.client, start, E::InventoryServerSaveFailed).unwrap(),
        [bag.to_le_bytes(), 0x36u32.to_le_bytes()].concat()
    );
    untouched_bag(runtime, me, bag, coins, before).await;
    assert!(distance(runtime, me, other) > 2.);
    let start = a.client.messages.len();
    let target = b.client.messages.len();
    a.send(runtime, A::GiveObjectRequest, &give);
    poll_until_pair(runtime, a.client, b.client, |_, c, d| {
        assert_eq!(event(c, start, E::InventoryServerSaveFailed), None);
        c.has_delete(bag, start) && d.has_create(coins, target)
    })
    .await;
    assert!(distance(runtime, me, other) < 2.);
    check_owners(runtime, other, me, bag, coins).await;
    b.client.disconnect(runtime, key);
    poll_until_pair(runtime, a.client, b.client, |r, _, _| {
        !r.sessions.contains_key(&key)
    })
    .await;
    f.shutdown().await;
}

const HELD: u32 = 0x0100_0000;
async fn wield(
    runtime: &mut GameRuntime,
    owner: &mut Peer<'_>,
    observer: &mut Peer<'_>,
    item: u32,
) {
    let start = owner.client.messages.len();
    let watch = observer.client.messages.len();
    owner.send(runtime, A::GetAndWieldItem, &[item, HELD]);
    tokio::time::timeout(
        Duration::from_secs(15),
        poll_until_pair(runtime, owner.client, observer.client, |r, c, d| {
            assert_eq!(
                event(c, start, E::InventoryServerSaveFailed),
                None,
                "{:?}",
                r.inventory_failure(owner.key)
            );
            placed(c, start, E::WieldObject, item) && d.has_create(item, watch)
        }),
    )
    .await
    .expect("wearer and observer see wielded wand");
    assert!(
        matches!(saved(runtime,item).await.placement,ItemPlacementV2::Contained{container,equipped:HELD,..} if container==owner.actor.0)
    );
}

fn carried(runtime: &GameRuntime, item: u32, actor: EntityId) {
    let (owner, row) = runtime.online_saves.item_baseline(item).unwrap();
    assert_eq!(owner, actor.0);
    assert!(
        matches!(row.placement,ItemPlacementV2::Contained{container,equipped:0,..} if container==actor.0)
    );
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn direct_equipped_give_then_equipped_trade_back() {
    let (mut f, mut second, key, other, bag, coins) = Box::pin(loaded_bag()).await;
    let me = f.binding.actor;
    let runtime = &mut f.runtime;
    let before = bytes(runtime, bag).await;
    let item = runtime
        .online_saves
        .inventory_baselines(me.0)
        .into_iter()
        .find(|i| i.entity.state.weenie_id == 12748)
        .unwrap()
        .entity
        .object_id;
    let mut a = Peer {
        client: &mut f.client,
        key: f.key,
        actor: me,
        sequence: 3,
    };
    let mut b = Peer {
        client: &mut second,
        key,
        actor: other,
        sequence: 2,
    };
    b.send(runtime, A::SetSingleCharacterOption, &[6, 1]);
    b.send(runtime, A::SetSingleCharacterOption, &[3, 0]);
    wield(runtime, &mut a, &mut b, item).await;
    let from = a.client.messages.len();
    let to = b.client.messages.len();
    a.send(runtime, A::GiveObjectRequest, &[other.0, item, 1]);
    tokio::time::timeout(
        Duration::from_secs(20),
        poll_until_pair(runtime, a.client, b.client, |r, c, d| {
            assert_eq!(
                event(c, from, E::InventoryServerSaveFailed),
                None,
                "gift failed {:?}",
                r.inventory_failure(a.key)
            );
            c.has_delete(item, from) && placed(d, to, E::InventoryPutObjInContainer, item)
        }),
    )
    .await
    .expect("gift handoff");
    carried(runtime, item, other);
    assert!(
        matches!(saved(runtime,item).await.placement,ItemPlacementV2::Contained{container,equipped:0,..} if container==other.0)
    );
    wield(runtime, &mut b, &mut a, item).await;
    let from = a.client.messages.len();
    let to = b.client.messages.len();
    a.send(runtime, A::OpenTradeNegotiations, &[other.0]);
    poll_until_pair(runtime, a.client, b.client, |_, c, d| {
        event(c, from, E::RegisterTrade).is_some() && event(d, to, E::RegisterTrade).is_some()
    })
    .await;
    let equipped = bytes(runtime, item).await;
    let mut reset = false;
    let (from, to) = loop {
        let from = a.client.messages.len();
        let to = b.client.messages.len();
        b.send(runtime, A::AddToTrade, &[item, 0]);
        tokio::time::timeout(
            Duration::from_secs(15),
            poll_until_pair(runtime, a.client, b.client, |_, c, d| {
                assert_eq!(event(d, to, E::TradeFailure), None);
                placed(c, from, E::AddToTrade, item) && placed(d, to, E::AddToTrade, item)
            }),
        )
        .await
        .expect("both peers see equipped offer");
        if reset {
            break (from, to);
        }
        a.send(runtime, A::ResetTrade, &[]);
        poll_until_pair(runtime, a.client, b.client, |_, c, d| {
            event(c, from, E::ResetTrade).is_some() && event(d, to, E::ResetTrade).is_some()
        })
        .await;
        assert!(!a.client.has_delete(item, from));
        assert!(!b.client.has_delete(item, to));
        assert_eq!(bytes(runtime, item).await, equipped);
        reset = true;
    };
    let accept = [other.0, 0, 0, 0, me.0, 1, 1];
    a.send(runtime, A::AcceptTrade, &accept);
    poll_until_pair(runtime, a.client, b.client, |_, _, d| {
        event(d, to, E::AcceptTrade).is_some()
    })
    .await;
    assert!(
        matches!(saved(runtime,item).await.placement,ItemPlacementV2::Contained{container,equipped:HELD,..} if container==other.0)
    );
    b.send(runtime, A::AcceptTrade, &accept);
    tokio::time::timeout(
        Duration::from_secs(20),
        poll_until_pair(runtime, a.client, b.client, |_, c, d| {
            // Queue 10 deletion and queue 9 events can arrive in either order.
            event(c, from, E::ResetTrade).is_some()
                && event(d, to, E::ResetTrade).is_some()
                && placed(c, from, E::InventoryPutObjInContainer, item)
                && d.has_delete(item, to)
        }),
    )
    .await
    .expect("both parties complete trade");
    carried(runtime, item, me);
    assert!(
        matches!(saved(runtime,item).await.placement,ItemPlacementV2::Contained{container,equipped:0,..} if container==me.0)
    );
    untouched_bag(runtime, me, bag, coins, before).await;
    b.client.disconnect(runtime, key);
    poll_until_pair(runtime, a.client, b.client, |r, _, _| {
        !r.sessions.contains_key(&key)
    })
    .await;
    f.shutdown().await;
}

// ACE Player_Inventory.cs:3281–3285 applies in both directions, even if
// the target would otherwise allow gifts. Only the offline fixture's
// heritage changes. Ownership and client inputs follow the ordinary path.
#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn olthoi_gift_refusal_applies_to_sender_and_receiver() {
    let mut f = Box::pin(fixture_with_region_preload(
        vec![],
        0,
        false,
        false,
        false,
        None,
        None,
        4,
        None,
        Some(|player| {
            crate::game_inventory::set(&mut player.player.entity.state.properties.ints, 188, 12)
        }),
    ))
    .await;
    let (mut second, key, other, _, _) =
        Box::pin(inventory::enter_second_player(&mut f, false)).await;
    let me = f.binding.actor;
    let runtime = &mut f.runtime;
    let mut a = Peer {
        client: &mut f.client,
        key: f.key,
        actor: me,
        sequence: 1,
    };
    let mut b = Peer {
        client: &mut second,
        key,
        actor: other,
        sequence: 1,
    };
    for p in [&mut a, &mut b] {
        p.send(runtime, A::LoginComplete, &[]);
        p.send(runtime, A::SetSingleCharacterOption, &[6, 1]);
    }
    poll_until_pair(runtime, a.client, b.client, |r, _, _| {
        [me, other].iter().all(|&id| {
            r.visibility
                .service
                .test_accepted_view(id)
                .is_some_and(|v| v.grounded && !v.held)
        })
    })
    .await;
    olthoi_refusal(runtime, &mut a, &mut b).await;
    olthoi_refusal(runtime, &mut b, &mut a).await;
    b.client.disconnect(runtime, key);
    poll_until_pair(runtime, a.client, b.client, |r, _, _| {
        !r.sessions.contains_key(&key)
    })
    .await;
    f.shutdown().await;
}

async fn olthoi_refusal(runtime: &mut GameRuntime, sender: &mut Peer<'_>, target: &mut Peer<'_>) {
    let item = runtime
        .online_saves
        .inventory_baselines(sender.actor.0)
        .into_iter()
        .find(|i| i.entity.state.weenie_id == 12748)
        .unwrap()
        .entity
        .object_id;
    let before = bytes(runtime, item).await;
    let start = sender.client.messages.len();
    let other = target.client.messages.len();
    sender.send(runtime, A::GiveObjectRequest, &[target.actor.0, item, 1]);
    poll_until_pair(runtime, sender.client, target.client, |_, c, _| {
        placed(c, start, E::InventoryServerSaveFailed, item)
    })
    .await;
    assert_eq!(
        transient_text(sender.client, start),
        ["Olthoi cannot trade items with other players!"]
    );
    assert_eq!(
        event(sender.client, start, E::InventoryServerSaveFailed).unwrap(),
        [item.to_le_bytes(), 0u32.to_le_bytes()].concat()
    );
    assert!(transient_text(target.client, other).is_empty());
    assert!(!target.client.has_create(item, other));
    assert_eq!(bytes(runtime, item).await, before);
}
