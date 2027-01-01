use super::*;
use crate::game_runtime::tests::entered::{fixture_with_start_area, poll_until};
use bace_content::{LandblockInstanceRowV1, Position, WorldRecordV1};
use bace_geometry::Vec3;
use bace_storage_codec::{PackKey, PackLookup, PackRecord, PlayerSaveV6};
use bace_wire::opcode::{GameEventType, GameMessageOpcode};

const PORTALS: [(u32, u32); 2] = [(0x7f00_a066, 0x000f_8066), (0x7f00_a067, 0x000f_8067)];

fn nearby_portals() -> (Vec<PackRecord>, u32) {
    let dat = std::path::PathBuf::from(std::env::var_os("BACE_DAT_DIRECTORY").unwrap());
    let path = std::path::PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let manifest = bace_storage_codec::load_manifest(&path, Default::default()).unwrap();
    let generation = manifest
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    let lookup = |namespace, id| {
        let PackLookup::Record(record) = generation.lookup(PackKey { namespace, id }).unwrap()
        else {
            panic!("approved fixture record {namespace}:{id} missing");
        };
        record
    };
    let mut portal_dat = bace_dat::DatArchive::open(dat.join("client_portal.dat")).unwrap();
    let creation =
        bace_dat::CharGen::decode(&portal_dat.read(bace_dat::CharGen::RECORD_ID).unwrap()).unwrap();
    let (area, start) = creation
        .starter_areas
        .iter()
        .enumerate()
        .find_map(|(index, area)| (area.name == "Shoushi").then_some((index, area.locations[0])))
        .unwrap();
    let block = (start.cell >> 16) as u16;
    let asset_manifest = crate::region_activation::RegionAssetManifest {
        portal: dat.join("client_portal.dat"),
        cell: dat.join("client_cell_1.dat"),
        portal_sha256: "dc6e500ba22e6b186db7171e3f3345238b6444c85d798adc85e550973b8d12e4".into(),
        cell_sha256: "6db0abf00fbceed62c3f1ee842ee7c1f423d732bed77a5b7c102ee89a52ab99e".into(),
        store: None,
    };
    let mut assets = crate::region_activation::VerifiedRegionAssets::open(&asset_manifest).unwrap();
    let (geometry, visibility) = assets.prepare_geometry_with_visibility(block).unwrap();
    let mut template = bace_content_tools::decode(lookup(1, 1955).bytes()).unwrap();
    assert_eq!(template.weenie_type, 7);
    // Place independent authored Use and Portal sets together to exercise
    // ordering through the real NPC admission and private network routes.
    template.properties.emotes.clear();
    crate::game_inventory::set(&mut template.properties.ints, 83, 2);
    for (id, category) in [(12293, 7), (37514, 4)] {
        let fixture = bace_content_tools::decode(lookup(1, id).bytes()).unwrap();
        assert_eq!(fixture.weenie_type, 7);
        template.properties.emotes.push(
            fixture
                .properties
                .emotes
                .into_iter()
                .find(|set| set.category == category)
                .expect("authored portal broadcast"),
        );
    }
    let body = assets.prepare_template(&template).unwrap();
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
    let origin = Vec3::new(start.origin[0], start.origin[1], start.origin[2]);
    let points = [
        (3., 0.),
        (0., 3.),
        (-3., 0.),
        (0., -3.),
        (3., 3.),
        (-3., 3.),
        (3., -3.),
        (-3., -3.),
    ]
    .into_iter()
    .filter_map(|(x, y)| {
        let position = origin + Vec3::new(x, y, 0.);
        let cell = geometry
            .placement_cell(start.cell, position, &body.shape, &visible)
            .ok()?;
        geometry
            .validate_authored_static_placement(cell, position, &body.shape)
            .ok()?;
        Some((cell, position))
    })
    .take(3)
    .collect::<Vec<_>>();
    let [first, second, (destination_cell, destination)] = points.as_slice() else {
        panic!("fixture needs three visible authored portal placements");
    };
    let mut index =
        bace_content_tools::decode_landblock_index(lookup(2, block.into()).bytes()).unwrap();
    let packed = |namespace, id, bytes| PackRecord {
        key: PackKey { namespace, id },
        schema: 1,
        value: Some(bytes),
    };
    let mut records = Vec::new();
    template
        .properties
        .ints
        .retain(|p| !matches!(p.id, 26 | 86 | 87 | 111));
    template.properties.strings.retain(|p| p.id != 37);
    template.properties.bools.retain(|p| p.id != 43);
    crate::game_inventory::set(&mut template.properties.floats, 54, 8.0);
    crate::game_inventory::set(
        &mut template.properties.positions,
        2,
        Position {
            obj_cell_id: *destination_cell,
            position_x: destination.x,
            position_y: destination.y,
            position_z: destination.z,
            rotation_w: 1.,
            ..Default::default()
        },
    );
    for ((instance, class), (cell, position)) in PORTALS.into_iter().zip([first, second]) {
        let mut source = template.clone();
        source.weenie_id = class;
        source.class_name = format!("test_traversal_{class}");
        if instance == PORTALS[0].0 {
            crate::game_inventory::set(&mut source.properties.strings, 37, "WEISSERFLAG".into());
        }
        records.push(packed(
            1,
            class.into(),
            bace_content_tools::compile_template(&source).unwrap(),
        ));
        index.instance_ids.push(instance);
        records.push(packed(
            20,
            instance.into(),
            bace_content_tools::compile_world_record(&WorldRecordV1::LandblockInstance(
                LandblockInstanceRowV1 {
                    guid: instance,
                    landblock: i32::from(block),
                    weenie_class_id: class,
                    obj_cell_id: *cell,
                    origin_x: position.x,
                    origin_y: position.y,
                    origin_z: position.z,
                    angles_w: 1.,
                    angles_x: 0.,
                    angles_y: 0.,
                    angles_z: 0.,
                    is_link_child: false,
                    last_modified: "2021-11-01 00:00:00".into(),
                },
            ))
            .unwrap(),
        ));
    }
    index.instance_ids.sort_unstable();
    records.push(packed(
        2,
        block.into(),
        bace_content_tools::compile_landblock_index(&index).unwrap(),
    ));
    records.sort_by_key(|record| record.key);
    (records, area as u32)
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn authenticated_authored_portal_denies_quest_and_commits_traversal() {
    let (records, area) = nearby_portals();
    let mut fixture = fixture_with_start_area(records, area).await;
    poll_until(&mut fixture.runtime, &mut fixture.client, |_, client| {
        PORTALS.iter().all(|(id, _)| client.has_create(*id, 0))
    })
    .await;
    let event = |message: &[u8], expected: WeenieError| {
        message.get(12..16) == Some(GameEventType::WeenieError.0.to_le_bytes().as_slice())
            && message.get(16..20) == Some((expected as u32).to_le_bytes().as_slice())
    };
    let send =
        |f: &mut crate::game_runtime::tests::entered::EnteredFixture, sequence, portal: u32| {
            let bytes = GameActionEnvelope {
                sequence,
                action: GameActionType::Use,
                payload: &portal.to_le_bytes(),
            }
            .encode(4096)
            .unwrap();
            f.client.send_message_on_queue(&f.runtime, f.key, 3, &bytes);
        };
    use bace_wire::WeenieError;
    send(&mut fixture, 2, PORTALS[0].0);
    poll_until(&mut fixture.runtime, &mut fixture.client, |_, client| {
        client
            .messages
            .iter()
            .any(|message| event(&message.bytes, WeenieError::YouMustCompleteQuestToUsePortal))
    })
    .await;
    let chat = |text| {
        bace_wire::ChatMessage::System {
            text,
            chat_type: bace_wire::ChatMessageType::Broadcast as u32,
        }
        .encode()
        .unwrap()
    };
    let on_use = chat("You return from beneath the Caul.");
    let on_portal =
        chat("A blast of heat washes over you from below. Then you arrive on the Forge levels.");
    assert!(
        !fixture
            .client
            .messages
            .iter()
            .any(|m| m.bytes == on_use || m.bytes == on_portal)
    );
    let first = fixture.client.messages.len();
    send(&mut fixture, 3, PORTALS[1].0);
    poll_until(&mut fixture.runtime, &mut fixture.client, |_, client| {
        client.messages[first..].iter().any(|message| {
            message.bytes.get(..4)
                == Some(GameMessageOpcode::PlayerTeleport.0.to_le_bytes().as_slice())
        }) && client.messages[first..]
            .iter()
            .any(|message| event(&message.bytes, WeenieError::ITeleported))
            && client.messages[first..]
                .iter()
                .any(|m| m.bytes == on_portal)
    })
    .await;
    let saved = fixture
        .runtime
        .bootstrap
        .store
        .load(fixture.binding.actor.0)
        .await
        .unwrap()
        .unwrap();
    let restored = PlayerSaveV6::decode(&saved.bytes).unwrap();
    let properties = &restored.player.entity.state.properties;
    assert_eq!(
        properties
            .data_ids
            .iter()
            .find(|p| p.id == 47)
            .unwrap()
            .value,
        PORTALS[1].1
    );
    let slot = |id| {
        &properties
            .positions
            .iter()
            .find(|p| p.id == id)
            .unwrap()
            .value
    };
    assert_eq!(slot(1), slot(9));
    let ready = GameActionEnvelope {
        sequence: 4,
        action: GameActionType::LoginComplete,
        payload: &[],
    }
    .encode(4096)
    .unwrap();
    fixture
        .client
        .send_message_on_queue(&fixture.runtime, fixture.key, 3, &ready);
    let actor = fixture.binding.actor;
    poll_until(&mut fixture.runtime, &mut fixture.client, |runtime, _| {
        runtime
            .portals
            .transits
            .get(&actor)
            .is_none_or(|transit| transit.materialized)
    })
    .await;
    let broadcasts: Vec<_> = fixture
        .client
        .messages
        .iter()
        .filter_map(|m| {
            if m.bytes == on_use {
                Some(7)
            } else if m.bytes == on_portal {
                Some(4)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(broadcasts, [7, 4]);
    fixture.shutdown().await;
}
