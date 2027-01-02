//! Authenticated UseWithTarget on owned equipment. Pinned ACE Player_Use,
//! RecipeManager and Patches v0.9.295 recipes 9125, 9127, 9069, 9070 and 8003.
use super::*;
use bace_storage_codec::{ItemPlacementV2, ItemSaveV5};
use bace_wire::opcode::{GameActionType as A, GameEventType as E, GameMessageOpcode as M};

fn find(f: &EnteredFixture, wcid: u32) -> u32 {
    f.runtime
        .online_saves
        .inventory_rows(f.binding.actor.0)
        .find(|i| i.entity.state.weenie_id == wcid)
        .unwrap()
        .entity
        .object_id
}

async fn read(f: &mut EnteredFixture, id: u32) -> ItemSaveV5 {
    let store = f.runtime.bootstrap.store.clone();
    let load = store.load(id);
    tokio::pin!(load);
    let saved = tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            tokio::select! {
                row=&mut load=>break row.unwrap().unwrap(),
                ()=tokio::time::sleep(Duration::from_millis(5))=>{
                    let _=f.runtime.poll(f.runtime.clock.monotonic.elapsed());
                    f.client.drain(&f.runtime);
                }
            }
        }
    })
    .await
    .expect("equipment recipe durable result");
    ItemSaveV5::decode_or_migrate(&saved.bytes, None).unwrap()
}

async fn use_on(f: &mut EnteredFixture, seq: u32, tool: u32, target: u32, code: u32, text: &str) {
    let key = f.key;
    let actor = f.binding.actor.0;
    let from = f.client.messages.len();
    let payload = [tool.to_le_bytes(), target.to_le_bytes()].concat();
    let request = bace_wire::GameActionEnvelope {
        sequence: seq,
        action: A::UseWithTarget,
        payload: &payload,
    }
    .encode(1024)
    .unwrap();
    let update = [M::UpdateObject.0.to_le_bytes(), target.to_le_bytes()].concat();
    let done = |client: &client::Client| {
        client.messages[from..].iter().find_map(|m| {
            let event = bace_wire::GameEventEnvelope::decode(&m.bytes, 4096).ok()?;
            (event.object_id == actor && event.event == E::UseDone).then(|| {
                assert_eq!(m.queue, 9);
                u32::from_le_bytes(event.payload.try_into().unwrap())
            })
        })
    };
    eprintln!("equipment UseWithTarget {seq}: {tool:#x} on {target:#x}");
    f.client.send_message_on_queue(&f.runtime, key, 3, &request);
    let result = tokio::time::timeout(
        Duration::from_secs(25),
        poll_until(&mut f.runtime, &mut f.client, |runtime, peer| {
            !runtime.crafting_ingress_blocked(key)
                && done(peer).is_some_and(|c| {
                    c != 0
                        || text.is_empty()
                        || peer.messages[from..]
                            .iter()
                            .any(|m| m.bytes.starts_with(&update))
                })
        }),
    )
    .await;
    assert!(
        result.is_ok(),
        "equipment recipe {seq} timed out: {:?}",
        f.runtime.crafting_failure(key)
    );
    assert_eq!(
        done(&f.client),
        Some(code),
        "equipment recipe {seq}: {:?}",
        f.runtime.crafting_failure(key)
    );
    if text.is_empty() {
        assert!(
            !f.client.messages[from..]
                .iter()
                .any(|m| m.bytes.starts_with(&update))
        );
        return;
    }
    assert!(
        f.client.messages[from..]
            .iter()
            .any(|m| m.bytes.windows(text.len()).any(|w| w == text.as_bytes())),
        "missing crafting feedback for {seq}: {text}"
    );
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn equipment_recipe_commits_weapon_binding_reusable_tools_and_duplicate_rejection() {
    let mut f = fixture_with_starting_weapon(
        vec![],
        0,
        false,
        false,
        None,
        [35492, 36631, 53308, 30092, 5016, 30093, 43946],
        None,
        2,
        None,
        None,
    )
    .await;
    let [gem, other, axe, ivory, dagger, leather, sandstone] =
        [35492, 36631, 53308, 30092, 5016, 30093, 43946].map(|id| find(&f, id));
    let actor = f.binding.actor.0;
    let name = f
        .runtime
        .online_saves
        .baseline(actor)
        .unwrap()
        .0
        .player
        .name
        .clone();
    use_on(
        &mut f,
        6,
        gem,
        axe,
        0,
        "You enchant the weapon with the Gem of Spectral Force.",
    )
    .await;
    let changed = read(&mut f, axe).await;
    assert_eq!(read(&mut f, gem).await.placement, ItemPlacementV2::Removed);
    let properties = &changed.entity.state.properties;
    assert!(properties.ints.iter().any(|p| p.id == 44 && p.value == 75));
    assert!(properties.ints.iter().any(|p| p.id == 311 && p.value == 1));
    assert!(
        properties
            .instance_ids
            .iter()
            .any(|p| p.id == 38 && p.value == actor)
    );
    assert!(
        properties
            .strings
            .iter()
            .any(|p| p.id == 25 && p.value == name)
    );
    assert!(
        properties
            .data_ids
            .iter()
            .any(|p| p.id == 50 && p.value == 100689501)
    );
    // ACE 47edade3 Player_Use.cs:40–56 and GameEventUseDone.cs.
    // Replaying a consumed source returns one empty-status UI event.
    // The same session can then perform the next valid request.
    use_on(&mut f, 7, gem, axe, 0, "").await;
    assert_eq!(read(&mut f, axe).await, changed);
    use_on(
        &mut f,
        8,
        other,
        axe,
        0x0437,
        "This item has already been imbued!",
    )
    .await;
    assert_eq!(read(&mut f, axe).await, changed);
    assert!(matches!(
        read(&mut f, other).await.placement,
        ItemPlacementV2::Contained { .. }
    ));
    use_on(&mut f, 9, ivory, dagger, 0, "You apply the ivory.").await;
    let dagger = read(&mut f, dagger).await;
    assert!(
        dagger
            .entity
            .state
            .properties
            .ints
            .iter()
            .any(|p| p.id == 114 && p.value == 0)
    );
    assert!(
        dagger
            .entity
            .state
            .properties
            .instance_ids
            .iter()
            .any(|p| p.id == 38 && p.value == actor)
    );
    assert_eq!(find(&f, 30092), ivory);
    // The axe is outside the old leather/sandstone cookbook. Exercise
    // GetNewRecipe, including the retained check against the just-saved item.
    use_on(&mut f, 10, leather, axe, 0, "You apply the leather.").await;
    assert!(
        read(&mut f, axe)
            .await
            .entity
            .state
            .properties
            .bools
            .iter()
            .any(|p| p.id == 91 && p.value)
    );
    assert_eq!(find(&f, 30093), leather);
    use_on(&mut f, 11, sandstone, axe, 0, "You apply the sandstone.").await;
    assert!(
        !read(&mut f, axe)
            .await
            .entity
            .state
            .properties
            .bools
            .iter()
            .any(|p| p.id == 91 && p.value)
    );
    assert_eq!(
        read(&mut f, sandstone).await.placement,
        ItemPlacementV2::Removed
    );
    f.shutdown().await;
}
