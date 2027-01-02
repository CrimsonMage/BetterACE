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

async fn loaded_bag() -> (
    EnteredFixture,
    client::Client,
    SessionKey,
    EntityId,
    u32,
    u32,
) {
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
    (f, second, key, other, bag, coins)
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn two_players_swap_bag_and_nested_stack_on_ground_twice() {
    let (mut f, mut second, key, other, bag, coins) = Box::pin(loaded_bag()).await;
    let me = f.binding.actor;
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

// ACE Player_Inventory.cs:90–114 and Player_Trade.cs:161–168,257–268.
// ViewContents is private and only the bag receives a new ContainId.
fn assert_received(client: &client::Client, start: usize, bag: u32, coins: u32, actor: u32) {
    assert!(client.has_create(bag, start));
    assert!(client.has_create(coins, start));
    let contents = event(client, start, E::ViewContents).unwrap();
    let expected = [bag, 1, coins, 0]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect::<Vec<_>>();
    assert_eq!(contents, expected);
    let put = event(client, start, E::InventoryPutObjInContainer).unwrap();
    assert_eq!(
        &put[..8],
        &[bag.to_le_bytes(), actor.to_le_bytes()].concat()
    );
    assert!(!placed(client, start, E::InventoryPutObjInContainer, coins));
}

fn coin_balance(client: &client::Client, start: usize) -> Option<i32> {
    client.messages[start..].iter().rev().find_map(|m| {
        let b = &m.bytes;
        if b.starts_with(&M::PrivateUpdatePropertyInt.0.to_le_bytes())
            && b.get(5..9) == Some(&20u32.to_le_bytes())
        {
            Some(i32::from_le_bytes(b[9..13].try_into().unwrap()))
        } else {
            None
        }
    })
}

async fn check_owners(
    runtime: &mut GameRuntime,
    owner: EntityId,
    old: EntityId,
    bag: u32,
    coins: u32,
) {
    assert_child(runtime, bag, coins).await;
    assert!(
        matches!(saved(runtime,bag).await.placement,ItemPlacementV2::Contained{container,pack_slot:true,equipped:0,..} if container==owner.0)
    );
    for id in [bag, coins] {
        assert_eq!(runtime.online_saves.item_baseline(id).unwrap().0, owner.0);
        for actor in [owner, old] {
            assert_eq!(
                runtime
                    .players
                    .replication(actor)
                    .unwrap()
                    .item_properties
                    .contains_key(&EntityId(id)),
                actor == owner
            );
        }
    }
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn loaded_bag_gift_then_trade_back_preserves_children_and_private_views() {
    let (mut f, mut second, key, other, bag, coins) = Box::pin(loaded_bag()).await;
    let me = f.binding.actor;
    let runtime = &mut f.runtime;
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
    let from = a.client.messages.len();
    let to = b.client.messages.len();
    a.send(runtime, A::GiveObjectRequest, &[other.0, bag, 1]);
    poll_until_pair(runtime, a.client, b.client, |_, c, d| {
        assert_eq!(
            event(c, from, E::InventoryServerSaveFailed),
            None,
            "gift rejected"
        );
        c.has_delete(bag, from)
            && d.has_create(coins, to)
            && placed(d, to, E::InventoryPutObjInContainer, bag)
    })
    .await;
    assert_received(b.client, to, bag, coins, other.0);
    assert!(event(a.client, from, E::ViewContents).is_none());
    let sender = coin_balance(a.client, from).unwrap();
    let recipient = coin_balance(b.client, to).unwrap();
    check_owners(runtime, other, me, bag, coins).await;
    let from = a.client.messages.len();
    let to = b.client.messages.len();
    a.send(runtime, A::OpenTradeNegotiations, &[other.0]);
    poll_until_pair(runtime, a.client, b.client, |_, c, d| {
        event(c, from, E::RegisterTrade).is_some() && event(d, to, E::RegisterTrade).is_some()
    })
    .await;
    for reset in [true, false] {
        let preview = a.client.messages.len();
        let start = b.client.messages.len();
        b.send(runtime, A::AddToTrade, &[bag, 0]);
        poll_until_pair(runtime, a.client, b.client, |_, c, d| {
            assert_eq!(event(d, start, E::TradeFailure), None);
            c.has_create(bag, preview)
                && event(c, preview, E::AddToTrade).is_some()
                && event(d, start, E::AddToTrade).is_some()
        })
        .await;
        assert!(!a.client.has_create(coins, preview));
        assert!(event(a.client, preview, E::ViewContents).is_none());
        b.send(runtime, A::PutItemInContainer, &[coins, other.0, 0]);
        poll_until_pair(runtime, a.client, b.client, |_, _, d| {
            assert!(!placed(d, start, E::InventoryPutObjInContainer, coins));
            event(d, start, E::InventoryServerSaveFailed).is_some()
        })
        .await;
        check_owners(runtime, other, me, bag, coins).await;
        if reset {
            b.send(runtime, A::ResetTrade, &[]);
            poll_until_pair(runtime, a.client, b.client, |_, c, d| {
                c.has_delete(bag, preview) && event(d, start, E::ResetTrade).is_some()
            })
            .await;
            assert!(!a.client.has_create(coins, preview));
        }
    }
    let from = a.client.messages.len();
    let to = b.client.messages.len();
    let accept = [other.0, 0, 0, 0, me.0, 1, 1];
    a.send(runtime, A::AcceptTrade, &accept);
    poll_until_pair(runtime, a.client, b.client, |_, _, d| {
        event(d, to, E::AcceptTrade).is_some()
    })
    .await;
    check_owners(runtime, other, me, bag, coins).await;

    // Player_Trade.cs:121–138 clears both confirmations before lookup.
    // The original owner still knows the bag ID but no longer owns it.
    let failed = a.client.messages.len();
    a.send(runtime, A::AddToTrade, &[bag, 1]);
    poll_until_pair(runtime, a.client, b.client, |_, c, _| {
        placed(c, failed, E::TradeFailure, bag)
    })
    .await;
    let next = a.client.messages.len();
    b.send(runtime, A::AcceptTrade, &accept);
    poll_until_pair(runtime, a.client, b.client, |_, c, _| {
        assert!(event(c, next, E::ResetTrade).is_none());
        event(c, next, E::AcceptTrade).is_some()
    })
    .await;
    check_owners(runtime, other, me, bag, coins).await;
    a.send(runtime, A::AcceptTrade, &accept);
    poll_until_pair(runtime, a.client, b.client, |_, c, d| {
        event(c, from, E::ResetTrade).is_some()
            && event(d, to, E::ResetTrade).is_some()
            && d.has_delete(bag, to)
            && c.has_create(coins, from)
            && placed(c, from, E::InventoryPutObjInContainer, bag)
            && coin_balance(c, from).is_some()
            && coin_balance(d, to).is_some()
    })
    .await;
    assert_received(a.client, from, bag, coins, me.0);
    assert_eq!(coin_balance(a.client, from), Some(sender + 100));
    assert_eq!(coin_balance(b.client, to), Some(recipient - 100));
    assert!(b.client.has_delete(bag, to));
    assert!(event(b.client, to, E::ViewContents).is_none());
    check_owners(runtime, me, other, bag, coins).await;
    b.client.disconnect(runtime, key);
    poll_until_pair(runtime, a.client, b.client, |r, _, _| {
        !r.sessions.contains_key(&key)
    })
    .await;
    f.shutdown().await;
}

// Retail da50a013 gmSecureTradeUI::AcceptDragObject -> AddItem iterates
// contained items. ACE 47edade3 GameActionAddToTrade receives each GUID.
#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn retail_bag_drag_offers_both_stacks_and_keeps_the_pack() {
    let (mut f, mut second, key, other, bag, coins) = Box::pin(loaded_bag()).await;
    let me = f.binding.actor;
    let runtime = &mut f.runtime;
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
    b.send(runtime, A::SetSingleCharacterOption, &[3, 0]);
    let start = a.client.messages.len();
    a.send(runtime, A::StackableSplitToContainer, &[coins, bag, 1, 9]);
    poll_until_pair(runtime, a.client, b.client, |_, c, _| {
        assert_eq!(event(c, start, E::InventoryServerSaveFailed), None);
        event(c, start, E::InventoryPutObjInContainer).is_some()
    })
    .await;
    let put = event(a.client, start, E::InventoryPutObjInContainer).unwrap();
    let split = u32::from_le_bytes(put[..4].try_into().unwrap());
    assert_ne!(split, coins);
    assert_eq!(put[4..8], bag.to_le_bytes());
    let from = a.client.messages.len();
    let to = b.client.messages.len();
    a.send(runtime, A::OpenTradeNegotiations, &[other.0]);
    poll_until_pair(runtime, a.client, b.client, |_, c, d| {
        event(c, from, E::RegisterTrade).is_some() && event(d, to, E::RegisterTrade).is_some()
    })
    .await;
    for item in [coins, split] {
        a.send(runtime, A::AddToTrade, &[item, 0]);
    }
    let offered = |client: &client::Client, start: usize| {
        client.messages[start..]
            .iter()
            .filter_map(|m| {
                let e = bace_wire::GameEventEnvelope::decode(&m.bytes, 4096).ok()?;
                (e.event == E::AddToTrade)
                    .then(|| u32::from_le_bytes(e.payload[..4].try_into().unwrap()))
            })
            .collect::<Vec<_>>()
    };
    poll_until_pair(runtime, a.client, b.client, |_, c, d| {
        assert_eq!(event(c, from, E::TradeFailure), None);
        offered(c, from).len() >= 2
            && offered(d, to).len() >= 2
            && d.has_create(coins, to)
            && d.has_create(split, to)
    })
    .await;
    assert_eq!(offered(a.client, from), [coins, split]);
    assert_eq!(offered(b.client, to), [coins, split]);
    let accept = [other.0, 0, 0, 0, me.0, 1, 1];
    a.send(runtime, A::AcceptTrade, &accept);
    poll_until_pair(runtime, a.client, b.client, |_, _, d| {
        event(d, to, E::AcceptTrade).is_some()
    })
    .await;
    b.send(runtime, A::AcceptTrade, &accept);
    poll_until_pair(runtime, a.client, b.client, |_, c, d| {
        event(c, from, E::ResetTrade).is_some()
            && event(d, to, E::ResetTrade).is_some()
            && c.has_delete(coins, from)
            && c.has_delete(split, from)
    })
    .await;
    assert!(!a.client.has_delete(bag, from));
    assert!(!b.client.has_create(bag, to));
    assert!(event(b.client, to, E::ViewContents).is_none());
    assert_eq!(runtime.online_saves.item_baseline(bag).unwrap().0, me.0);
    assert_stack(runtime, coins, other.0, 91).await;
    assert_stack(runtime, split, other.0, 9).await;
    b.client.disconnect(runtime, key);
    poll_until_pair(runtime, a.client, b.client, |r, _, _| {
        !r.sessions.contains_key(&key)
    })
    .await;
    // A retained starter bag may still have a V1 blob. Check its actual
    // relational placement during login, along with the missing children.
    a.client
        .send_message_on_queue(runtime, a.key, 3, &M::CharacterLogOff.0.to_le_bytes());
    poll_until(runtime, a.client, |r, _| {
        r.sessions.get(&a.key).is_none_or(|s| s.loading.is_none())
    })
    .await;
    let store = &runtime.bootstrap.store;
    let lease = store.character_lease(me.0).await.unwrap().unwrap();
    let loading = with_login_writer(|| store.begin_login(lease)).await.lease;
    let inventory = store
        .load_character_inventory(loading, Default::default())
        .await
        .unwrap();
    let retained = inventory
        .items
        .iter()
        .find(|row| row.aggregate.object_id == bag)
        .unwrap();
    assert_eq!(retained.location.container, me.0);
    assert!(retained.pack_slot);
    assert!(
        !inventory
            .items
            .iter()
            .any(|row| row.location.container == bag
                || [coins, split].contains(&row.aggregate.object_id))
    );
    with_login_writer(|| store.abort_loading(loading)).await;
    f.shutdown().await;
}

// The fixture's shard writer can still be draining logout work. Retry only
// SQLite BUSY before commit, never an uncertain result or stale lease.
async fn with_login_writer<T>(
    mut write: impl AsyncFnMut() -> Result<T, bace_db_sqlite::StoreError>,
) -> T {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        match write().await {
            Ok(value) => return value,
            Err(e) if e.writer_contended() && std::time::Instant::now() < deadline => {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            Err(e) => panic!("test login transaction: {e}"),
        }
    }
}

// ACE Player_Inventory.cs:3329–3344 hands the recipient the same item.
// Wield and log back in while the donor is still in the simulation.
#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn gift_recipient_wields_packed_wand_then_reenters_with_donor_online() {
    let (mut f, mut second, key, other, bag, coins) = Box::pin(loaded_bag()).await;
    let me = f.binding.actor;
    let runtime = &mut f.runtime;
    let item = runtime
        .online_saves
        .inventory_baselines(me.0)
        .into_iter()
        .find(|row| row.entity.state.weenie_id == 12748)
        .expect("training wand")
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
    let start = a.client.messages.len();
    b.send(runtime, A::SetSingleCharacterOption, &[6, 1]);
    a.send(runtime, A::PutItemInContainer, &[item, bag, 1]);
    poll_until_pair(runtime, a.client, b.client, |_, c, _| {
        assert!(!placed(c, start, E::InventoryServerSaveFailed, item));
        placed(c, start, E::InventoryPutObjInContainer, item)
    })
    .await;
    let to = b.client.messages.len();
    a.send(runtime, A::GiveObjectRequest, &[other.0, bag, 1]);
    poll_until_pair(runtime, a.client, b.client, |_, c, d| {
        assert!(!placed(c, start, E::InventoryServerSaveFailed, bag));
        d.has_create(item, to) && placed(d, to, E::InventoryPutObjInContainer, bag)
    })
    .await;
    check_owners(runtime, other, me, bag, coins).await;
    let wield = b.client.messages.len();
    b.send(runtime, A::GetAndWieldItem, &[item, 0x0100_0000]);
    poll_until_pair(runtime, a.client, b.client, |r, c, d| {
        assert!(
            !placed(d, wield, E::InventoryServerSaveFailed, item),
            "wield rejected {:?}",
            r.inventory_failure(key)
        );
        placed(d, wield, E::WieldObject, item) && c.has_create(item, start)
    })
    .await;
    let account = runtime.sessions[&key].account.name.clone();
    let logout = b.client.messages.len();
    b.client
        .send_message(runtime, key, &M::CharacterLogOff.0.to_le_bytes());
    poll_until_pair(runtime, a.client, b.client, |r, _, d| {
        assert!(r.players.entered(me));
        !r.players.entered(other)
            && d.messages[logout..]
                .iter()
                .any(|m| m.bytes.starts_with(&M::CharacterList.0.to_le_bytes()))
    })
    .await;
    let login = b.client.messages.len();
    let mut enter = bace_wire::Writer::new();
    enter.u32(M::CharacterEnterWorld.0);
    enter.u32(other.0);
    enter.string16(account.as_str()).unwrap();
    b.client.send_message(runtime, key, &enter.into_bytes());
    poll_until_pair(runtime, a.client, b.client, |r, _, d| {
        assert!(r.players.entered(me));
        r.players.entered(other) && [bag, coins, item].iter().all(|id| d.has_create(*id, login))
    })
    .await;
    check_owners(runtime, other, me, bag, coins).await;
    assert!(
        matches!(saved(runtime, item).await.placement, ItemPlacementV2::Contained{container,equipped:0x0100_0000,..} if container == other.0)
    );
    b.client.disconnect(runtime, key);
    poll_until_pair(runtime, a.client, b.client, |r, _, _| {
        !r.sessions.contains_key(&key)
    })
    .await;
    f.shutdown().await;
}

#[path = "bag/giving.rs"]
mod giving;

/// ACE WorldObject_Decay.IsDecayable and Landblock.RemoveWorldObjectInternal.
/// Advance only the runtime UTC input. The players do not send a delete.
#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn ground_expiry_retires_bag_and_contents_once_for_both_players() {
    let (mut f, mut second, key, _, bag, coins) = Box::pin(loaded_bag()).await;
    let start = f.client.messages.len();
    let other = second.messages.len();
    f.client
        .send_message_on_queue(&f.runtime, f.key, 3, &action(3, A::DropItem, &[bag]));
    poll_until_pair(&mut f.runtime, &mut f.client, &mut second, |r, a, b| {
        assert_eq!(r.inventory_failure(f.key), None);
        placed(a, start, E::InventoryPutObjectIn3D, bag) && b.has_create(bag, other)
    })
    .await;
    let before = saved(&f.runtime, bag).await;
    assert!(matches!(before.placement, ItemPlacementV2::World(_)));
    let due = crate::game_inventory::ground::deadline(bag, &before.entity.state).unwrap();
    let now = f.runtime.clock.unix_millis + f.runtime.last_elapsed.as_millis() as u64;
    assert!((270000..=300000).contains(&due.saturating_sub(now)));
    let child = saved(&f.runtime, coins).await;
    assert_child(&f.runtime, bag, coins).await;
    assert!(!second.has_delete(bag, other));
    f.runtime.clock.unix_millis = due;
    tokio::time::timeout(
        Duration::from_secs(15),
        poll_until_pair(&mut f.runtime, &mut f.client, &mut second, |r, a, b| {
            a.has_delete(bag, start)
                && b.has_delete(bag, other)
                && r.world
                    .as_ref()
                    .is_some_and(|w| w.regions.world_item_source(EntityId(bag)).is_none())
        }),
    )
    .await
    .expect("both clients retire the expired world bag");
    for row in [&before, &child] {
        let after = saved(&f.runtime, row.entity.object_id).await;
        assert_eq!(after.placement, ItemPlacementV2::Removed);
        assert_eq!(
            after.entity.mutation_revision,
            row.entity.mutation_revision + 1
        );
    }
    second.disconnect(&f.runtime, key);
    poll_until_pair(&mut f.runtime, &mut f.client, &mut second, |r, _, _| {
        !r.sessions.contains_key(&key)
    })
    .await;
    f.shutdown().await;
}
