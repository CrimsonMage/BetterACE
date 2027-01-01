use super::*;
use crate::game_runtime::tests::entered::{fixture_with_trade_funds, poll_until};
use bace_storage_codec::{PackKey, PackLookup, PackRecord};
use bace_wire::opcode::{GameActionType, GameEventType};

const VENDOR: EntityId = EntityId(0x7f00_a001);
const GOODS: u32 = 12748;
const TOKEN: u32 = 0x000f_8001;
const PYREALS: u32 = 273;

fn commerce_records(currency: u32) -> (Vec<PackRecord>, u32) {
    let (mut records, area) = nearby_academy_shop_records();
    let path = std::path::PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let manifest = bace_storage_codec::load_manifest(&path, Default::default()).unwrap();
    let generation = manifest
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    let read = |id| {
        let PackLookup::Record(record) = generation.lookup(PackKey { namespace: 1, id }).unwrap()
        else {
            panic!("commerce test template {id} missing")
        };
        bace_content_tools::decode(record.bytes()).unwrap()
    };
    let mut vendor = read(12718);
    vendor.properties.create_list = vec![row(GOODS, 4, -1)];
    crate::game_inventory::set(&mut vendor.properties.ints, 74, i32::MAX);
    crate::game_inventory::set(&mut vendor.properties.floats, 37, 0.5);
    crate::game_inventory::set(&mut vendor.properties.floats, 38, 1.0);
    vendor.properties.data_ids.retain(|p| p.id != 57);
    if currency != PYREALS {
        crate::game_inventory::set(&mut vendor.properties.data_ids, 57, currency);
        let mut token = read(PYREALS.into());
        token.weenie_id = TOKEN;
        token.class_name = "commerce-fixture-token".into();
        crate::game_inventory::set(&mut token.properties.strings, 1, "Shop Token".into());
        crate::game_inventory::set(&mut token.properties.strings, 20, "Shop Tokens".into());
        records.push(record(&token));
    }
    let mut goods = read(GOODS.into());
    crate::game_inventory::set(&mut goods.properties.ints, 19, 20);
    crate::game_inventory::set(&mut goods.properties.bools, 23, true);
    crate::game_inventory::set(&mut goods.properties.bools, 69, true);
    goods.properties.ints.retain(|p| p.id != 11 && p.id != 12);
    records.extend([record(&vendor), record(&goods)]);
    records.sort_by_key(|record| record.key);
    (records, area)
}

fn record(source: &WeenieV1) -> PackRecord {
    PackRecord {
        key: PackKey {
            namespace: 1,
            id: source.weenie_id.into(),
        },
        schema: 1,
        value: Some(bace_content_tools::compile_template(source).unwrap()),
    }
}

async fn trade(currency: u32) {
    let (records, area) = commerce_records(currency);
    let mut f = fixture_with_trade_funds(records, area, currency).await;
    let actor = f.binding.actor.0;
    let store = f.runtime.bootstrap.store.clone();
    let funds = f
        .runtime
        .online_saves
        .inventory_baselines(actor)
        .into_iter()
        .filter(|row| row.entity.state.weenie_id == currency)
        .map(|row| {
            (
                row.entity.object_id,
                int(&row.entity.state, 12).unwrap_or(1),
            )
        })
        .collect::<Vec<_>>();
    assert!(funds.iter().any(|(_, stack)| *stack == 100), "seeded funds");
    poll_until(&mut f.runtime, &mut f.client, |r, c| {
        c.has_create(VENDOR.0, 0) && r.npc.vendor_registration(VENDOR).is_some()
    })
    .await;
    request(&mut f, GameActionType::Use, &VENDOR.0.to_le_bytes());
    let key = f.key;
    poll_until(&mut f.runtime, &mut f.client, |r, c| {
        r.vendors.open.get(&key) == Some(&VENDOR)
            && c.messages
                .iter()
                .any(|m| is_event(&m.bytes, GameEventType::ApproachVendor))
    })
    .await;
    let stock = f.runtime.vendors.shops[&VENDOR].listing.items[0].object_id;
    if currency != PYREALS {
        assert_eq!(currency_from_last_listing(&f), Some((currency, 100)));
    }
    let first = f.client.messages.len();
    request(&mut f, GameActionType::Buy, &trade_payload(stock));
    wait_for_trade(&mut f, first).await;
    let mut debited = 0;
    for (id, before) in funds {
        let item = ItemSaveV5::decode(&store.load(id).await.unwrap().unwrap().bytes).unwrap();
        let after = if item.placement == bace_storage_codec::ItemPlacementV2::Removed {
            0
        } else {
            int(&item.entity.state, 12).unwrap_or(1)
        };
        debited += before - after;
    }
    assert_eq!(debited, 20, "purchase debited selected currency");
    let acquired = f
        .runtime
        .online_saves
        .inventory_baselines(actor)
        .into_iter()
        .find(|row| row.entity.state.weenie_id == GOODS && row.source_destination == Some(4))
        .expect("committed purchase grant")
        .entity
        .object_id;

    let first = f.client.messages.len();
    request(&mut f, GameActionType::Sell, &trade_payload(acquired));
    wait_for_trade(&mut f, first).await;
    let sold = ItemSaveV5::decode(&store.load(acquired).await.unwrap().unwrap().bytes).unwrap();
    assert_eq!(sold.placement, bace_storage_codec::ItemPlacementV2::Removed);
    assert!(
        !f.runtime
            .online_saves
            .inventory_baselines(actor)
            .iter()
            .any(|row| row.entity.object_id == acquired)
    );
    assert!(
        f.runtime
            .online_saves
            .inventory_baselines(actor)
            .iter()
            .any(|row| row.entity.state.weenie_id == PYREALS
                && int(&row.entity.state, 12) == Some(10)),
        "sale paid 10 Pyreals"
    );
    if currency != PYREALS {
        assert_eq!(currency_from_last_listing(&f), Some((currency, 80)));
        let start = f.client.messages.len();
        let mut too_expensive = trade_payload(stock);
        too_expensive[8..12].copy_from_slice(&5u32.to_le_bytes());
        request(&mut f, GameActionType::Buy, &too_expensive);
        poll_until(&mut f.runtime, &mut f.client, |r, c| {
            !r.vendors.has_pending()
                && c.messages[start..]
                    .iter()
                    .any(|m| is_event(&m.bytes, GameEventType::InventoryServerSaveFailed))
        })
        .await;
        assert_eq!(
            f.runtime
                .online_saves
                .inventory_baselines(actor)
                .iter()
                .filter(|row| row.entity.state.weenie_id == TOKEN)
                .map(|row| int(&row.entity.state, 12).unwrap_or(1))
                .sum::<i32>(),
            80,
        );
    }
    // A second opening uses the same resident stock and refreshes the current balance.
    let first = f.client.messages.len();
    request(&mut f, GameActionType::Use, &VENDOR.0.to_le_bytes());
    poll_until(&mut f.runtime, &mut f.client, |r, c| {
        !r.vendors.has_pending()
            && c.messages[first..]
                .iter()
                .any(|m| is_event(&m.bytes, GameEventType::ApproachVendor))
    })
    .await;
    assert_eq!(
        f.runtime.vendors.shops[&VENDOR].listing.items[0].object_id,
        stock
    );
    f.shutdown().await;
}

fn int(source: &WeenieV1, id: u32) -> Option<i32> {
    source
        .properties
        .ints
        .iter()
        .find(|p| p.id == id)
        .map(|p| p.value)
}

fn is_event(bytes: &[u8], event: GameEventType) -> bool {
    bytes.get(12..16) == Some(event.0.to_le_bytes().as_slice())
}

fn currency_from_last_listing(
    f: &crate::game_runtime::tests::entered::EnteredFixture,
) -> Option<(u32, u32)> {
    let bytes = &f
        .client
        .messages
        .iter()
        .rev()
        .find(|m| is_event(&m.bytes, GameEventType::ApproachVendor))?
        .bytes;
    Some((
        u32::from_le_bytes(bytes[44..48].try_into().ok()?),
        u32::from_le_bytes(bytes[48..52].try_into().ok()?),
    ))
}

fn trade_payload(item: u32) -> Vec<u8> {
    [VENDOR.0, 1, 1, item]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect()
}

fn request(
    f: &mut crate::game_runtime::tests::entered::EnteredFixture,
    action: GameActionType,
    payload: &[u8],
) {
    let request = GameActionEnvelope {
        sequence: 2,
        action,
        payload,
    }
    .encode(4096)
    .unwrap();
    f.client
        .send_message_on_queue(&f.runtime, f.key, 3, &request);
}

async fn wait_for_trade(f: &mut crate::game_runtime::tests::entered::EnteredFixture, start: usize) {
    poll_until(&mut f.runtime, &mut f.client, |r, c| {
        !r.vendors.has_pending()
            && c.messages[start..]
                .iter()
                .any(|m| is_event(&m.bytes, GameEventType::UseDone))
    })
    .await;
    assert!(
        f.client.messages[start..]
            .iter()
            .any(|m| is_event(&m.bytes, GameEventType::ApproachVendor)),
        "trade did not publish committed listing"
    );
}

#[tokio::test]
#[ignore = "requires SQLite, approved DATs, and accepted full native pack"]
async fn authenticated_resident_shop_pyreal_purchase_and_sale() {
    trade(PYREALS).await;
}

#[tokio::test]
#[ignore = "requires SQLite, approved DATs, and accepted full native pack"]
async fn authenticated_resident_shop_alternate_currency_purchase_and_sale() {
    trade(TOKEN).await;
}
