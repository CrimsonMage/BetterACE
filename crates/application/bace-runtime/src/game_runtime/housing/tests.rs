use super::*;
use crate::game_runtime::tests::entered::{fixture_with_trade_funds, poll_until};
use bace_content::{CreateListEntry, InstanceLinkIndexV1, InstanceLinkTargetV1, WorldRecordV1};
use bace_storage_codec::{ItemSaveV5, PackKey, PackLookup, PackRecord};
use bace_wire::opcode::GameEventType;

pub(in crate::game_runtime) fn nearby_dwelling() -> (Vec<PackRecord>, u32, u32, u32) {
    dwelling_records(None)
}

fn dwelling_records(crier_id: Option<u32>) -> (Vec<PackRecord>, u32, u32, u32) {
    let (rows, area) = crate::game_runtime::vendors::tests::nearby_academy_shop_records();
    let record = bace_content_tools::decode_world_record(rows[1].value.as_ref().unwrap()).unwrap();
    let WorldRecordV1::LandblockInstance(nearby) = record else {
        panic!("nearby housing fixture position");
    };
    let mut index =
        bace_content_tools::decode_landblock_index(rows[0].value.as_ref().unwrap()).unwrap();
    let block = index.landblock;
    let house = 0x7000_0eeeu32 | (u32::from(block) << 12);
    let crystal = house + 1;
    let house_template = 0x000f_9000;
    let slumlord_template = house_template + 1;
    index.instance_ids.retain(|&id| id != nearby.guid);
    index.instance_ids.extend([house, crystal]);
    index.instance_ids.extend(crier_id);
    index.instance_ids.sort_unstable();
    let path = std::path::PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let manifest = bace_storage_codec::load_manifest(&path, Default::default()).unwrap();
    let generation = manifest
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    let original = |class| {
        let PackLookup::Record(record) = generation
            .lookup(PackKey {
                namespace: 1,
                id: class,
            })
            .unwrap()
        else {
            panic!("approved housing template missing");
        };
        bace_content_tools::decode(record.bytes()).unwrap()
    };
    let mut apartment = original(15452);
    apartment.weenie_id = house_template;
    apartment.class_name = "housingfixtureapartment".into();
    crate::game_inventory::set(&mut apartment.properties.data_ids, 42, 0xf9000);
    assert_eq!(source::int(&apartment, 155), 4);
    let mut slumlord = original(12461);
    slumlord.weenie_id = slumlord_template;
    slumlord.class_name = "housingfixtureslumlord".into();
    slumlord
        .properties
        .ints
        .retain(|property| ![86, 163].contains(&property.id));
    slumlord
        .properties
        .bools
        .retain(|property| property.id != 76);
    crate::game_inventory::set(&mut slumlord.properties.floats, 54, 10.0);
    slumlord.properties.create_list = [(16, 20), (32, 15)]
        .into_iter()
        .map(|(dest, count)| CreateListEntry {
            database_record_id: dest as u32,
            destination_type: dest,
            weenie_class_id: 273,
            stack_size: count,
            palette: 0,
            shade: 0.0,
            try_to_bond: false,
        })
        .collect();
    let mut home_instance = nearby.clone();
    home_instance.guid = house;
    home_instance.weenie_class_id = house_template;
    home_instance.origin_x += 15.0;
    let mut slumlord_instance = nearby.clone();
    slumlord_instance.guid = crystal;
    slumlord_instance.weenie_class_id = slumlord_template;
    slumlord_instance.is_link_child = true;
    let mut records = vec![
        pack_record(
            1,
            house_template,
            bace_content_tools::compile_template(&apartment).unwrap(),
        ),
        pack_record(
            1,
            slumlord_template,
            bace_content_tools::compile_template(&slumlord).unwrap(),
        ),
        pack_record(
            2,
            block as u32,
            bace_content_tools::compile_landblock_index(&index).unwrap(),
        ),
        pack_record(
            3,
            house,
            bace_content_tools::compile_instance_link_index(&InstanceLinkIndexV1 {
                parent_guid: house,
                children: vec![InstanceLinkTargetV1 {
                    link_id: 0xf9000,
                    child_guid: crystal,
                }],
            })
            .unwrap(),
        ),
    ];
    for instance in [home_instance, slumlord_instance] {
        records.push(pack_record(
            20,
            instance.guid,
            bace_content_tools::compile_world_record(&WorldRecordV1::LandblockInstance(instance))
                .unwrap(),
        ));
    }
    if let Some(crier_id) = crier_id {
        // Synthetic location and radius. The two acceptance flags are from the
        // actual Aluvian Town Crier in the accepted pack.
        let mut crier = original(5772);
        assert!(
            [8, 79].into_iter().all(|id| crier
                .properties
                .bools
                .iter()
                .any(|p| p.id == id && p.value))
        );
        crier.weenie_id = house_template + 2;
        crier.class_name = "deedfixturecrier".into();
        crate::game_inventory::set(&mut crier.properties.floats, 54, 0.7);
        let mut instance = nearby;
        instance.guid = crier_id;
        instance.weenie_class_id = crier.weenie_id;
        place_crier(&mut instance, &crier, &generation);
        records.push(pack_record(
            1,
            crier.weenie_id,
            bace_content_tools::compile_template(&crier).unwrap(),
        ));
        records.push(pack_record(
            20,
            crier_id,
            bace_content_tools::compile_world_record(&WorldRecordV1::LandblockInstance(instance))
                .unwrap(),
        ));
    }
    records.sort_by_key(|row| row.key);
    (records, area, house, crystal)
}

pub(in crate::game_runtime) fn pack_record(
    namespace: u16,
    id: u32,
    payload: Vec<u8>,
) -> PackRecord {
    PackRecord {
        key: PackKey {
            namespace,
            id: u64::from(id),
        },
        schema: 1,
        value: Some(payload),
    }
}

pub(in crate::game_runtime) fn event(bytes: &[u8], event: GameEventType) -> bool {
    bytes.get(12..16) == Some(event.0.to_le_bytes().as_slice())
}

pub(in crate::game_runtime) fn request(
    f: &mut crate::game_runtime::tests::entered::EnteredFixture,
    op: GameActionType,
    words: &[u32],
) {
    let payload = words
        .iter()
        .flat_map(|word| word.to_le_bytes())
        .collect::<Vec<_>>();
    let wire = GameActionEnvelope {
        sequence: 2,
        action: op,
        payload: &payload,
    }
    .encode(4096)
    .unwrap();
    f.client.send_message_on_queue(&f.runtime, f.key, 3, &wire);
}

#[tokio::test]
#[ignore = "requires SQLite, approved DATs, and the accepted native pack"]
async fn authenticated_dwelling_purchase_rent_and_renewal() {
    let (records, area, house_id, crystal) = nearby_dwelling();
    let mut f = fixture_with_trade_funds(records, area, 273).await;
    let actor = f.binding.actor.0;
    let key = f.key;
    let store = f.runtime.bootstrap.store.clone();
    // A startup transaction can hold the fixture write lock until the
    // runtime polls it. Keep serving the original player during guest setup.
    let mut seed = Box::pin(create_guest(&store));
    let guest = loop {
        tokio::select! {
            guest = &mut seed => break guest,
            () = tokio::time::sleep(Duration::from_millis(5)) => {
                let elapsed = f.runtime.clock.monotonic.elapsed();
                f.runtime.poll(elapsed).unwrap();
                f.client.drain(&f.runtime);
            }
        }
    };
    let purse = f
        .runtime
        .online_saves
        .inventory_baselines(actor)
        .into_iter()
        .find(|row| row.entity.state.weenie_id == 273 && source::int(&row.entity.state, 12) == 100)
        .expect("seeded test currency")
        .entity
        .object_id;
    poll_until(&mut f.runtime, &mut f.client, |r, c| {
        c.has_create(crystal, 0) && r.visibility.service.knows(key, EntityId(crystal))
    })
    .await;
    request(&mut f, GameActionType::Use, &[crystal]);
    poll_until(&mut f.runtime, &mut f.client, |_, c| {
        c.messages
            .iter()
            .any(|m| event(&m.bytes, GameEventType::HouseProfile))
    })
    .await;
    let start = f.client.messages.len();
    request(&mut f, GameActionType::BuyHouse, &[crystal, 1, purse]);
    poll_until(&mut f.runtime, &mut f.client, |r, c| {
        !r.housing.blocks(key)
            && c.messages[start..].iter().any(|m| {
                event(&m.bytes, GameEventType::HouseData)
                    || event(&m.bytes, GameEventType::HouseStatus)
            })
    })
    .await;
    let house =
        HouseSaveV3::decode_migrate(&store.load(house_id).await.unwrap().unwrap().bytes).unwrap();
    assert_eq!(house.owner_id, Some(actor));
    assert_eq!(house.rent[0].paid, 0);
    assert!(
        f.runtime
            .online_saves
            .inventory_baselines(actor)
            .iter()
            .any(|row| row.entity.state.weenie_id == 9549)
    );
    let coin = ItemSaveV5::decode(&store.load(purse).await.unwrap().unwrap().bytes).unwrap();
    assert_eq!(source::int(&coin.entity.state, 12), 80);
    let start = f.client.messages.len();
    request(&mut f, GameActionType::RentHouse, &[crystal, 1, purse]);
    poll_until(&mut f.runtime, &mut f.client, |r, c| {
        !r.housing.blocks(key)
            && c.messages[start..].iter().any(|m| {
                event(&m.bytes, GameEventType::HouseData)
                    || event(&m.bytes, GameEventType::HouseStatus)
            })
    })
    .await;
    let rented =
        HouseSaveV3::decode_migrate(&store.load(house_id).await.unwrap().unwrap().bytes).unwrap();
    assert_eq!(rented.rent[0].paid, 15);
    let coin = ItemSaveV5::decode(&store.load(purse).await.unwrap().unwrap().bytes).unwrap();
    assert_eq!(source::int(&coin.entity.state, 12), 65);
    f.runtime.clock.unix_millis = (u64::try_from(rented.rent_due_at).unwrap() + 1) * 1000;
    f.runtime.housing.maintenance.next_scan = Duration::ZERO;
    let start = f.client.messages.len();
    poll_until(&mut f.runtime, &mut f.client, |r, c| {
        !r.housing.blocks(key)
            && c.messages[start..]
                .iter()
                .any(|m| event(&m.bytes, GameEventType::HouseData))
    })
    .await;
    let renewed =
        HouseSaveV3::decode_migrate(&store.load(house_id).await.unwrap().unwrap().bytes).unwrap();
    assert_eq!(renewed.owner_id, Some(actor));
    assert!(renewed.rent_due_at > rented.rent_due_at);
    assert_eq!(renewed.rent[0].paid, 0);
    Box::pin(verify_permissions(&mut f, house_id, guest)).await;
    assert!(
        !f.runtime
            .online_saves
            .inventory_baselines(actor)
            .iter()
            .any(|row| row.entity.state.weenie_id == 9549)
    );
    f.shutdown().await;
}

// The fixture's online player can be autosaving while the offline account
// is seeded. Only retry a known rolled-back writer contention during setup.
async fn seed_write<T>(mut write: impl AsyncFnMut() -> Result<T, bace_db_sqlite::StoreError>) -> T {
    let mut retries = 0;
    loop {
        match write().await {
            Ok(value) => return value,
            Err(error) if error.writer_contended() && retries < 4 => {
                retries += 1;
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            Err(error) => panic!("failed to seed offline housing guest: {error}"),
        }
    }
}

async fn create_guest(store: &bace_db_sqlite::SqliteStore) -> u32 {
    use bace_auth::{
        AccountName, AccountRepository, CreateAccountOutcome, NewAccount, PasswordService,
    };
    let new = NewAccount {
        name: AccountName::parse("guestaccount").unwrap(),
        password_hash: PasswordService::new(1)
            .unwrap()
            .hash(b"synthetic-password")
            .unwrap(),
    };
    let CreateAccountOutcome::Created(account) =
        seed_write(async || store.create(new.clone()).await).await
    else {
        panic!("new guest account")
    };
    let object_id = seed_write(async || store.allocate_player_id().await).await;
    let guest = bace_storage_codec::PlayerSaveV1 {
        entity: bace_storage_codec::EntitySaveV1 {
            object_id,
            template_revision: 1,
            mutation_revision: 1,
            state: bace_content::WeenieV1 {
                schema_version: 1,
                weenie_id: 1,
                class_name: "player".into(),
                weenie_type: 10,
                last_modified: None,
                properties: Default::default(),
            },
        },
        account_id: account.id.0,
        name: "Guest".into(),
        metadata: Default::default(),
        quests: vec![],
    };
    seed_write(async || store.create_player(&guest, 0, 11, &[]).await).await;
    object_id
}

async fn verify_permissions(
    f: &mut crate::game_runtime::tests::entered::EnteredFixture,
    house_id: u32,
    guest: u32,
) {
    use GameActionType as Op;
    let store = f.runtime.bootstrap.store.clone();
    let key = f.key;
    let read = || async {
        HouseSaveV3::decode_migrate(&store.load(house_id).await.unwrap().unwrap().bytes).unwrap()
    };
    let mut generation = read().await.access_generation;
    // Pinned ACE GameActionHouse*.cs, Player_House.cs and GameEventHouseUpdateHAR.
    // An offline guest must resolve by name, and ordinary re-invitation must
    // leave a storage grant alone. Revoking storage keeps dwelling access.
    for (index, (op, named, flag, expected, changed)) in [
        (Op::AddPermanentGuest, true, None, 1, true),
        (Op::ChangeStoragePermission, true, Some(1), 3, true),
        (Op::AddPermanentGuest, true, None, 3, false),
        (Op::RequestFullGuestList, false, None, 3, false),
        (Op::ChangeStoragePermission, true, Some(0), 1, true),
        (Op::AddAllStoragePermission, false, None, 3, true),
        (Op::RemoveAllStoragePermission, false, None, 1, true),
        (Op::RemovePermanentGuest, true, None, 0, true),
        (Op::ChangeStoragePermission, true, Some(0), 0, false),
        (Op::ChangeStoragePermission, true, Some(1), 3, true),
        (Op::RemoveAllPermanentGuests, false, None, 0, true),
        (Op::ChangeStoragePermission, true, Some(1), 3, true),
        (Op::SetOpenHouseStatus, false, Some(1), 3, true),
        (Op::SetHooksVisibility, false, Some(0), 3, true),
        (Op::BootSpecificHouseGuest, true, None, 3, false),
        (Op::BootEveryone, false, None, 3, false),
    ]
    .into_iter()
    .enumerate()
    {
        let mut bytes = bace_wire::Writer::new();
        if named {
            bytes.string16("gUeSt").unwrap();
        }
        if let Some(flag) = flag {
            bytes.u32(flag);
        }
        let payload = bytes.into_bytes();
        let wire = GameActionEnvelope {
            sequence: index as u32 + 11,
            action: op,
            payload: &payload,
        }
        .encode(4096)
        .unwrap();
        let start = f.client.messages.len();
        f.client.send_message_on_queue(&f.runtime, key, 3, &wire);
        poll_until(&mut f.runtime, &mut f.client, |r, c| {
            !r.housing.blocks(key)
                && c.messages[start..].iter().any(|m| {
                    event(&m.bytes, GameEventType::UpdateHAR)
                        || event(&m.bytes, GameEventType::WeenieError)
                        || event(&m.bytes, GameEventType::HouseStatus)
                })
        })
        .await;
        let har = &f.client.messages[start..]
            .iter()
            .find(|m| event(&m.bytes, GameEventType::UpdateHAR))
            .unwrap_or_else(|| panic!("missing UpdateHAR after {op:?}"))
            .bytes;
        if let Some(feedback) = match op {
            Op::BootSpecificHouseGuest => Some("is not online."),
            Op::BootEveryone => Some("There is no one else on your property."),
            _ => None,
        } {
            assert!(f.client.messages[start..].iter().any(|msg| {
                msg.bytes
                    .windows(feedback.len())
                    .any(|t| t == feedback.as_bytes())
            }));
        }
        // ACE HouseAccessExtensions.Write and GuestInfoExtensions.Write.
        assert_eq!(&har[16..20], &0x1000_0002u32.to_le_bytes());
        assert_eq!(&har[20..24], &u32::from(index >= 12).to_le_bytes());
        assert_eq!(&har[24..28], &0u32.to_le_bytes());
        assert_eq!(&har[28..30], &u16::from(expected != 0).to_le_bytes());
        assert_eq!(&har[30..32], &64u16.to_le_bytes());
        if expected != 0 {
            assert_eq!(&har[32..36], &guest.to_le_bytes());
            assert_eq!(&har[36..40], &u32::from(expected == 3).to_le_bytes());
            assert_eq!(&har[40..47], b"\x05\0Guest");
        }
        assert_eq!(har.windows(5).any(|w| w == b"Guest"), expected != 0);
        let saved = read().await;
        generation += u64::from(changed);
        assert_eq!(saved.access_generation, generation, "{op:?}");
        if expected == 0 {
            assert!(saved.access.is_empty());
        } else {
            assert_eq!(
                saved.access,
                vec![bace_storage_codec::HouseAccessV1 {
                    player_id: guest,
                    permissions: expected
                }]
            );
        }
    }
    let count = available_apartments(f).await;
    let occupied = read().await;
    assert!(occupied.open_to_all && !occupied.hooks_visible);
    let start = f.client.messages.len();
    request(f, Op::AbandonHouse, &[]);
    poll_until(&mut f.runtime, &mut f.client, |r, c| {
        !r.housing.blocks(key)
            && c.messages[start..]
                .iter()
                .any(|m| event(&m.bytes, GameEventType::HouseStatus))
    })
    .await;
    assert_eq!(available_apartments(f).await, count + 1);
    let vacant = read().await;
    assert!(vacant.owner_id.is_none() && vacant.access.is_empty());
    assert!(!vacant.open_to_all && !vacant.storage_open && vacant.hooks_visible);
    assert_eq!(vacant.access_generation, generation + 1);

    // The owner panel can no longer be used to grant storage after abandonment.
    let start = f.client.messages.len();
    request(f, Op::AddAllStoragePermission, &[]);
    poll_until(&mut f.runtime, &mut f.client, |r, c| {
        !r.housing.blocks(key)
            && c.messages[start..].iter().any(|m| {
                event(&m.bytes, GameEventType::WeenieError)
                    && m.bytes.get(16..20)
                        == Some(
                            bace_wire::WeenieError::YouMustOwnHouseToUseCommand
                                .value()
                                .to_le_bytes()
                                .as_slice(),
                        )
            })
    })
    .await;
    assert_eq!(read().await, vacant);
}

async fn available_apartments(f: &mut crate::game_runtime::tests::entered::EnteredFixture) -> u32 {
    let start = f.client.messages.len();
    request(f, GameActionType::ListAvailableHouses, &[4]);
    poll_until(&mut f.runtime, &mut f.client, |_, c| {
        c.messages[start..]
            .iter()
            .any(|m| event(&m.bytes, GameEventType::AvailableHouses))
    })
    .await;
    let bytes = &f.client.messages[start..]
        .iter()
        .find(|m| event(&m.bytes, GameEventType::AvailableHouses))
        .unwrap()
        .bytes;
    let word = |i: usize| u32::from_le_bytes(bytes[i..i + 4].try_into().unwrap());
    assert_eq!(word(16), 4);
    let count = word(20) as usize;
    assert_eq!(bytes.len(), 28 + 4 * count);
    assert_eq!(
        (0..count)
            .map(|i| word(24 + 4 * i))
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        count
    );
    word(bytes.len() - 4)
}

#[tokio::test]
#[ignore = "requires SQLite, approved DATs, and the accepted native pack"]
async fn authenticated_dwelling_deed_return_is_bound_to_one_purchase() {
    let crier = 0x7f00_a001;
    let (records, area, house_id, crystal) = dwelling_records(Some(crier));
    let mut f = fixture_with_trade_funds(records, area, 273).await;
    let key = f.key;
    let actor = f.binding.actor;
    let store = f.runtime.bootstrap.store.clone();
    let purse = f
        .runtime
        .online_saves
        .inventory_baselines(actor.0)
        .into_iter()
        .find(|row| row.entity.state.weenie_id == 273 && source::int(&row.entity.state, 12) == 100)
        .unwrap()
        .entity
        .object_id;
    poll_until(&mut f.runtime, &mut f.client, |r, c| {
        c.has_create(crystal, 0) && r.visibility.service.knows(key, EntityId(crystal))
    })
    .await;
    request(&mut f, GameActionType::Use, &[crystal]);
    poll_until(&mut f.runtime, &mut f.client, |_, c| {
        c.messages
            .iter()
            .any(|m| event(&m.bytes, GameEventType::HouseProfile))
    })
    .await;
    assert!(
        f.runtime.visibility.service.knows(key, EntityId(crier)),
        "Town Crier not visible"
    );
    assert!(
        f.runtime.npc.appraisal_source(EntityId(crier)).is_some(),
        "Town Crier not admitted"
    );
    let start = f.client.messages.len();
    request(&mut f, GameActionType::BuyHouse, &[crystal, 1, purse]);
    poll_until(&mut f.runtime, &mut f.client, |r, c| {
        !r.housing.blocks(key)
            && c.messages[start..].iter().any(|m| {
                event(&m.bytes, GameEventType::HouseData)
                    || event(&m.bytes, GameEventType::HouseStatus)
            })
    })
    .await;
    let house =
        HouseSaveV3::decode_migrate(&store.load(house_id).await.unwrap().unwrap().bytes).unwrap();
    assert_eq!(house.owner_id, Some(actor.0));
    let rows = f.runtime.online_saves.inventory_baselines(actor.0);
    let item = rows
        .iter()
        .find(|row| row.entity.state.weenie_id == 9549)
        .unwrap()
        .entity
        .object_id;
    let offer = deed::Offer {
        recipient: EntityId(crier),
        item: EntityId(item),
    };
    let state = crate::game_housing::prepare_housing_state(&house, 30 * 86400, None).unwrap();
    assert_eq!(
        deed::current(&rows, actor, &state, Some(offer)).unwrap(),
        Some(offer.item)
    );
    let mut stale = state.clone();
    stale.purchased_at += 1;
    assert!(deed::current(&rows, actor, &stale, Some(offer)).is_err());
    assert_eq!(deed::current(&rows, actor, &stale, None).unwrap(), None);
    let mut legacy = rows
        .iter()
        .find(|row| row.entity.object_id == item)
        .unwrap()
        .clone();
    let mut wrong_owner = state.clone();
    wrong_owner.owner = Some(EntityId(actor.0 + 1));
    assert!(deed::current(&rows, actor, &wrong_owner, Some(offer)).is_err());
    let mut wrong_house = state.clone();
    wrong_house.house = EntityId(house_id + 1);
    assert!(deed::current(&rows, actor, &wrong_house, Some(offer)).is_err());
    legacy
        .entity
        .state
        .properties
        .instance_ids
        .retain(|p| !matches!(p.id, 32 | 33));
    legacy.entity.state.properties.ints.retain(|p| p.id != 199);
    assert!(deed::current(std::slice::from_ref(&legacy), actor, &state, Some(offer)).is_err());
    assert_eq!(deed::current(&[legacy], actor, &state, None).unwrap(), None);
    let start = f.client.messages.len();
    request(&mut f, GameActionType::GiveObjectRequest, &[crier, item, 2]);
    poll_until(&mut f.runtime, &mut f.client, |r, c| {
        !r.housing.blocks(key)
            && c.messages[start..]
                .iter()
                .any(|m| event(&m.bytes, GameEventType::InventoryServerSaveFailed))
    })
    .await;
    assert_eq!(
        HouseSaveV3::decode_migrate(&store.load(house_id).await.unwrap().unwrap().bytes).unwrap(),
        house
    );
    assert!(
        f.runtime
            .online_saves
            .inventory_baseline(actor.0, item)
            .is_some()
    );
    // Player_Inventory.cs:3240–3249. Stop the first MoveTo chain
    // with real movement input before retrying the same deed.
    let before = store.load(item).await.unwrap().unwrap().bytes;
    let position = |r: &GameRuntime| {
        r.visibility
            .service
            .test_accepted_view(actor)
            .unwrap()
            .position
    };
    let initial = position(&f.runtime);
    let destination = f
        .runtime
        .visibility
        .service
        .test_accepted_view(EntityId(crier))
        .unwrap()
        .position;
    assert!(
        (initial[0] - destination[0]).hypot(initial[1] - destination[1]) > 1.6,
        "{initial:?} {destination:?}"
    );
    let start = f.client.messages.len();
    request(&mut f, GameActionType::GiveObjectRequest, &[crier, item, 1]);
    poll_until(&mut f.runtime, &mut f.client, |r, c| {
        assert!(!c.messages[start..].iter().any(|m| event(&m.bytes, GameEventType::InventoryServerSaveFailed) || event(&m.bytes, GameEventType::HouseStatus)), "expected walk from {initial:?} to {destination:?}, got {:?}",position(r));
        r.housing.pending.as_ref().is_some_and(|p| {
            matches!(&p.phase, Phase::Send(_, cmd) if matches!(cmd.action, HousingAction::PollDeed { .. }))
        })
    }).await;
    stop_deed_walk(&mut f);
    poll_until(&mut f.runtime, &mut f.client, |r, c| {
        !r.housing.blocks(key)
            && c.messages[start..].iter().any(|m| {
                event(&m.bytes, GameEventType::InventoryServerSaveFailed)
                    || event(&m.bytes, GameEventType::HouseStatus)
            })
    })
    .await;
    let failures: Vec<_> = f.client.messages[start..]
        .iter()
        .filter(|m| event(&m.bytes, GameEventType::InventoryServerSaveFailed))
        .map(|m| &m.bytes[16..])
        .collect();
    assert_eq!(
        failures,
        vec![[item.to_le_bytes(), 0x36u32.to_le_bytes()].concat()]
    );
    assert_eq!(store.load(item).await.unwrap().unwrap().bytes, before);
    assert_eq!(
        HouseSaveV3::decode_migrate(&store.load(house_id).await.unwrap().unwrap().bytes).unwrap(),
        house
    );
    let start = f.client.messages.len();
    request(&mut f, GameActionType::GiveObjectRequest, &[crier, item, 1]);
    poll_until(&mut f.runtime, &mut f.client, |r, c| {
        !r.housing.blocks(key)
            && c.messages[start..].iter().any(|m| {
                event(&m.bytes, GameEventType::HouseStatus)
                    || event(&m.bytes, GameEventType::InventoryServerSaveFailed)
            })
    })
    .await;
    assert_ne!(position(&f.runtime), initial);
    let vacant =
        HouseSaveV3::decode_migrate(&store.load(house_id).await.unwrap().unwrap().bytes).unwrap();
    assert!(vacant.owner_id.is_none());
    assert_eq!(vacant.access_generation, house.access_generation + 1);
    assert!(
        f.runtime
            .online_saves
            .inventory_baseline(actor.0, item)
            .is_none()
    );
    assert!(matches!(
        ItemSaveV5::decode(&store.load(item).await.unwrap().unwrap().bytes)
            .unwrap()
            .placement,
        bace_storage_codec::ItemPlacementV2::Removed
    ));
    f.shutdown().await;
}

/// Use a second valid retail cell near the same spawn. A raw offset can
/// cross a portal wall or collide with the Slumlord.
fn place_crier(
    instance: &mut bace_content::LandblockInstanceRowV1,
    crier: &bace_content::WeenieV1,
    generation: &bace_storage_codec::PackGeneration,
) {
    let dat = std::path::PathBuf::from(std::env::var_os("BACE_DAT_DIRECTORY").unwrap());
    let manifest = crate::region_activation::RegionAssetManifest {
        portal: dat.join("client_portal.dat"),
        cell: dat.join("client_cell_1.dat"),
        portal_sha256: "dc6e500ba22e6b186db7171e3f3345238b6444c85d798adc85e550973b8d12e4".into(),
        cell_sha256: "6db0abf00fbceed62c3f1ee842ee7c1f423d732bed77a5b7c102ee89a52ab99e".into(),
        store: None,
    };
    let mut portal = bace_dat::DatArchive::open(&manifest.portal).unwrap();
    let chargen =
        bace_dat::CharGen::decode(&portal.read(bace_dat::CharGen::RECORD_ID).unwrap()).unwrap();
    let start = chargen
        .starter_areas
        .iter()
        .find(|a| a.name == "Shoushi")
        .unwrap()
        .locations[0];
    let block = (start.cell >> 16) as u16;
    let mut assets = crate::region_activation::VerifiedRegionAssets::open(&manifest).unwrap();
    let (geometry, visibility) = assets.prepare_geometry_with_visibility(block).unwrap();
    let physical = assets.prepare_template(crier).unwrap();
    let visible = visibility
        .iter()
        .find(|row| row.cell.0 == start.cell)
        .map(|row| {
            row.visible_cells
                .iter()
                .map(|cell| cell.0)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let existing = crate::world_content::prepare(generation, block).unwrap();
    for (dx, dy) in [
        (3.7, 0.),
        (-3.7, 0.),
        (2., 0.),
        (-2., 0.),
        (0., 2.),
        (0., -2.),
        (2., 2.),
        (2., -2.),
        (-2., 2.),
        (-2., -2.),
    ] {
        let position =
            bace_geometry::Vec3::new(start.origin[0] + dx, start.origin[1] + dy, start.origin[2]);
        if existing
            .instances
            .iter()
            .map(|root| &root.source)
            .chain(std::iter::once(&*instance))
            .any(|source| {
                (source.origin_z - position.z).abs() < 2.
                    && (source.origin_x - position.x).powi(2)
                        + (source.origin_y - position.y).powi(2)
                        < 2.25
            })
        {
            continue;
        }
        let Ok(cell) = geometry.placement_cell(start.cell, position, &physical.shape, &visible)
        else {
            continue;
        };
        if geometry
            .validate_placement(cell, position, &physical.shape, &[], instance.guid)
            .is_err()
        {
            continue;
        }
        instance.obj_cell_id = cell;
        instance.origin_x = position.x;
        instance.origin_y = position.y;
        instance.origin_z = position.z;
        return;
    }
    panic!("approved DAT has no clear Town Crier placement");
}

fn stop_deed_walk(f: &mut crate::game_runtime::tests::entered::EnteredFixture) {
    use bace_replication::SequenceKind as K;
    let runtime = &mut f.runtime;
    let actor = f.binding.actor;
    let view = runtime
        .visibility
        .service
        .test_accepted_view(actor)
        .unwrap();
    let (sin, cos) = (view.heading_radians * 0.5).sin_cos();
    let mut payload = bace_wire::Writer::new();
    payload.u32(4);
    payload.u32(0x4100_0003);
    bace_wire::WirePosition {
        cell: view.cell,
        origin: view.position,
        rotation: [cos, 0., 0., sin],
    }
    .write(&mut payload);
    let replica = runtime.players.replication(actor).unwrap();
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
        sequence: 3,
        action: GameActionType::MoveToState,
        payload: &payload.into_bytes(),
    }
    .encode(1024)
    .unwrap();
    f.client.send_message_on_queue(runtime, f.key, 3, &request);
}
