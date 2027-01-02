//! ACE GameActionCreateTinkeringTool, Player.HandleSalvaging and the
//! GDLE 353cbab yield with ACE 0x02B4 result layout.
use super::*;
use bace_storage_codec::{ItemPlacementV2, ItemSaveV5};
use bace_wire::opcode::{GameActionType as A, GameEventType as E, GameMessageOpcode as M};

fn find(f: &EnteredFixture, template: u32) -> Vec<u32> {
    f.runtime
        .online_saves
        .inventory_rows(f.binding.actor.0)
        .filter_map(|i| (i.entity.state.weenie_id == template).then_some(i.entity.object_id))
        .collect()
}

async fn send(
    f: &mut EnteredFixture,
    sequence: u32,
    tool: u32,
    items: &[u32],
    expected: E,
) -> (usize, Vec<u8>) {
    let key = f.key;
    let start = f.client.messages.len();
    let payload: Vec<_> = [tool, items.len() as u32]
        .into_iter()
        .chain(items.iter().copied())
        .flat_map(u32::to_le_bytes)
        .collect();
    let request = bace_wire::GameActionEnvelope {
        sequence,
        action: A::CreateTinkeringTool,
        payload: &payload,
    }
    .encode(4096)
    .unwrap();
    eprintln!("salvage sequence {sequence}, expected {expected:?}");
    f.client.send_message_on_queue(&f.runtime, key, 3, &request);
    let actor = f.binding.actor.0;
    let result = tokio::time::timeout(
        Duration::from_secs(25),
        poll_until(&mut f.runtime, &mut f.client, |runtime, peer| {
            !runtime.crafting_ingress_blocked(key)
                && peer.messages[start..].iter().any(|m| {
                    bace_wire::GameEventEnvelope::decode(&m.bytes, 4096).is_ok_and(|e| {
                        e.object_id == actor
                            && matches!(e.event, E::WeenieError | E::SalvageOperationsResult)
                    })
                })
        }),
    )
    .await;
    assert!(
        result.is_ok(),
        "salvage action {sequence} timed out: {:?}",
        f.runtime.crafting_failure(key)
    );
    let replies: Vec<_> = f.client.messages[start..]
        .iter()
        .filter_map(|m| {
            let event = bace_wire::GameEventEnvelope::decode(&m.bytes, 4096).ok()?;
            if event.object_id != actor
                || !matches!(event.event, E::WeenieError | E::SalvageOperationsResult)
            {
                return None;
            }
            assert_eq!(m.queue, 9);
            assert_eq!(
                event.event,
                expected,
                "salvage action {sequence}, payload {:?}, failure {:?}",
                event.payload,
                f.runtime.crafting_failure(key)
            );
            Some(event.payload.to_vec())
        })
        .collect();
    assert_eq!(replies.len(), 1);
    (start, replies.into_iter().next().unwrap())
}

async fn wait_inventory(f: &mut EnteredFixture, start: usize, created: u32, sources: &[u32]) {
    // The result on queue 9 can arrive before the bag create on queue 10.
    // Wait for both queues before advancing to the next request or shutdown.
    let removals = sources
        .iter()
        .map(|id| [M::InventoryRemoveObject.0.to_le_bytes(), id.to_le_bytes()].concat())
        .collect::<Vec<_>>();
    let received = tokio::time::timeout(
        Duration::from_secs(15),
        poll_until(&mut f.runtime, &mut f.client, |_, peer| {
            peer.has_create(created, start)
                && removals.iter().all(|remove| {
                    peer.messages[start..]
                        .iter()
                        .any(|m| m.queue == 9 && m.bytes == *remove)
                })
        }),
    )
    .await;
    assert!(
        received.is_ok(),
        "missing inventory updates, bag {created:#x}, created {}, removed sources {sources:?}",
        f.client.has_create(created, start)
    );
}

fn words(bytes: &[u8]) -> Vec<u32> {
    assert_eq!(bytes.len() % 4, 0);
    bytes
        .chunks_exact(4)
        .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
        .collect()
}
async fn saved(f: &mut EnteredFixture, id: u32) -> ItemSaveV5 {
    // As during fixture grants, keep the store service running while the
    // authenticated game loop is live, including the journal backend.
    let store = f.runtime.bootstrap.store.clone();
    let read = store.load(id);
    tokio::pin!(read);
    let row = tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            tokio::select! {
                row = &mut read => break row.unwrap().unwrap(),
                () = tokio::time::sleep(Duration::from_millis(5)) => {
                    let _ = f.runtime.poll(f.runtime.clock.monotonic.elapsed());
                    f.client.drain(&f.runtime);
                }
            }
        }
    })
    .await
    .expect("read durable salvage result");
    ItemSaveV5::decode_or_migrate(&row.bytes, None).unwrap()
}
fn integer(row: &ItemSaveV5, id: u32) -> i32 {
    row.entity
        .state
        .properties
        .ints
        .iter()
        .find(|p| p.id == id)
        .unwrap()
        .value
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn salvage_commits_owned_iron_then_recombines_bags() {
    // Patches v0.9.295 WCID 23321 has iron and raw workmanship 3.
    let mut f = fixture_with_starting_weapon(
        vec![],
        0,
        false,
        false,
        None,
        [20646, 23321, 23321, 273],
        None,
        2,
        None,
        None,
    )
    .await;
    let tool = find(&f, 20646)[0];
    let iron = find(&f, 23321);
    let coins = find(&f, 273)[0];
    let actor = f.binding.actor.0;
    assert_eq!(iron.len(), 2);
    let oversized = send(&mut f, 6, tool, &[iron[0]; 301], E::WeenieError).await;
    assert_eq!(words(&oversized.1), [0x04c2]);
    let error = send(&mut f, 7, coins, &iron, E::WeenieError).await;
    assert_eq!(words(&error.1), [0x052a]);
    let duplicate = send(&mut f, 8, tool, &[iron[0], iron[0]], E::WeenieError).await;
    assert_eq!(words(&duplicate.1), [0x04c2]);
    let empty = send(&mut f, 9, tool, &[coins], E::SalvageOperationsResult).await;
    assert_eq!(words(&empty.1), [40, 1, coins, 0, 0]);
    assert_eq!(find(&f, 23321), iron);
    assert!(find(&f, 20986).is_empty());

    let mut value = 0;
    let mut units = 0;
    for (index, source) in iron.into_iter().enumerate() {
        let before = find(&f, 20986);
        let (start, result) = send(
            &mut f,
            10 + index as u32,
            tool,
            &[source, coins],
            E::SalvageOperationsResult,
        )
        .await;
        let result = words(&result);
        assert_eq!(&result[..7], &[40, 1, coins, 1, 61, 0, 0x40080000]); // 3.0
        assert!((1..=100).contains(&result[7]));
        assert_eq!(result[8], 0);
        assert_eq!(
            saved(&mut f, source).await.placement,
            ItemPlacementV2::Removed
        );
        let bag = find(&f, 20986)
            .into_iter()
            .find(|id| !before.contains(id))
            .expect("new iron bag in committed inventory");
        wait_inventory(&mut f, start, bag, &[source]).await;
        let row = saved(&mut f, bag).await;
        assert!(
            matches!(row.placement,ItemPlacementV2::Contained{container,equipped:0,..} if container==actor)
        );
        assert_eq!(integer(&row, 92), result[7] as i32);
        assert!(integer(&row, 98) > 0);
        assert_eq!(integer(&row, 105), 3);
        assert_eq!(integer(&row, 170), 1);
        assert_eq!(integer(&row, 15), integer(&row, 19));
        value += integer(&row, 19);
        units += result[7];
    }
    let bags = find(&f, 20986);
    assert_eq!(bags.len(), 2);
    let (start, joined) = send(&mut f, 12, tool, &bags, E::SalvageOperationsResult).await;
    assert_eq!(words(&joined), [40, 0, 1, 61, 0, 0x40080000, units, 0]);
    for &id in &bags {
        assert_eq!(saved(&mut f, id).await.placement, ItemPlacementV2::Removed);
    }
    let final_bags = find(&f, 20986);
    assert_eq!(final_bags.len(), 1);
    wait_inventory(&mut f, start, final_bags[0], &bags).await;
    let combined = saved(&mut f, final_bags[0]).await;
    assert_eq!(integer(&combined, 15), value);
    assert_eq!(integer(&combined, 19), value);
    assert_eq!(integer(&combined, 105), 6);
    assert_eq!(integer(&combined, 170), 2);
    assert_eq!(integer(&combined, 92), units as i32);
    assert!(find(&f, 273).contains(&coins));
    assert!(find(&f, 20646).contains(&tool));
    assert!(f.runtime.crafting_failure(f.key).is_none());
    f.shutdown().await;
}
