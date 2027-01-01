use super::*;
use crate::game_runtime::tests::entered::{fixture_with_trade_funds, poll_until};
use bace_storage_codec::{PackKey, PackLookup, PackRecord};
use bace_wire::opcode::{GameActionType, GameEventType};

const VENDOR: EntityId = EntityId(0x7f00_a001);
const GOODS: u32 = 12748;
const TOKEN: u32 = 0x000f_8001;
const PYREALS: u32 = 273;

// ACE Vendor.ApproachVendor and EmoteManager.DoVendorEmote at 47edade3.
// Each accepted interaction selects its subtype followed by a separate
// HeartBeat. Use unambiguous texts in the private alternate-currency shop.
const SCRIPT: [&str; 5] = [
    "Merchant opened",
    "Merchant closed",
    "Merchant sold",
    "Merchant bought",
    "Merchant beat",
];

async fn check_script(
    f: &mut crate::game_runtime::tests::entered::EnteredFixture,
    currency: u32,
    expected: &[usize],
) {
    if currency == PYREALS {
        return;
    }
    poll_until(&mut f.runtime, &mut f.client, |_, c| {
        c.messages
            .iter()
            .filter(|msg| {
                msg.bytes
                    .windows(SCRIPT[4].len())
                    .any(|b| b == SCRIPT[4].as_bytes())
            })
            .count()
            >= expected.len() / 2
    })
    .await;
    let received = f
        .client
        .messages
        .iter()
        .filter_map(|msg| {
            SCRIPT
                .iter()
                .position(|text| msg.bytes.windows(text.len()).any(|b| b == text.as_bytes()))
        })
        .collect::<Vec<_>>();
    assert_eq!(received, expected);
}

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
        vendor.properties.emotes = SCRIPT
            .iter()
            .enumerate()
            .map(|(index, text)| bace_content::Emote {
                category: 2,
                vendor_type: Some(index as i32 + 1),
                probability: 1.,
                actions: vec![bace_content::EmoteAction {
                    r#type: if index == 4 { 18 } else { 10 },
                    message: Some((*text).into()),
                    ..Default::default()
                }],
                ..Default::default()
            })
            .collect();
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
    check_script(&mut f, currency, &[0, 4]).await;
    let stock = f.runtime.vendors.shops[&VENDOR].listing.items[0].object_id;
    if currency != PYREALS {
        assert_eq!(currency_from_last_listing(&f), Some((currency, 100)));
    }
    let first = f.client.messages.len();
    request(&mut f, GameActionType::Buy, &trade_payload(stock));
    wait_for_trade(&mut f, first).await;
    check_script(&mut f, currency, &[0, 4, 3, 4]).await;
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
    check_script(&mut f, currency, &[0, 4, 3, 4, 2, 4]).await;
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
    check_script(&mut f, currency, &[0, 4, 3, 4, 2, 4, 0, 4]).await;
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

#[tokio::test]
#[ignore = "requires SQLite, approved DATs, and accepted full native pack"]
async fn authenticated_shop_backpack_then_strength_service_persists_both_without_granting_service_item()
 {
    let (mut records, area) = commerce_records(PYREALS);
    let path = std::path::PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let generation = bace_storage_codec::load_manifest(&path, Default::default())
        .unwrap()
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    let read = |id| {
        let PackLookup::Record(row) = generation.lookup(PackKey { namespace: 1, id }).unwrap()
        else {
            panic!()
        };
        bace_content_tools::decode(row.bytes()).unwrap()
    };
    let mut vendor = read(12718);
    vendor.properties.create_list = vec![row(136, 4, -1), row(4384, 4, -1)];
    crate::game_inventory::set(&mut vendor.properties.floats, 38, 1.);
    vendor.properties.data_ids.retain(|p| p.id != 57);
    records.retain(|r| r.key.namespace != 1 || !matches!(r.key.id, 12718 | 136 | 4384));
    records.push(record(&vendor));
    for id in [136, 4384] {
        let mut stock = read(id);
        crate::game_inventory::set(&mut stock.properties.ints, 19, 20);
        records.push(record(&stock));
    }
    records.sort_by_key(|r| r.key);
    let mut f = Box::pin(fixture_with_trade_funds(records, area, PYREALS)).await;
    let actor = f.binding.actor.0;
    let store = f.runtime.bootstrap.store.clone();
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
    let first = f.runtime.vendors.shops[&VENDOR].listing.items[0].object_id;
    let second = f.runtime.vendors.shops[&VENDOR].listing.items[1].object_id;
    let balance = |f: &crate::game_runtime::tests::entered::EnteredFixture| {
        f.runtime
            .online_saves
            .inventory_baselines(actor)
            .iter()
            .filter(|s| s.entity.state.weenie_id == PYREALS)
            .map(|i| int(&i.entity.state, 12).unwrap_or(1))
            .sum::<i32>()
    };
    let funds = balance(&f);
    let start = f.client.messages.len();
    request(&mut f, GameActionType::Buy, &trade_payload(first));
    wait_for_trade(&mut f, start).await;
    assert_eq!(balance(&f), funds - 20);
    let bag = f
        .runtime
        .online_saves
        .inventory_baselines(actor)
        .into_iter()
        .find(|s| s.entity.state.weenie_id == 136 && s.source_destination == Some(4))
        .unwrap();
    let saved = ItemSaveV5::decode(
        &store
            .load(bag.entity.object_id)
            .await
            .unwrap()
            .unwrap()
            .bytes,
    )
    .unwrap();
    assert!(
        matches!(saved.placement,bace_storage_codec::ItemPlacementV2::Contained{container,pack_slot:true,..} if container==actor)
    );
    let start = f.client.messages.len();
    request(&mut f, GameActionType::Buy, &trade_payload(second));
    wait_for_trade(&mut f, start).await;
    assert_eq!(balance(&f), funds - 40);
    assert!(
        f.client.messages[start..]
            .iter()
            .any(|m| is_event(&m.bytes, GameEventType::MagicUpdateEnchantment))
    );
    assert!(
        !f.runtime
            .online_saves
            .inventory_baselines(actor)
            .iter()
            .any(|s| s.entity.state.weenie_id == 4384)
    );
    let saved =
        bace_storage_codec::PlayerSaveV6::decode(&store.load(actor).await.unwrap().unwrap().bytes)
            .unwrap();
    assert!(
        saved
            .enchantments
            .iter()
            .any(|e| e.spell_id == 1 && e.caster_object_id == VENDOR.0)
    );
    f.shutdown().await;
}

#[test]
#[ignore = "requires the pinned v0.9.295 complete BACE_WORLD_MANIFEST and approved DATs"]
fn approved_generic_vendor_services_resolve_to_supported_effects() {
    use crate::server_magic_assets::{ServerMagicAssets, ServerMagicWork};
    use bace_magic::SpellEffect;
    use std::{path::PathBuf, sync::Arc};
    let path = PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let generation = Arc::new(
        bace_storage_codec::load_manifest(&path, Default::default())
            .unwrap()
            .open(path.parent().unwrap(), Default::default())
            .unwrap(),
    );
    let dat = PathBuf::from(std::env::var_os("BACE_DAT_DIRECTORY").unwrap());
    let mut assets = ServerMagicAssets::open(&crate::region_activation::RegionAssetManifest {
        portal: dat.join("client_portal.dat"),
        cell: dat.join("client_cell_1.dat"),
        portal_sha256: "dc6e500ba22e6b186db7171e3f3345238b6444c85d798adc85e550973b8d12e4".into(),
        cell_sha256: "6db0abf00fbceed62c3f1ee842ee7c1f423d732bed77a5b7c102ee89a52ab99e".into(),
        store: None,
    })
    .unwrap();
    let mut cursor = Some(PackKey {
        namespace: 0,
        id: u64::MAX,
    });
    let mut counts = [0; 3];
    'read: loop {
        let rows = generation.scan(cursor, 256).unwrap();
        if rows.is_empty() {
            break;
        }
        for (key, lookup) in rows {
            cursor = Some(key);
            if key.namespace != 1 {
                break 'read;
            }
            let PackLookup::Record(row) = lookup else {
                continue;
            };
            let item = bace_content_tools::decode(row.bytes()).unwrap();
            if item.weenie_type != 1 || !item.properties.bools.iter().any(|p| p.id == 51 && p.value)
            {
                continue;
            }
            let spell = item
                .properties
                .data_ids
                .iter()
                .find(|p| p.id == 28)
                .unwrap()
                .value;
            let prepared = assets
                .prepare(&ServerMagicWork {
                    token: 1,
                    actor: VENDOR,
                    source_revision: 0,
                    source: Arc::new(item),
                    generation: generation.clone(),
                    spell,
                    instant: true,
                    motion: None,
                })
                .unwrap_or_else(|e| panic!("Vendor stock {} spell {spell} {e}", key.id));
            let def = prepared.spell.definition;
            assert_eq!(def.spell.spell.id, spell);
            match &def.spell.spell.effect {
                SpellEffect::Enchantment(spec)
                    if spec.beneficial
                        && spec.duration > 0.
                        && spec.set_id.is_none()
                        && def.metadata.is_some() =>
                {
                    counts[0] += 1
                }
                SpellEffect::Boost {
                    minimum, maximum, ..
                } if *minimum > 0 && *maximum > 0 => counts[1] += 1,
                SpellEffect::Dispel(spec) if spec.harmful && spec.beneficial => counts[2] += 1,
                effect => panic!(
                    "Unsupported vendor stock {} spell {spell} {effect:?}",
                    key.id
                ),
            }
        }
    }
    assert_eq!(counts, [54, 9, 6]);
}
