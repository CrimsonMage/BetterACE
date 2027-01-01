//! ACE Key.HandleActionUseOnTarget and Lock.cs. Seed the academy practice
//! door with a lock in the private fixture. Keep authored DAT geometry.
use super::*;
use bace_storage_codec::{ItemPlacementV2, ItemSaveV5, PackKey, PackLookup, PackRecord};
use bace_wire::{GameActionEnvelope, opcode::GameActionType as Action};

const DOOR: u32 = 0x7860_202c;
fn locked_door() -> PackRecord {
    let path = std::path::PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let generation = bace_storage_codec::load_manifest(&path, Default::default())
        .unwrap()
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    let PackLookup::Record(row) = generation
        .lookup(PackKey {
            namespace: 20,
            id: DOOR.into(),
        })
        .unwrap()
    else {
        panic!("missing practice door")
    };
    let bace_content::WorldRecordV1::LandblockInstance(door) =
        bace_content_tools::decode_world_record(row.bytes()).unwrap()
    else {
        panic!("door row")
    };
    let key = PackKey {
        namespace: 1,
        id: door.weenie_class_id.into(),
    };
    let PackLookup::Record(row) = generation.lookup(key).unwrap() else {
        panic!("missing template")
    };
    let mut template = bace_content_tools::decode(row.bytes()).unwrap();
    assert_eq!(template.weenie_type, 19);
    crate::game_inventory::set(&mut template.properties.bools, 3, true);
    template.properties.strings.retain(|p| p.id != 12);
    PackRecord {
        key,
        schema: 1,
        value: Some(bace_content_tools::compile_template(&template).unwrap()),
    }
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn rare_skeleton_key_unlocks_an_uncoded_door_once_over_udp() {
    let position = bace_content::Position {
        obj_cell_id: 0x8602_01b1,
        position_x: 23.55,
        position_y: -28.55,
        position_z: 0.005,
        rotation_w: -std::f32::consts::FRAC_1_SQRT_2,
        rotation_x: 0.,
        rotation_y: 0.,
        rotation_z: std::f32::consts::FRAC_1_SQRT_2,
    };
    use_key(position, DOOR, vec![food_record(30258), locked_door()]).await;
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn pathwarden_key_matches_the_authored_holtburg_chest_over_udp() {
    unlock_holtburg_chest(33608).await;
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn rare_skeleton_key_unlocks_the_coded_holtburg_chest_over_udp() {
    unlock_holtburg_chest(30258).await;
}

async fn unlock_holtburg_chest(key_template: u32) {
    // Start above the local terrain and let physics settle the player.
    // The chest's authored Z is below the valid player placement height.
    let position = bace_content::Position {
        obj_cell_id: 0xa9b4_0022,
        position_x: 99.,
        position_y: 28.25,
        position_z: 94.5,
        rotation_w: 1.,
        rotation_x: 0.,
        rotation_y: 0.,
        rotation_z: 0.,
    };
    use_key(position, 0x7a9b_4072, vec![food_record(key_template)]).await;
}

async fn use_key(position: bace_content::Position, target: u32, records: Vec<PackRecord>) {
    let mut f = Box::pin(fixture_with_early_action(
        records,
        0,
        false,
        false,
        false,
        None,
        Some(position),
    ))
    .await;
    let key = f.key;
    let actor = f.binding.actor;
    let item = f.runtime.sessions[&key]
        .loading
        .as_ref()
        .unwrap()
        .loaded
        .inventory
        .iter()
        .find(|i| i.entity.state.weenie_type == 22 && i.entity.state.weenie_id == 12748)
        .unwrap()
        .entity
        .object_id;
    let send = |f: &mut EnteredFixture, sequence, action, payload: &[u8]| {
        let request = GameActionEnvelope {
            sequence,
            action,
            payload,
        }
        .encode(1024)
        .unwrap();
        f.client.send_message_on_queue(&f.runtime, key, 3, &request);
    };
    send(&mut f, 1, Action::LoginComplete, &[]);
    poll_until(&mut f.runtime, &mut f.client, |runtime, client| {
        client.has_create(target, 0)
            && runtime.visibility.service.knows(key, EntityId(target))
            && runtime
                .visibility
                .service
                .test_accepted_view(actor)
                .is_some_and(|v| v.grounded && !v.held)
    })
    .await;
    let start = f.client.messages.len();
    send(
        &mut f,
        2,
        Action::UseWithTarget,
        &[item.to_le_bytes(), target.to_le_bytes()].concat(),
    );
    let unlocked = |bytes: &[u8]| {
        bytes.len() == 17
            && bytes.starts_with(&0x2d2u32.to_le_bytes())
            && bytes[5..9] == target.to_le_bytes()
            && bytes[9..13] == 3u32.to_le_bytes()
            && bytes[13..] == 0u32.to_le_bytes()
    };
    let done = |bytes: &[u8]| bytes.get(12..16) == Some(&0x1c7u32.to_le_bytes()[..]);
    poll_until(&mut f.runtime, &mut f.client, |runtime, client| {
        let msgs = &client.messages[start..];
        runtime.healing_kit_failure(key).is_some()
            || (msgs.iter().any(|m| unlocked(&m.bytes)) && msgs.iter().any(|m| done(&m.bytes)))
    })
    .await;
    assert_eq!(f.runtime.healing_kit_failure(key), None);
    let msgs = &f.client.messages[start..];
    assert_eq!(msgs.iter().filter(|m| unlocked(&m.bytes)).count(), 1);
    assert!(
        msgs.iter()
            .any(|m| done(&m.bytes) && m.bytes.get(16..20) == Some(&[0u8; 4][..]))
    );
    let stored = f.runtime.bootstrap.store.load(item).await.unwrap().unwrap();
    let spent = ItemSaveV5::decode_or_migrate(&stored.bytes, None).unwrap();
    assert!(matches!(spent.placement, ItemPlacementV2::Removed));
    f.shutdown().await;
}
