//! ACE 47edade3 Player_Inventory.cs:1389,3262, Player_Trade.cs:140–144,
//! Container.cs:983. The original coin is attuned and bonded.
use super::*;

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn attuned_coin_and_its_bag_refuse_drop_gift_and_trade_privately() {
    let mut f = Box::pin(fixture_with_trade_funds(vec![], 0, 27435)).await;
    let me = f.binding.actor;
    let items = f.runtime.online_saves.inventory_baselines(me.0);
    let coin = items
        .iter()
        .find(|row| row.entity.state.weenie_id == 27435)
        .unwrap()
        .entity
        .object_id;
    let bag = items
        .iter()
        .find(|row| {
            matches!(row.placement, Some(ItemPlacementV2::Contained {
            container, pack_slot: true, equipped: 0, ..
        }) if container == me.0)
        })
        .unwrap()
        .entity
        .object_id;
    drop(items);
    let (mut other, key, peer, _, _) =
        Box::pin(inventory::enter_second_player(&mut f, false)).await;
    let ready = action(1, A::LoginComplete, &[]);
    f.client.send_message_on_queue(&f.runtime, f.key, 3, &ready);
    other.send_message_on_queue(&f.runtime, key, 3, &ready);
    poll_until_pair(&mut f.runtime, &mut f.client, &mut other, |r, c, _| {
        c.has_create(coin, 0)
            && [me, peer].iter().all(|id| {
                r.visibility
                    .service
                    .test_accepted_view(*id)
                    .is_some_and(|v| v.grounded && !v.held)
            })
    })
    .await;
    let private = other.messages.len();
    let send = |f: &mut EnteredFixture, seq, op, words: &[u32]| {
        let start = f.client.messages.len();
        f.client
            .send_message_on_queue(&f.runtime, f.key, 3, &action(seq, op, words));
        start
    };
    let start = send(&mut f, 2, A::PutItemInContainer, &[coin, bag, 0]);
    poll_until_pair(&mut f.runtime, &mut f.client, &mut other, |r, c, _| {
        assert_eq!(r.inventory_failure(f.key), None);
        event(c, start, E::InventoryPutObjInContainer)
            .is_some_and(|p| p.starts_with(&coin.to_le_bytes()))
    })
    .await;
    let before = f.runtime.bootstrap.store.load(coin).await.unwrap().unwrap();
    let parent = f.runtime.bootstrap.store.load(bag).await.unwrap().unwrap();
    assert!(matches!(
        ItemSaveV5::decode(&before.bytes).unwrap().placement,
        ItemPlacementV2::Contained { container, .. } if container == bag
    ));
    let mut seq = 3;
    for item in [coin, bag] {
        for (op, fields) in [
            (A::DropItem, vec![item]),
            (A::GiveObjectRequest, vec![peer.0, item, 1]),
        ] {
            let start = send(&mut f, seq, op, &fields);
            seq += 1;
            poll_until_pair(&mut f.runtime, &mut f.client, &mut other, |_, c, _| {
                assert!(event(c, start, E::InventoryPutObjectIn3D).is_none());
                event(c, start, E::InventoryServerSaveFailed).is_some()
            })
            .await;
            assert_eq!(
                event(&f.client, start, E::InventoryServerSaveFailed).unwrap(),
                [item.to_le_bytes(), 0x426u32.to_le_bytes()].concat(),
                "{op:?} for {item:#x}"
            );
            assert!(!f.client.has_delete(item, start));
        }
    }
    let start = send(&mut f, seq, A::OpenTradeNegotiations, &[peer.0]);
    poll_until_pair(&mut f.runtime, &mut f.client, &mut other, |_, a, b| {
        event(a, start, E::RegisterTrade).is_some() && event(b, private, E::RegisterTrade).is_some()
    })
    .await;
    for item in [coin, bag] {
        seq += 1;
        let start = send(&mut f, seq, A::AddToTrade, &[item, 0]);
        poll_until_pair(&mut f.runtime, &mut f.client, &mut other, |_, c, _| {
            assert!(event(c, start, E::AddToTrade).is_none());
            event(c, start, E::TradeFailure).is_some()
        })
        .await;
        let replies = f.client.messages[start..]
            .iter()
            .filter(|m| m.queue == 9)
            .filter_map(|m| bace_wire::GameEventEnvelope::decode(&m.bytes, 1024).ok())
            .filter(|e| matches!(e.event, E::CommunicationTransientString | E::TradeFailure))
            .map(|e| (e.event, e.payload))
            .collect::<Vec<_>>();
        assert_eq!(replies.len(), 2);
        assert_eq!(
            replies[0],
            (
                E::CommunicationTransientString,
                &b"\x16\x00You cannot trade that!"[..]
            )
        );
        assert_eq!(replies[1].0, E::TradeFailure);
        assert_eq!(
            replies[1].1,
            [item.to_le_bytes(), 0x426u32.to_le_bytes()].concat()
        );
        assert!(!other.has_create(item, private));
    }
    for kind in [E::TradeFailure, E::AddToTrade, E::InventoryServerSaveFailed] {
        assert!(event(&other, private, kind).is_none());
    }
    assert!(
        !other.messages[private..]
            .iter()
            .any(|m| m.bytes.windows(22).any(|s| s == b"You cannot trade that!"))
    );
    for (id, old) in [(coin, before), (bag, parent)] {
        assert_eq!(f.runtime.online_saves.item_baseline(id).unwrap().0, me.0);
        let row = f.runtime.bootstrap.store.load(id).await.unwrap().unwrap();
        assert_eq!(row.persisted_version, old.persisted_version);
        assert_eq!(row.bytes, old.bytes);
    }
    other.disconnect(&f.runtime, key);
    poll_until_pair(&mut f.runtime, &mut f.client, &mut other, |r, _, _| {
        !r.sessions.contains_key(&key)
    })
    .await;
    drop(other);
    f.shutdown().await;
}
