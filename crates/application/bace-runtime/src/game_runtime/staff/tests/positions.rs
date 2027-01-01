//! ACE 47edade3 AdminCommands.HandleSave / HandleHome and
//! DeveloperCommands.HandleTeleType. Authenticated UDP and SQLite.
use super::{entered_traveler, travel_packet};
use crate::game_runtime::tests::entered::{EnteredFixture, poll_until};
use bace_wire::opcode::{GameActionType, GameMessageOpcode};

async fn invoke(
    world: &mut EnteredFixture,
    seq: u32,
    line: &str,
    prefix: &str,
    landing: Option<u32>,
) {
    let start = world.client.messages.len();
    let actor = world.binding.actor;
    let mut input = bace_wire::Writer::new();
    input.string16(line).unwrap();
    world.client.send_message_on_queue(
        &world.runtime,
        world.key,
        3,
        &travel_packet(seq, GameActionType::Talk, &input.into_bytes()),
    );
    if landing.is_some() {
        poll_until(&mut world.runtime, &mut world.client, |runtime, client| {
            assert_eq!(runtime.staff_failure(), None);
            client.messages[start..].iter().any(|msg| {
                msg.bytes
                    .starts_with(&GameMessageOpcode::PlayerTeleport.0.to_le_bytes())
            })
        })
        .await;
        world.client.send_message_on_queue(
            &world.runtime,
            world.key,
            3,
            &travel_packet(seq + 1, GameActionType::LoginComplete, &[]),
        );
    }
    poll_until(&mut world.runtime, &mut world.client, |runtime, client| {
        assert_eq!(runtime.staff_failure(), None);
        let mut response = 0;
        let mut audit = 0;
        for msg in &client.messages[start..] {
            let mut r = bace_wire::Reader::new(&msg.bytes);
            if r.u32() == Ok(GameMessageOpcode::ServerMessage.0) {
                let text = r.string16(4096).unwrap();
                assert!(!text.starts_with("Teleport rejected"), "{line}: {text}");
                if text.starts_with(prefix) {
                    assert_eq!(r.u32(), Ok(0));
                    response += 1;
                }
            }
            if let Ok(event) = bace_wire::GameEventEnvelope::decode(&msg.bytes, 4096)
                && event.event == bace_wire::opcode::GameEventType::ChannelBroadcast
            {
                let mut r = bace_wire::Reader::new(event.payload);
                if r.u32() == Ok(4) {
                    assert_eq!(r.string16(255).unwrap(), "");
                    assert!(r.string16(4096).unwrap().contains(" teleported to 0x"));
                    audit += 1;
                }
            }
        }
        assert!(response <= 1 && audit <= usize::from(landing.is_some()));
        response == 1
            && audit == usize::from(landing.is_some())
            && !runtime.staff.has_pending()
            && landing.is_none_or(|cell| {
                runtime
                    .visibility
                    .service
                    .test_accepted_view(actor)
                    .is_some_and(|v| v.cell == cell && v.grounded && !v.held)
            })
    })
    .await;
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn developer_saves_recalls_and_reads_quick_slots_across_regions() {
    let mut world = Box::pin(entered_traveler(false)).await;
    let actor = world.binding.actor;
    let view = world
        .runtime
        .visibility
        .service
        .test_accepted_view(actor)
        .unwrap();
    let (cell, origin) = (view.cell, view.position);
    invoke(
        &mut world,
        2,
        "@home 8",
        "Could not find a valid recall position.",
        None,
    )
    .await;
    invoke(
        &mut world,
        3,
        "@teletype 24",
        "Error finding saved character position: Save8",
        None,
    )
    .await;
    invoke(&mut world, 4, "@save 92", "Set: Save9 to Loc: 8602", None).await;
    invoke(&mut world, 5, "@save", "Set: Sanctuary to Loc: 8602", None).await;
    invoke(
        &mut world,
        6,
        "@teleloc 0xA9B40019 [84 7.1 94.0] 0.996917 0 0 -0.078459",
        "Teleported to 0xA9B40019",
        Some(0xA9B40019),
    )
    .await;
    invoke(
        &mut world,
        8,
        "@save 1",
        "Set: Save1 to Loc: A9B40019",
        None,
    )
    .await;
    invoke(&mut world, 9, "@home 9", "Recalling to Save9", Some(cell)).await;
    invoke(
        &mut world,
        11,
        "@sudo teletype 17",
        "Location A9B40019",
        Some(0xA9B40019),
    )
    .await;
    invoke(
        &mut world,
        13,
        "@home",
        "Recalling to Sanctuary",
        Some(cell),
    )
    .await;
    let row = world
        .runtime
        .bootstrap
        .store
        .load(actor.0)
        .await
        .unwrap()
        .unwrap();
    let saved = bace_storage_codec::PlayerSaveV6::decode_or_migrate(&row.bytes).unwrap();
    let positions = &saved.player.entity.state.properties.positions;
    for slot in [4, 25] {
        let p = &positions.iter().find(|p| p.id == slot).unwrap().value;
        assert_eq!(p.obj_cell_id, cell);
        assert_eq!([p.position_x, p.position_y, p.position_z], origin);
    }
    assert_eq!(
        positions
            .iter()
            .find(|p| p.id == 17)
            .unwrap()
            .value
            .obj_cell_id,
        0xA9B40019
    );
    assert_eq!(
        positions
            .iter()
            .find(|p| p.id == 1)
            .unwrap()
            .value
            .obj_cell_id,
        cell
    );
    world.shutdown().await;
}
