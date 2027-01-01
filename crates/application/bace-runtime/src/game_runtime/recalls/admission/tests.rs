use super::*;
#[test]
fn independent_game_action_counter_cannot_rewind_or_exhaust_reliable_authority() {
    let context = ActionContext {
        actor: bace_types::EntityId(1),
        account: bace_types::AccountId(1),
        session: bace_gameplay_api::SessionId(1),
        sequence: 107,
    };
    for inner in [0, 1, 107, 108, u32::MAX] {
        let bytes: [u8; 12] = [0xf7b1u32, inner, 0x28d]
            .map(u32::to_le_bytes)
            .concat()
            .try_into()
            .unwrap();
        let action = decode_authenticated_recall(context, &bytes, 1024).unwrap();
        assert_eq!(action.context, context);
        assert_eq!(action.request, bace_wire::RecallAction::Marketplace);
    }
}

// Retail client da50a013 INDEX pack 07 ClientCommunicationSystem.cpp sends
// one CM event per alias family. Pinned ACE 47edade3 handlers and raw action
// numbers are independently recorded in bace-wire/tests/fixtures/recall.tsv.
#[test]
fn all_retail_recall_actions_reach_the_authenticated_dispatcher() {
    use bace_wire::RecallAction as A;
    let context = ActionContext {
        actor: bace_types::EntityId(1),
        account: bace_types::AccountId(1),
        session: bace_gameplay_api::SessionId(1),
        sequence: 107,
    };
    for (opcode, expected) in [
        (99, A::Lifestone),
        (610, A::House),
        (632, A::AllegianceHousing),
        (653, A::Marketplace),
        (683, A::AllegianceHometown),
        (39, A::PkArena),
        (38, A::PklArena),
    ] {
        let bytes = [0xf7b1u32, 6, opcode].map(u32::to_le_bytes).concat();
        let action = decode_authenticated_recall(context, &bytes, 1024).unwrap();
        assert_eq!(action.request, expected);
        assert_eq!(action.context, context);
    }
}

use crate::game_runtime::tests::entered::{
    EnteredFixture, fixture_with_region_preload, poll_until,
};
use bace_wire::opcode::{GameActionType as A, GameEventType, GameMessageOpcode};

async fn graduated(
    records: Vec<bace_storage_codec::PackRecord>,
    area: u32,
    currency: Option<u32>,
) -> EnteredFixture {
    // PlayerFactory starts in the academy with RecallsDisabled. Test a player
    // whose graduation has already been saved, preserving the default policy.
    let mut f = Box::pin(fixture_with_region_preload(
        records,
        area,
        false,
        false,
        false,
        currency,
        None,
        4,
        None,
        Some(|save| {
            save.player
                .entity
                .state
                .properties
                .bools
                .retain(|b| b.id != 107)
        }),
    ))
    .await;
    let actor = f.binding.actor;
    crate::game_runtime::housing::tests::request(&mut f, A::LoginComplete, &[]);
    poll_until(&mut f.runtime, &mut f.client, |runtime, _| {
        runtime
            .visibility
            .service
            .test_accepted_view(actor)
            .is_some_and(|v| v.grounded && !v.held)
    })
    .await;
    f
}

async fn recall(f: &mut EnteredFixture, action: A) -> bace_content::Position {
    use crate::game_runtime::housing::tests::{event, request};
    let key = f.key;
    let actor = f.binding.actor;
    let start = f.client.messages.len();
    request(f, action, &[]);
    poll_until(&mut f.runtime, &mut f.client, |runtime, client| {
        if let Some(RecallEvent::Rejected { error, .. }) = &runtime.recalls.event {
            panic!("recall owner rejected {action:?}: {error:?}");
        }
        assert_eq!(runtime.recall_failure(key), None);
        assert_eq!(runtime.recall_rejection(key), None);
        for m in &client.messages[start..] {
            assert!(
                !event(&m.bytes, GameEventType::WeenieError),
                "recall denied: {:?}",
                m.bytes
            );
            if m.bytes
                .starts_with(&GameMessageOpcode::PlayerTeleport.0.to_le_bytes())
            {
                return true;
            }
        }
        false
    })
    .await;
    let row = f
        .runtime
        .bootstrap
        .store
        .load(actor.0)
        .await
        .unwrap()
        .unwrap();
    let saved = bace_storage_codec::PlayerSaveV6::decode_or_migrate(&row.bytes).unwrap();
    let pose = saved
        .player
        .entity
        .state
        .properties
        .positions
        .iter()
        .find(|p| p.id == 1)
        .unwrap()
        .value
        .clone();
    request(f, A::LoginComplete, &[]);
    poll_until(&mut f.runtime, &mut f.client, |runtime, _| {
        runtime
            .visibility
            .service
            .test_accepted_view(actor)
            .is_some_and(|v| v.cell == pose.obj_cell_id && !v.held && v.grounded)
    })
    .await;
    pose
}

#[tokio::test]
#[ignore = "requires SQLite, approved DATs, and the accepted native pack"]
async fn marketplace_recall_lands_in_the_authored_cell_and_saves_over_udp() {
    let mut f = Box::pin(graduated(Vec::new(), 0, None)).await;
    let pose = recall(&mut f, A::TeleToMarketPlace).await;
    // ACE Player_Location.MarketplaceDrop and ACE-World v0.9.295 WCID 23032.
    assert_eq!(pose.obj_cell_id, 0x016c01bc);
    assert!(
        (pose.position_x - 49.206).abs() < 0.01
            && (pose.position_y + 31.935).abs() < 0.01
            && (pose.position_z - 0.005).abs() < 0.01,
        "{pose:?}"
    );
    assert!(
        (pose.rotation_w + pose.rotation_z).abs() < 0.001 && pose.rotation_w.abs() > 0.7,
        "{pose:?}"
    );
    f.shutdown().await;
}

#[tokio::test]
#[ignore = "requires SQLite, approved DATs, and the accepted native pack"]
async fn house_recall_lands_at_the_purchased_slumlord_over_udp() {
    use crate::game_runtime::housing::{
        load_source,
        tests::{event, nearby_dwelling, request},
    };
    use bace_types::EntityId;
    let (records, area, house, crystal) = nearby_dwelling();
    let mut f = Box::pin(graduated(records, area, Some(273))).await;
    let key = f.key;
    let source = load_source(
        f.runtime.bootstrap.pack.generation.clone(),
        EntityId(house),
        false,
    )
    .await
    .unwrap();
    assert_eq!(source.slumlord, EntityId(crystal));
    let purse = f
        .runtime
        .online_saves
        .inventory_baselines(f.binding.actor.0)
        .into_iter()
        .find(|row| {
            row.entity.state.weenie_id == 273
                && row
                    .entity
                    .state
                    .properties
                    .ints
                    .iter()
                    .any(|p| p.id == 12 && p.value == 100)
        })
        .unwrap()
        .entity
        .object_id;
    poll_until(&mut f.runtime, &mut f.client, |r, c| {
        c.has_create(crystal, 0) && r.visibility.service.knows(key, EntityId(crystal))
    })
    .await;
    let start = f.client.messages.len();
    request(&mut f, A::BuyHouse, &[crystal, 1, purse]);
    poll_until(&mut f.runtime, &mut f.client, |r, c| {
        !r.housing.blocks(key)
            && c.messages[start..]
                .iter()
                .any(|m| event(&m.bytes, GameEventType::HouseData))
    })
    .await;
    assert_eq!(
        f.runtime
            .bootstrap
            .store
            .account_house(f.binding.account.0)
            .await
            .unwrap(),
        Some(house)
    );
    let pose = recall(&mut f, A::TeleToHouse).await;
    let pos = source.slumlord_position;
    assert_eq!(pose.obj_cell_id, pos.cell);
    assert!((pose.position_x - pos.origin[0]).hypot(pose.position_y - pos.origin[1]) < 0.001);
    f.shutdown().await;
}

#[tokio::test]
#[ignore = "requires SQLite, approved DATs, and the accepted native pack"]
async fn die_speech_blocks_recall_and_detaches_cleanly_over_udp() {
    // ACE 47edade3 GameActionDie 0x0279, Player_Death.HandleSuicide and
    // Player_Location.HandleActionTeleToMarketPlace.
    use crate::game_runtime::housing::tests::{event, request};
    let mut f = Box::pin(graduated(Vec::new(), 0, None)).await;
    let start = f.client.messages.len();
    request(&mut f, A(0x279), &[]);
    poll_until(&mut f.runtime, &mut f.client, |_, client| {
        client.messages[start..].iter().any(|m| {
            m.bytes.starts_with(&0x02bbu32.to_le_bytes())
                && m.bytes[4..].starts_with(b"\x0f\x00I feel faint...")
                && m.bytes.ends_with(&2u32.to_le_bytes())
        })
    })
    .await;
    request(&mut f, A::TeleToMarketPlace, &[]);
    poll_until(&mut f.runtime, &mut f.client, |_, client| {
        client.messages[start..].iter().any(|m| {
            event(&m.bytes, GameEventType::WeenieError) && m.bytes[16..] == 0x1du32.to_le_bytes()
        })
    })
    .await;
    assert!(!f.client.messages[start..].iter().any(|m| {
        m.bytes
            .starts_with(&GameMessageOpcode::PlayerTeleport.0.to_le_bytes())
    }));
    f.shutdown().await;
}
