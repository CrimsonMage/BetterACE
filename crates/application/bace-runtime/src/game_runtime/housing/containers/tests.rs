use super::super::tests::{event, nearby_dwelling, pack_record, request};
use super::*;
use crate::game_runtime::tests::entered::{fixture_with_trade_funds, poll_until};
use bace_content::{InstanceLinkTargetV1, WorldRecordV1};
use bace_storage_codec::{ItemSaveV5, PackKey, PackLookup, PackRecord};
use bace_wire::opcode::GameEventType;

pub(in crate::game_runtime) fn with_container(
    records: &mut Vec<PackRecord>,
    house: u32,
    crystal: u32,
    id: u32,
    class: u32,
    position: (u32, bace_geometry::Vec3),
) {
    let WorldRecordV1::LandblockInstance(mut row) = bace_content_tools::decode_world_record(
        records
            .iter()
            .find(|r| r.key.namespace == 20 && r.key.id == u64::from(crystal))
            .unwrap()
            .value
            .as_ref()
            .unwrap(),
    )
    .unwrap() else {
        panic!("expected instance")
    };
    row.guid = id;
    row.weenie_class_id = class;
    row.obj_cell_id = position.0;
    row.origin_x = position.1.x;
    row.origin_y = position.1.y;
    row.origin_z = position.1.z;
    eprintln!(
        "authored fixture {id:x} ({}, {}, {})",
        row.origin_x, row.origin_y, row.origin_z
    );
    let value = &mut records
        .iter_mut()
        .find(|r| r.key.namespace == 2)
        .unwrap()
        .value;
    let mut index = bace_content_tools::decode_landblock_index(value.as_ref().unwrap()).unwrap();
    index.instance_ids.push(id);
    index.instance_ids.sort_unstable();
    *value = Some(bace_content_tools::compile_landblock_index(&index).unwrap());
    let value = &mut records
        .iter_mut()
        .find(|r| r.key.namespace == 3 && r.key.id == u64::from(house))
        .unwrap()
        .value;
    let mut links =
        bace_content_tools::decode_instance_link_index(value.as_ref().unwrap()).unwrap();
    links.children.push(InstanceLinkTargetV1 {
        link_id: 0xf9000 + id - crystal,
        child_guid: id,
    });
    *value = Some(bace_content_tools::compile_instance_link_index(&links).unwrap());
    records.push(pack_record(
        20,
        id,
        bace_content_tools::compile_world_record(&WorldRecordV1::LandblockInstance(row)).unwrap(),
    ));
    records.sort_by_key(|r| r.key);
}

pub(in crate::game_runtime) fn container_positions(
    generation: &PackGeneration,
    area: u32,
) -> [(u32, bace_geometry::Vec3); 2] {
    use bace_geometry::Vec3;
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
    let start = chargen.starter_areas[area as usize].locations[0];
    let block = (start.cell >> 16) as u16;
    let mut assets = crate::region_activation::VerifiedRegionAssets::open(&manifest).unwrap();
    let (geometry, visibility) = assets.prepare_geometry_with_visibility(block).unwrap();
    let visible = visibility
        .iter()
        .find(|v| v.cell.0 == start.cell)
        .map(|v| v.visible_cells.iter().map(|c| c.0).collect::<Vec<_>>())
        .unwrap_or_default();
    let player = Vec3::new(start.origin[0], start.origin[1], start.origin[2]);
    [(9687u64, 1.0), (11697, -1.0)].map(|(class, sign)| {
        let PackLookup::Record(record) = generation
            .lookup(PackKey {
                namespace: 1,
                id: class,
            })
            .unwrap()
        else {
            panic!("missing container template")
        };
        let template = bace_content_tools::decode(record.bytes()).unwrap();
        let shape = assets.prepare_template(&template).unwrap().shape;
        for z in [0., 0.08, 0.20, 0.40, 0.65] {
            for x in [0., -0.4, 0.4, -0.7, 0.7] {
                let p = player + Vec3::new(x, 1.05 * sign, z);
                let Ok(cell) = geometry.placement_cell(start.cell, p, &shape, &visible) else {
                    continue;
                };
                if geometry
                    .validate_authored_static_placement(cell, p, &shape)
                    .is_ok()
                    && geometry.validate_placement(cell, p, &shape, &[], 0).is_ok()
                    && geometry.segment_clear(
                        start.cell,
                        player + Vec3::new(0., 0., 0.9),
                        p + Vec3::new(0., 0., shape.height() * 0.5),
                        None,
                    ) == Ok(true)
                {
                    return (cell, p);
                }
            }
        }
        panic!("no validated setup for {class}");
    })
}

#[tokio::test]
#[ignore = "requires SQLite, approved DATs, and the accepted native pack"]
async fn authenticated_owned_storage_and_floor_hook() {
    let (mut records, area, house_id, crystal) = nearby_dwelling();
    let chest = crystal + 1;
    let hook = crystal + 2;
    // Make this fixture's remaining purchase stack a floor decoration.
    // Stock money must not be implicitly eligible for any hook.
    let path = std::path::PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let manifest = bace_storage_codec::load_manifest(&path, Default::default()).unwrap();
    let generation = manifest
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    let [storage_position, hook_position] = container_positions(&generation, area);
    with_container(
        &mut records,
        house_id,
        crystal,
        chest,
        9687,
        storage_position,
    );
    with_container(&mut records, house_id, crystal, hook, 11697, hook_position);
    let PackLookup::Record(record) = generation
        .lookup(PackKey {
            namespace: 1,
            id: 273,
        })
        .unwrap()
    else {
        panic!("missing fixture currency")
    };
    let mut money = bace_content_tools::decode(record.bytes()).unwrap();
    crate::game_inventory::set(&mut money.properties.ints, 151, 1);
    // Use the real Memory Game triggers on the fixture purse. Both the chest
    // and the hook must cross the same quest and placement receipt boundary.
    let PackLookup::Record(axe) = generation
        .lookup(PackKey {
            namespace: 1,
            id: 29613,
        })
        .unwrap()
    else {
        panic!("missing Memory Game axe")
    };
    money.properties.emotes = bace_content_tools::decode(axe.bytes())
        .unwrap()
        .properties
        .emotes;
    records.push(pack_record(
        1,
        273,
        bace_content_tools::compile_template(&money).unwrap(),
    ));
    records.sort_by_key(|r| r.key);
    let mut f = fixture_with_trade_funds(records, area, 273).await;
    let actor = f.binding.actor.0;
    let key = f.key;
    let store = f.runtime.bootstrap.store.clone();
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
    let empty_hook = f
        .runtime
        .visibility
        .service
        .registered_object_description(EntityId(hook))
        .unwrap();
    for container in [chest, hook] {
        let root = store
            .load(container)
            .await
            .unwrap()
            .expect("durable static root");
        let saved = ItemSaveV5::decode_or_migrate(&root.bytes, None).unwrap();
        assert!(matches!(saved.placement, ItemPlacementV2::World(_)));
        for target in [container, actor] {
            eprintln!("opening {container:x} for move to {target:x}");
            let start = f.client.messages.len();
            assert!(f.runtime.visibility.service.knows(key, EntityId(container)));
            request(&mut f, GameActionType::Use, &[container]);
            poll_until(&mut f.runtime, &mut f.client, |r, c| {
                if let Some(reason) = r.housing.pending.as_ref().and_then(|p| p.failure.as_ref()) {
                    panic!("housing panel failed {reason:?}");
                }
                !r.housing.blocks(key)
                    && c.messages[start..]
                        .iter()
                        .any(|m| event(&m.bytes, GameEventType::ViewContents))
            })
            .await;
            let start = f.client.messages.len();
            eprintln!("moving purse");
            request(
                &mut f,
                GameActionType::PutItemInContainer,
                &[purse, target, 0],
            );
            poll_until(&mut f.runtime, &mut f.client, |r, c| {
                if let Some(reason) = r.inventory_failure(key) {
                    panic!("inventory failure for {container:x} to {target:x}: {reason}");
                }
                !r.inventory_ingress_blocked(key)
                    && c.messages[start..].iter().any(|m| {
                        event(&m.bytes, GameEventType::InventoryPutObjInContainer)
                            || event(&m.bytes, GameEventType::InventoryServerSaveFailed)
                    })
            })
            .await;
            assert!(
                !f.client.messages[start..]
                    .iter()
                    .any(|m| event(&m.bytes, GameEventType::InventoryServerSaveFailed))
            );
            let saved = ItemSaveV5::decode_or_migrate(
                &store.load(purse).await.unwrap().unwrap().bytes,
                None,
            )
            .unwrap();
            assert!(
                matches!(saved.placement,ItemPlacementV2::Contained{container:parent,..} if parent==target)
            );
            assert_eq!(source::int(&saved.entity.state, 12), 80);
            let player = bace_storage_codec::PlayerSaveV6::decode_or_migrate(
                &store.load(actor).await.unwrap().unwrap().bytes,
            )
            .unwrap();
            let flag = player
                .player
                .quests
                .iter()
                .find(|q| q.name.eq_ignore_ascii_case("MemoryGameDroppedAxe"))
                .map(|q| q.completions);
            assert_eq!(flag, (target != actor).then_some(1));
            if container == hook {
                let display = f
                    .runtime
                    .visibility
                    .service
                    .registered_object_description(EntityId(hook))
                    .unwrap();
                assert_eq!(display.object_id, hook);
                if target == hook {
                    let setup = saved
                        .entity
                        .state
                        .properties
                        .data_ids
                        .iter()
                        .find(|p| p.id == 1)
                        .expect("fixture setup")
                        .value;
                    assert_eq!(display.physics.options.setup, Some(setup));
                    assert_ne!(display.game.name, empty_hook.game.name);
                } else {
                    assert_eq!(
                        display.physics.options.setup,
                        empty_hook.physics.options.setup
                    );
                    assert_eq!(display.game.name, empty_hook.game.name);
                }
            }
            let start = f.client.messages.len();
            request(
                &mut f,
                GameActionType::NoLongerViewingContents,
                &[container],
            );
            poll_until(&mut f.runtime, &mut f.client, |r, c| {
                !r.housing.blocks(key)
                    && c.messages[start..]
                        .iter()
                        .any(|m| event(&m.bytes, GameEventType::CloseGroundContainer))
            })
            .await;
            // The committed pickup publishes before the animation returns to
            // Ready. Keep polling through recovery before the next move.
            let ready = std::time::Instant::now() + std::time::Duration::from_secs(2);
            poll_until(&mut f.runtime, &mut f.client, |_, _| {
                std::time::Instant::now() >= ready
            })
            .await;
        }
    }
}
