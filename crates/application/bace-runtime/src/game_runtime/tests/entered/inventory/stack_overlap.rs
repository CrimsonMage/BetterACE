//! Pinned ACE Player_Inventory.HandleActionPutItemInContainer and
//! DoHandleActionStackableSplitToContainer. A queued action must see the
//! committed remainder, including when the preceding owner was a corpse.
use super::*;
use bace_storage_codec::{ItemPlacementV2, ItemSaveV5};
use std::collections::BTreeMap;

pub(in crate::game_runtime::tests::entered) const ARROW: u32 = 300;

fn send(fixture: &mut EnteredFixture, sequence: u32, action: GameActionType, fields: &[u32]) {
    let payload = fields
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect::<Vec<_>>();
    let bytes = bace_wire::GameActionEnvelope {
        sequence,
        action,
        payload: &payload,
    }
    .encode(64)
    .unwrap();
    fixture
        .client
        .send_message_on_queue(&fixture.runtime, fixture.key, 3, &bytes);
}

fn units(source: &bace_content::WeenieV1) -> i32 {
    source
        .properties
        .ints
        .iter()
        .find(|p| p.id == 12)
        .unwrap()
        .value
}

fn balances(fixture: &EnteredFixture) -> BTreeMap<u32, i32> {
    fixture
        .runtime
        .online_saves
        .inventory_baselines(fixture.binding.actor.0)
        .into_iter()
        .filter(|item| item.entity.state.weenie_id == ARROW)
        .map(|item| (item.entity.object_id, units(&item.entity.state)))
        .collect()
}

async fn wait_rejection(fixture: &mut EnteredFixture, start: usize, item: u32) {
    let key = fixture.key;
    let actor = fixture.binding.actor.0;
    let result = tokio::time::timeout(
        Duration::from_secs(35),
        poll_until(
            &mut fixture.runtime,
            &mut fixture.client,
            |runtime, client| {
                !runtime.inventory_ingress_blocked(key)
                    && client.messages[start..].iter().any(|message| {
                        bace_wire::GameEventEnvelope::decode(&message.bytes, 4096).is_ok_and(
                            |event| {
                                event.object_id == actor
                                    && event.event == GameEventType::InventoryServerSaveFailed
                                    && bace_wire::Reader::new(event.payload).u32() == Ok(item)
                            },
                        )
                    })
            },
        ),
    )
    .await;
    assert!(
        result.is_ok(),
        "inventory failure {:?}, stacks {:?}",
        fixture.runtime.inventory_failure(key),
        balances(fixture)
    );
}

pub(in crate::game_runtime::tests::entered) async fn move_then_split(
    fixture: &mut EnteredFixture,
    source: u32,
) {
    let actor = fixture.binding.actor.0;
    let start = fixture.client.messages.len();
    let before = balances(fixture);
    let store = fixture.runtime.bootstrap.store.clone();
    let saved = store.load(source).await.unwrap().unwrap();
    let external = ItemSaveV5::decode_or_migrate(&saved.bytes, None).unwrap();
    assert_eq!(external.entity.state.weenie_id, ARROW);
    assert_eq!(units(&external.entity.state), 10);
    assert!(
        matches!(external.placement,ItemPlacementV2::Contained{container,..} if container!=actor)
    );
    // Send in increasing order without advancing the server between packets.
    // Requests arriving during return to Ready can legitimately fail Busy.
    // Every accepted split must come out of the current source remainder.
    send(
        fixture,
        7,
        GameActionType::PutItemInContainer,
        &[source, actor, 0],
    );
    for index in 1..=3 {
        send(
            fixture,
            7 + index,
            GameActionType::StackableSplitToContainer,
            &[source, actor, index, 4],
        );
    }
    let key = fixture.key;
    tokio::time::timeout(
        Duration::from_secs(35),
        poll_until(
            &mut fixture.runtime,
            &mut fixture.client,
            |runtime, client| {
                !runtime.inventory_ingress_blocked(key)
                    && client.messages[start..]
                        .iter()
                        .filter(|message| {
                            bace_wire::GameEventEnvelope::decode(&message.bytes, 4096).is_ok_and(
                                |event| {
                                    event.object_id == actor
                                        && matches!(
                                            event.event,
                                            GameEventType::InventoryServerSaveFailed
                                                | GameEventType::InventoryPutObjInContainer
                                        )
                                },
                            )
                        })
                        .count()
                        >= 4
            },
        ),
    )
    .await
    .expect("one terminal reply per ordered request");
    let mut first = balances(fixture);
    for (&id, &amount) in &before {
        assert_eq!(first.remove(&id), Some(amount));
    }
    assert_eq!(first.values().sum::<i32>(), 10);
    let remainder = first
        .remove(&source)
        .expect("pickup reached main inventory");
    assert!(matches!(remainder, 2 | 6 | 10));
    assert!(first.values().all(|&n| n == 4));
    let stored = store.load(source).await.unwrap().unwrap();
    let saved = ItemSaveV5::decode_or_migrate(&stored.bytes, None).unwrap();
    assert_eq!(units(&saved.entity.state), remainder);
    assert!(matches!(saved.placement,ItemPlacementV2::Contained{container,..} if container==actor));
    let ready = std::time::Instant::now() + Duration::from_secs(2);
    poll_until(&mut fixture.runtime, &mut fixture.client, |_, _| {
        std::time::Instant::now() >= ready
    })
    .await;
    // Once the pickup has returned to Ready, consume up to the last valid
    // four-unit split, followed by one overdraw.
    let start = fixture.client.messages.len();
    for index in first.len() as u32 + 1..=3 {
        send(
            fixture,
            10 + index,
            GameActionType::StackableSplitToContainer,
            &[source, actor, index, 4],
        );
    }
    wait_rejection(fixture, start, source).await;
    let mut current = balances(fixture);
    for (&id, &amount) in &before {
        assert_eq!(current.remove(&id), Some(amount));
    }
    assert_eq!(
        current.remove(&source),
        Some(2),
        "{:?}",
        fixture.runtime.inventory_failure(fixture.key)
    );
    assert_eq!(current.values().copied().collect::<Vec<_>>(), [4, 4]);
    let ids = current.keys().copied().collect::<Vec<_>>();
    let start = fixture.client.messages.len();
    // The second merge has a new message sequence but its source is retired.
    for sequence in [14, 15] {
        send(
            fixture,
            sequence,
            GameActionType::StackableMerge,
            &[ids[0], ids[1], 4],
        );
    }
    wait_rejection(fixture, start, ids[0]).await;
    let mut expected = before;
    expected.insert(source, 2);
    expected.insert(ids[1], 8);
    assert_eq!(balances(fixture), expected);
    let retired = store.load(ids[0]).await.unwrap().unwrap();
    let row = ItemSaveV5::decode_or_migrate(&retired.bytes, None).unwrap();
    assert!(matches!(row.placement, ItemPlacementV2::Removed));
    assert_eq!(units(&row.entity.state), 0);
    // Drain the owner and load through the same durable hierarchy as login.
    fixture.client.send_message(
        &fixture.runtime,
        fixture.key,
        &bace_wire::opcode::GameMessageOpcode::CharacterLogOff
            .0
            .to_le_bytes(),
    );
    let key = fixture.key;
    poll_until(&mut fixture.runtime, &mut fixture.client, |runtime, _| {
        runtime
            .sessions
            .get(&key)
            .is_none_or(|s| s.loading.is_none())
    })
    .await;
    let lease = store.character_lease(actor).await.unwrap().unwrap();
    let loading = store.begin_login(lease).await.unwrap().lease;
    let inventory = store
        .load_character_inventory(loading, Default::default())
        .await
        .unwrap();
    let mut reloaded = BTreeMap::new();
    for item in inventory.items {
        // Unchanged starter items can retain V1 blobs. The fenced relational
        // ownership row supplies their legacy placement on login.
        let placement = ItemPlacementV2::Contained {
            container: item.location.container,
            slot: item.location.slot,
            pack_slot: item.pack_slot,
            equipped: item.equipped,
        };
        let row =
            ItemSaveV5::decode_or_migrate(&item.aggregate.bytes, Some(placement.clone())).unwrap();
        assert_eq!(row.placement, placement);
        if row.entity.state.weenie_id == ARROW {
            assert!(
                reloaded
                    .insert(row.entity.object_id, units(&row.entity.state))
                    .is_none()
            );
        }
    }
    assert_eq!(reloaded, expected);
    store.abort_loading(loading).await.unwrap();
}

pub(in crate::game_runtime::tests::entered) async fn split_from_open_corpse(
    fixture: &mut EnteredFixture,
    corpse: u32,
    source: u32,
) {
    let key = fixture.key;
    let actor = fixture.binding.actor.0;
    let store = fixture.runtime.bootstrap.store.clone();
    let before = balances(fixture);
    let start = fixture.client.messages.len();
    send(
        fixture,
        7,
        GameActionType::StackableSplitToContainer,
        &[source, actor, 0, 4],
    );
    tokio::time::timeout(
        Duration::from_secs(35),
        poll_until(
            &mut fixture.runtime,
            &mut fixture.client,
            |runtime, client| {
                !runtime.inventory_ingress_blocked(key)
                    && (runtime.inventory_failure(key).is_some()
                        || client.messages[start..].iter().any(|m| {
                            bace_wire::GameEventEnvelope::decode(&m.bytes, 4096).is_ok_and(
                                |event| {
                                    event.object_id == actor
                                        && event.event == GameEventType::InventoryPutObjInContainer
                                },
                            )
                        }))
            },
        ),
    )
    .await
    .expect("corpse stack split completed");
    assert_eq!(fixture.runtime.inventory_failure(key), None);
    let mut current = balances(fixture);
    for (&id, &amount) in &before {
        assert_eq!(current.remove(&id), Some(amount));
    }
    assert_eq!(current.values().copied().collect::<Vec<_>>(), [4]);
    let acquired = *current.keys().next().unwrap();
    assert_ne!(source, acquired);
    for (id, owner, quantity) in [(source, corpse, 6), (acquired, actor, 4)] {
        let stored = store.load(id).await.unwrap().unwrap();
        let saved = ItemSaveV5::decode_or_migrate(&stored.bytes, None).unwrap();
        assert_eq!(units(&saved.entity.state), quantity);
        assert!(
            matches!(saved.placement,ItemPlacementV2::Contained{container,..} if container==owner)
        );
    }
    let start = fixture.client.messages.len();
    send(
        fixture,
        8,
        GameActionType::NoLongerViewingContents,
        &[corpse],
    );
    poll_until(&mut fixture.runtime, &mut fixture.client, |_, client| {
        client.messages[start..].iter().any(|message| {
            bace_wire::GameEventEnvelope::decode(&message.bytes, 4096).is_ok_and(|event| {
                event.event == GameEventType::CloseGroundContainer
                    && bace_wire::Reader::new(event.payload).u32() == Ok(corpse)
            })
        })
    })
    .await;
    let ready = std::time::Instant::now() + Duration::from_secs(2);
    poll_until(&mut fixture.runtime, &mut fixture.client, |_, _| {
        std::time::Instant::now() >= ready
    })
    .await;
    // A stale source alias grants no access once the corpse view has closed.
    send(
        fixture,
        9,
        GameActionType::StackableSplitToContainer,
        &[source, actor, 1, 2],
    );
    wait_rejection(fixture, start, source).await;
    let mut expected = before;
    expected.insert(acquired, 4);
    assert_eq!(balances(fixture), expected);
    let saved = store.load(source).await.unwrap().unwrap();
    assert_eq!(
        units(
            &ItemSaveV5::decode_or_migrate(&saved.bytes, None)
                .unwrap()
                .entity
                .state
        ),
        6
    );
}
