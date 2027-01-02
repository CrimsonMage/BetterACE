//! Pinned ACE Player_Inventory.GiveObjectToPlayer and Player_Trade handlers.
//! Two authenticated UDP sessions share an isolated native SQLite database.
use super::*;
mod attunement;
mod privacy;
use bace_storage_codec::{ItemPlacementV2, ItemSaveV5};
use bace_wire::opcode::{GameActionType as A, GameEventType as E};

fn action(seq: u32, opcode: A, fields: &[u32]) -> Vec<u8> {
    let payload: Vec<u8> = fields.iter().flat_map(|v| v.to_le_bytes()).collect();
    bace_wire::GameActionEnvelope {
        sequence: seq,
        action: opcode,
        payload: &payload,
    }
    .encode(1024)
    .unwrap()
}
fn event(client: &client::Client, start: usize, kind: E) -> Option<Vec<u8>> {
    client.messages[start..].iter().find_map(|m| {
        let e = bace_wire::GameEventEnvelope::decode(&m.bytes, 4096).ok()?;
        (e.event == kind).then(|| e.payload.to_vec())
    })
}
// Pinned Player_Trade.cs:196–231,307–323. Observe actual queue-9
// messages on both sessions, independent of transport batching.
fn transient_text(client: &client::Client, start: usize) -> Vec<String> {
    client.messages[start..]
        .iter()
        .filter(|m| m.queue == 9)
        .filter_map(|m| bace_wire::GameEventEnvelope::decode(&m.bytes, 4096).ok())
        .filter(|e| e.event == E::CommunicationTransientString)
        .map(|e| bace_wire::Reader::new(e.payload).string16(1024).unwrap())
        .collect()
}
async fn assert_stack(runtime: &GameRuntime, item: u32, owner: u32, units: i32) {
    let row = runtime.bootstrap.store.load(item).await.unwrap().unwrap();
    let saved = ItemSaveV5::decode_or_migrate(&row.bytes, None).unwrap();
    assert!(matches!(saved.placement,ItemPlacementV2::Contained{container,..} if container==owner));
    assert_eq!(
        saved
            .entity
            .state
            .properties
            .ints
            .iter()
            .find(|p| p.id == 12)
            .unwrap()
            .value,
        units
    );
    assert_eq!(runtime.online_saves.item_baseline(item).unwrap().0, owner);
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn two_players_gift_and_trade() {
    let mut f = Box::pin(fixture_with_trade_funds(vec![], 0, 273)).await;
    let (mut second, key, other, _, _) =
        Box::pin(inventory::enter_second_player(&mut f, false)).await;
    let me = f.binding.actor;
    let purse = f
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
    second.send_message_on_queue(&f.runtime, key, 3, &ready);
    f.client.send_message_on_queue(&f.runtime, f.key, 3, &ready);
    second.send_message_on_queue(
        &f.runtime,
        key,
        3,
        &action(2, A::SetSingleCharacterOption, &[6, 1]),
    );
    second.send_message_on_queue(
        &f.runtime,
        key,
        3,
        &action(3, A::SetSingleCharacterOption, &[3, 0]),
    );
    poll_until_pair(&mut f.runtime, &mut f.client, &mut second, |r, _, _| {
        [me, other].iter().all(|&id| {
            r.visibility
                .service
                .test_accepted_view(id)
                .is_some_and(|v| v.grounded && !v.held)
        })
    })
    .await;
    let from = f.client.messages.len();
    let to = second.messages.len();
    f.client.send_message_on_queue(
        &f.runtime,
        f.key,
        3,
        &action(2, A::GiveObjectRequest, &[other.0, purse, 9]),
    );
    poll_until_pair(&mut f.runtime, &mut f.client, &mut second, |_, a, b| {
        assert!(
            event(a, from, E::InventoryServerSaveFailed).is_none(),
            "gift rejected"
        );
        event(b, to, E::InventoryPutObjInContainer)
            .is_some_and(|p| b.has_create(u32::from_le_bytes(p[..4].try_into().unwrap()), to))
    })
    .await;
    let put = event(&second, to, E::InventoryPutObjInContainer).unwrap();
    let split = u32::from_le_bytes(put[..4].try_into().unwrap());
    assert_eq!(put[4..8], other.0.to_le_bytes());
    assert_ne!(split, purse);
    assert!(second.has_create(split, to));
    assert_stack(&f.runtime, purse, me.0, 91).await;
    assert_stack(&f.runtime, split, other.0, 9).await;
    let from = f.client.messages.len();
    let to = second.messages.len();
    f.client.send_message_on_queue(
        &f.runtime,
        f.key,
        3,
        &action(3, A::OpenTradeNegotiations, &[other.0]),
    );
    poll_until_pair(&mut f.runtime, &mut f.client, &mut second, |_, a, b| {
        event(a, from, E::RegisterTrade).is_some() && event(b, to, E::RegisterTrade).is_some()
    })
    .await;
    assert_eq!(
        event(&f.client, from, E::RegisterTrade).unwrap()[..8],
        [me.0.to_le_bytes(), other.0.to_le_bytes()].concat()
    );
    assert_eq!(
        event(&second, to, E::RegisterTrade).unwrap()[..8],
        [me.0.to_le_bytes(), me.0.to_le_bytes()].concat()
    );
    let mut start = f.client.messages.len();
    f.client
        .send_message_on_queue(&f.runtime, f.key, 3, &action(4, A::AddToTrade, &[purse, 0]));
    poll_until_pair(&mut f.runtime, &mut f.client, &mut second, |_, a, b| {
        event(a, start, E::AddToTrade).is_some()
            && event(b, to, E::AddToTrade).is_some()
            && b.has_create(purse, to)
    })
    .await;
    assert!(second.has_create(purse, to));
    // ACE Player_Inventory rejects a move of an item being traded.
    start = f.client.messages.len();
    f.client.send_message_on_queue(
        &f.runtime,
        f.key,
        3,
        &action(5, A::PutItemInContainer, &[purse, me.0, 3]),
    );
    poll_until_pair(&mut f.runtime, &mut f.client, &mut second, |_, a, _| {
        event(a, start, E::InventoryServerSaveFailed).is_some_and(|p| p[..4] == purse.to_le_bytes())
    })
    .await;
    assert_stack(&f.runtime, purse, me.0, 91).await;
    start = f.client.messages.len();
    second.send_message_on_queue(&f.runtime, key, 3, &action(4, A::AddToTrade, &[split, 0]));
    poll_until_pair(&mut f.runtime, &mut f.client, &mut second, |_, a, _| {
        event(a, start, E::AddToTrade).is_some() && a.has_create(split, start)
    })
    .await;
    assert!(f.client.has_create(split, start));
    let names = [me, other].map(|actor| {
        f.runtime
            .online_saves
            .baseline(actor.0)
            .unwrap()
            .0
            .player
            .name
            .clone()
    });
    let mine = f.client.messages.len();
    let theirs = second.messages.len();
    second.send_message_on_queue(&f.runtime, key, 3, &action(5, A::DeclineTrade, &[]));
    poll_until_pair(&mut f.runtime, &mut f.client, &mut second, |_, a, b| {
        event(a, mine, E::DeclineTrade).is_some()
            && event(b, theirs, E::DeclineTrade).is_some()
            && transient_text(a, mine).len() == 1
            && transient_text(b, theirs).len() == 1
    })
    .await;
    for (client, start) in [(&f.client, mine), (&second, theirs)] {
        assert_eq!(
            event(client, start, E::DeclineTrade).unwrap(),
            other.0.to_le_bytes()
        );
        assert_eq!(
            transient_text(client, start),
            ["Trade confirmation failed..."]
        );
    }
    let mine = f.client.messages.len();
    let theirs = second.messages.len();
    let accept = action(6, A::AcceptTrade, &[other.0, 0, 0, 0, me.0, 1, 1]);
    f.client
        .send_message_on_queue(&f.runtime, f.key, 3, &accept);
    poll_until_pair(&mut f.runtime, &mut f.client, &mut second, |_, _, b| {
        event(b, to, E::AcceptTrade).is_some()
    })
    .await;
    // Both client-supplied acceptance flags are ignored. Each authenticated
    // connection must accept independently.
    assert_stack(&f.runtime, purse, me.0, 91).await;
    assert_stack(&f.runtime, split, other.0, 9).await;
    second.send_message_on_queue(&f.runtime, key, 3, &accept);
    poll_until_pair(&mut f.runtime, &mut f.client, &mut second, |_, a, b| {
        event(a, start, E::ResetTrade).is_some() && event(b, to, E::ResetTrade).is_some()
    })
    .await;
    assert_eq!(
        transient_text(&f.client, mine),
        [
            "You have accepted the offer".to_string(),
            format!("{} has accepted the offer", names[1]),
            "The items are being traded".to_string(),
        ]
    );
    assert_eq!(
        transient_text(&second, theirs),
        [
            format!("{} has accepted the offer", names[0]),
            "You have accepted the offer".to_string(),
            "The items are being traded".to_string(),
        ]
    );
    assert_stack(&f.runtime, purse, other.0, 91).await;
    assert_stack(&f.runtime, split, me.0, 9).await;
    second.disconnect(&f.runtime, key);
    poll_until_pair(&mut f.runtime, &mut f.client, &mut second, |r, a, _| {
        !r.sessions.contains_key(&key) && event(a, start, E::CloseTrade).is_some()
    })
    .await;
    f.shutdown().await;
}

async fn request(f: &mut EnteredFixture, bytes: &[u8], kind: E) -> Vec<u8> {
    let start = f.client.messages.len();
    f.client.send_message_on_queue(&f.runtime, f.key, 3, bytes);
    poll_until(&mut f.runtime, &mut f.client, |_, c| {
        event(c, start, kind).is_some()
    })
    .await;
    event(&f.client, start, kind).unwrap()
}
fn text_request(seq: u32, op: A, id: u32, text: &str) -> Vec<u8> {
    let mut w = bace_wire::Writer::new();
    w.u32(id);
    if op == A::BookModifyPage {
        w.u32(0);
    }
    w.string16(text).unwrap();
    bace_wire::GameActionEnvelope {
        sequence: seq,
        action: op,
        payload: &w.into_bytes(),
    }
    .encode(2048)
    .unwrap()
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn bound_book_rejects_direct_pages_and_writes() {
    use bace_storage_codec::{PackKey, PackLookup, PackRecord};
    let path = std::path::PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let generation = bace_storage_codec::load_manifest(&path, Default::default())
        .unwrap()
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    let key = PackKey {
        namespace: 1,
        id: 364,
    };
    let PackLookup::Record(row) = generation.lookup(key).unwrap() else {
        panic!("missing blank book");
    };
    let mut book = bace_content_tools::decode(row.bytes()).unwrap();
    crate::game_inventory::set(&mut book.properties.instance_ids, 31, 0x5abc_ffe9);
    book.properties.book_pages.push(bace_content::BookPage {
        author_id: 0x5abc_ffe9,
        author_name: Some("Fixture".into()),
        page_text: Some("Private book page".into()),
        ..Default::default()
    });
    let overlay = PackRecord {
        key,
        schema: 1,
        value: Some(bace_content_tools::compile_template(&book).unwrap()),
    };
    drop(generation);
    let mut f = Box::pin(fixture_with_trade_funds(vec![overlay], 0, 364)).await;
    let item = f
        .runtime
        .online_saves
        .inventory_baselines(f.binding.actor.0)
        .into_iter()
        .find(|i| i.entity.state.weenie_id == 364)
        .unwrap()
        .entity
        .object_id;
    let store = f.runtime.bootstrap.store.clone();
    let before = store.load(item).await.unwrap().unwrap();
    let start = f.client.messages.len();
    for bytes in [
        action(1, A::BookData, &[item]),
        action(2, A::BookPageData, &[item, 0]),
        action(3, A::BookAddPage, &[item]),
        text_request(4, A::SetInscription, item, "Tampered"),
    ] {
        f.client.send_message_on_queue(&f.runtime, f.key, 3, &bytes);
    }
    // A Use on the same ordered queue confirms processing reached this point.
    let denial = request(&mut f, &action(5, A::Use, &[item]), E::UseDone).await;
    assert_eq!(denial, 0x4beu32.to_le_bytes());
    for response in [
        E::BookDataResponse,
        E::BookPageDataResponse,
        E::BookAddPageResponse,
    ] {
        assert!(event(&f.client, start, response).is_none());
    }
    assert_eq!(store.load(item).await.unwrap().unwrap().bytes, before.bytes);
    f.shutdown().await;
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn native_blank_book_and_inscription() {
    let mut f = Box::pin(fixture_with_trade_funds(vec![], 0, 364)).await;
    let actor = f.binding.actor.0;
    let item = f
        .runtime
        .online_saves
        .inventory_baselines(actor)
        .into_iter()
        .find(|i| i.entity.state.weenie_id == 364)
        .unwrap()
        .entity
        .object_id;
    let open = request(&mut f, &action(1, A::Use, &[item]), E::BookDataResponse).await;
    assert_eq!(
        open[..20],
        [item, 50, 50, 1000, 0].map(u32::to_le_bytes).concat()
    );
    let add = request(
        &mut f,
        &action(2, A::BookAddPage, &[item]),
        E::BookAddPageResponse,
    )
    .await;
    assert_eq!(add, [item, 0, 1].map(u32::to_le_bytes).concat());
    let edit = request(
        &mut f,
        &text_request(3, A::BookModifyPage, item, "Félicitations"),
        E::BookModifyPageResponse,
    )
    .await;
    assert_eq!(edit, add);
    let page = request(
        &mut f,
        &action(4, A::BookPageData, &[item, 0]),
        E::BookPageDataResponse,
    )
    .await;
    let mut r = bace_wire::Reader::new(&page);
    assert_eq!(r.u32().unwrap(), item);
    assert_eq!(r.u32().unwrap(), 0);
    assert_eq!(r.u32().unwrap(), actor);
    let author = r.string16(128).unwrap();
    assert_eq!(
        author,
        f.runtime
            .online_saves
            .baseline(actor)
            .unwrap()
            .0
            .player
            .name
    );
    assert_eq!(r.string16(128).unwrap(), "Password is cheese");
    assert_eq!(r.u32().unwrap(), 0xffff0002);
    assert_eq!(r.u32().unwrap(), 1);
    assert_eq!(r.u32().unwrap(), 0);
    assert_eq!(r.string16(128).unwrap(), "Félicitations");
    f.client.send_message_on_queue(
        &f.runtime,
        f.key,
        3,
        &text_request(5, A::SetInscription, item, "Property of the guild"),
    );
    let open = request(
        &mut f,
        &action(6, A::BookData, &[item]),
        E::BookDataResponse,
    )
    .await;
    assert!(open.windows(21).any(|w| w == b"Property of the guild"));
    let store = f.runtime.bootstrap.store.clone();
    let row = store.load(item).await.unwrap().unwrap();
    let saved = ItemSaveV5::decode_or_migrate(&row.bytes, None).unwrap();
    let props = &saved.entity.state.properties;
    assert_eq!(
        props.book_pages[0].page_text.as_deref(),
        Some("Félicitations")
    );
    assert!(
        props
            .instance_ids
            .iter()
            .any(|p| p.id == 7 && p.value == actor)
    );
    assert!(
        props
            .strings
            .iter()
            .any(|p| p.id == 7 && p.value == "Property of the guild")
    );
    let rejected = request(
        &mut f,
        &text_request(7, A::BookModifyPage, item, &"a".repeat(1001)),
        E::BookModifyPageResponse,
    )
    .await;
    assert_eq!(rejected, [item, 0, 0].map(u32::to_le_bytes).concat());
    assert_eq!(store.load(item).await.unwrap().unwrap().bytes, row.bytes);
    let deleted = request(
        &mut f,
        &action(8, A::BookDeletePage, &[item, 0]),
        E::BookDeletePageResponse,
    )
    .await;
    assert_eq!(deleted, add);
    let row = store.load(item).await.unwrap().unwrap();
    let saved = ItemSaveV5::decode_or_migrate(&row.bytes, None).unwrap();
    assert!(saved.entity.state.properties.book_pages.is_empty());
    f.shutdown().await;
}

#[path = "exchange/ground.rs"]
mod ground;
