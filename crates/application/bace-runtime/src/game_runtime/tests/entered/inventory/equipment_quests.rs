//! Real ACE-World 0.9.295 scripts on an isolated starter item.
use super::*;
use bace_emotes::{ItemQuestAction, ItemQuestProgram, ItemTrigger};
use bace_storage_codec::{PackKey, PackLookup, PackRecord};

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn wield_and_unwield_commit_exact_quest_with_equipment() {
    let path = PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let generation = bace_storage_codec::load_manifest(&path, Default::default())
        .unwrap()
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    let load = |id| {
        let PackLookup::Record(row) = generation.lookup(PackKey { namespace: 1, id }).unwrap()
        else {
            panic!("missing {id}")
        };
        bace_content_tools::decode(row.bytes()).unwrap()
    };
    for id in [
        8152, 22019, 22256, 23308, 23309, 23310, 23311, 25477, 25478, 25479, 25480, 25481, 25702,
        25706, 32703, 32989, 32990, 33012, 33825, 34268, 35309, 35938,
    ] {
        let item = load(id);
        let on = ItemQuestProgram::prepare(&item, ItemTrigger::Wield).unwrap();
        let off = ItemQuestProgram::prepare(&item, ItemTrigger::Unwield).unwrap();
        assert!(
            matches!((on.actions(),off.actions()), ([ItemQuestAction::Stamp(a)],[ItemQuestAction::Erase(b)]) if a==b)
        );
        if (23308..=23311).contains(&id) {
            assert!(on.selected(0.02) && !on.selected(f64::from(0.03f32)));
            assert!(off.selected(0.09) && !off.selected(f64::from(0.1f32)));
        }
    }
    let mut wand = load(12748);
    wand.properties.emotes = load(8152).properties.emotes;
    let record = PackRecord {
        key: PackKey {
            namespace: 1,
            id: 12748,
        },
        schema: 1,
        value: Some(bace_content_tools::compile_template(&wand).unwrap()),
    };
    let fixture = Box::pin(fixture_with_start_area(vec![record], 0)).await;
    replay_wand_changes(fixture, Some("TuskerMask")).await;
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn committed_carpet_motions_reach_udp_and_authoritative_posture() {
    use bace_emotes::NativeProgram;
    use bace_wire::opcode::GameActionType;
    let path = PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let generation = bace_storage_codec::load_manifest(&path, Default::default())
        .unwrap()
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    let load = |id| {
        let PackLookup::Record(row) = generation.lookup(PackKey { namespace: 1, id }).unwrap()
        else {
            panic!("missing {id}")
        };
        bace_content_tools::decode(row.bytes()).unwrap()
    };
    let carpet = load(22255);
    let leg = load(52175);
    assert_eq!(
        NativeProgram::equipment_motion(&carpet, ItemTrigger::Wield),
        Some(0x4100_0013)
    );
    assert_eq!(
        NativeProgram::equipment_motion(&carpet, ItemTrigger::Unwield),
        Some(0x4100_0003)
    );
    assert_eq!(
        NativeProgram::equipment_motion(&leg, ItemTrigger::Wield),
        Some(0x1300_0090)
    );
    assert_eq!(
        NativeProgram::equipment_motion(&leg, ItemTrigger::Unwield),
        None
    );
    assert_eq!(
        NativeProgram::equipment_motion(&load(6385), ItemTrigger::Wield),
        None
    );

    let mut wand = load(12748);
    wand.properties.emotes = carpet.properties.emotes;
    let record = PackRecord {
        key: PackKey {
            namespace: 1,
            id: 12748,
        },
        schema: 1,
        value: Some(bace_content_tools::compile_template(&wand).unwrap()),
    };
    let mut f = Box::pin(fixture_with_start_area(vec![record], 0)).await;
    let actor = f.binding.actor;
    let key = f.key;
    let wand = f.runtime.sessions[&key]
        .loading
        .as_ref()
        .unwrap()
        .loaded
        .inventory
        .iter()
        .find(|i| i.entity.state.weenie_id == 12748)
        .unwrap()
        .entity
        .object_id;
    poll_until(&mut f.runtime, &mut f.client, |runtime, _| {
        runtime
            .visibility
            .service
            .test_accepted_view(actor)
            .is_some_and(|v| v.grounded && !v.held)
    })
    .await;
    for (action, payload, command, slot) in [
        (
            GameActionType::GetAndWieldItem,
            [wand.to_le_bytes(), 0x1000000u32.to_le_bytes()].concat(),
            0x4100_0013u32,
            0x1000000,
        ),
        (
            GameActionType::PutItemInContainer,
            [
                wand.to_le_bytes(),
                actor.0.to_le_bytes(),
                0i32.to_le_bytes(),
            ]
            .concat(),
            0x4100_0003u32,
            0,
        ),
    ] {
        let start = f.client.messages.len();
        let packet = bace_wire::GameActionEnvelope {
            sequence: 4,
            action,
            payload: &payload,
        }
        .encode(1024)
        .unwrap();
        f.client.send_message_on_queue(&f.runtime, key, 3, &packet);
        let is_motion = |bytes: &[u8]| {
            bytes.len() == 28
                && bytes[..4] == [0x4c, 0xf7, 0, 0]
                && bytes[4..8] == actor.0.to_le_bytes()
                && bytes[16..24] == [0, 0, 0x3d, 0, 2, 0, 0, 0]
                && bytes[24..26] == (command as u16).to_le_bytes()
        };
        tokio::time::timeout(
            std::time::Duration::from_secs(60),
            poll_until(&mut f.runtime, &mut f.client, |runtime, client| {
                runtime.inventory_failure(key).is_some()
                    || client.messages[start..].iter().any(|m| is_motion(&m.bytes))
                        && runtime
                            .visibility
                            .service
                            .test_accepted_view(actor)
                            .is_some_and(|view| {
                                view.motion
                                    .as_ref()
                                    .ok()
                                    .and_then(Option::as_ref)
                                    .is_some_and(|m| m.forward_motion == command)
                            })
            }),
        )
        .await
        .unwrap_or_else(|_| panic!("equipment motion missing {command:#x}"));
        assert_eq!(f.runtime.inventory_failure(key), None);
        assert_eq!(
            f.client.messages[start..]
                .iter()
                .filter(|m| is_motion(&m.bytes))
                .count(),
            1
        );
        assert!(
            matches!(f.runtime.online_saves.inventory_baseline(actor.0,wand).unwrap().placement,bace_storage_codec::ItemPlacementV2::Contained{equipped,..} if equipped==slot)
        );
    }
    f.shutdown().await;
}

#[path = "sword.rs"]
mod sword;
