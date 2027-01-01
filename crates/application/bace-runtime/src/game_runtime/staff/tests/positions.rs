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

// ACE 47edade3 SentinelCommands.HandleBuff and Player_Spells.CreateSentinelBuffPlayers.
// The C# oracle in tests/fixtures/staff_buffs.csv has StrengthSelf7 = 2087 and
// Impenetrability7 = 2108. Only the player spell belongs in the player's UI.
#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn sentinel_buff_seven_saves_equipped_clothing_separately_from_player_spells() {
    use bace_storage_codec::{ItemPlacementV2, ItemSaveV5, PlayerSaveV6};
    use bace_wire::opcode::GameEventType;
    let mut world = Box::pin(entered_traveler(false)).await;
    let key = world.key;
    let actor = world.binding.actor.0;
    let clothing = world.runtime.sessions[&key].loading.as_ref().unwrap().loaded.inventory.iter()
        .filter(|i| i.entity.state.weenie_type == 2 && matches!(i.placement, ItemPlacementV2::Contained { equipped, .. } if equipped != 0))
        .map(|i| (i.entity.object_id,i.placement.clone())).collect::<Vec<_>>();
    assert!(!clothing.is_empty());
    invoke(
        &mut world,
        2,
        "@buff Missing Player 7",
        "Unable to find player Missing Player",
        None,
    )
    .await;
    let start = world.client.messages.len();
    invoke(&mut world, 3, "@buff 7", "Buff command completed.", None).await;
    let spell = |msg: &[u8]| {
        let event = bace_wire::GameEventEnvelope::decode(msg, 4096).ok()?;
        if event.event != GameEventType::MagicUpdateEnchantment {
            return None;
        }
        bace_wire::Reader::new(event.payload).u16().ok()
    };
    poll_until(&mut world.runtime, &mut world.client, |_, client| {
        client.messages[start..]
            .iter()
            .any(|m| spell(&m.bytes) == Some(2087))
    })
    .await;
    world.client.send_message_on_queue(
        &world.runtime,
        key,
        9,
        &GameMessageOpcode::CharacterLogOff.0.to_le_bytes(),
    );
    poll_until(&mut world.runtime, &mut world.client, |runtime, _| {
        runtime
            .sessions
            .get(&key)
            .is_none_or(|s| s.loading.is_none())
    })
    .await;
    assert!(
        !world.client.messages[start..]
            .iter()
            .any(|m| spell(&m.bytes) == Some(2108))
    );
    let store = &world.runtime.bootstrap.store;
    let row = store.load(actor).await.unwrap().unwrap();
    let player = PlayerSaveV6::decode_or_migrate(&row.bytes).unwrap();
    assert!(player.enchantments.iter().any(|e| e.spell_id == 2087));
    assert!(!player.enchantments.iter().any(|e| e.spell_id == 2108));
    for (id, placement) in clothing {
        let row = store.load(id).await.unwrap().unwrap();
        let saved = ItemSaveV5::decode_or_migrate(&row.bytes, Some(placement)).unwrap();
        assert!(
            saved.enchantments.iter().any(|e| e.spell_id == 2108),
            "clothing {id:08x}"
        );
        assert!(!saved.enchantments.iter().any(|e| e.spell_id == 2087));
    }
    world.shutdown().await;
}

// DeveloperCommands.HandleDist uses the last requested IdentifyObject. The
// issuer is a valid target and has zero planar and three-dimensional distance.
#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn developer_distance_reads_the_identified_body_over_udp() {
    let mut world = Box::pin(entered_traveler(false)).await;
    invoke(
        &mut world,
        2,
        "@fellow-dist",
        "You must be in a fellowship to use this command.",
        None,
    )
    .await;
    let actor = world.binding.actor.0;
    let start = world.client.messages.len();
    world.client.send_message_on_queue(
        &world.runtime,
        world.key,
        3,
        &travel_packet(3, GameActionType::IdentifyObject, &actor.to_le_bytes()),
    );
    poll_until(&mut world.runtime, &mut world.client, |_, client| {
        client.messages[start..].iter().any(|msg| {
            msg.queue == 9
                && msg.bytes.get(12..16) == Some(&0xc9u32.to_le_bytes())
                && msg.bytes.get(16..20) == Some(&actor.to_le_bytes())
        })
    })
    .await;
    invoke(&mut world, 4, "@dist", "CylDist: ", None).await;
    let lines: Vec<_> = world.client.messages[start..]
        .iter()
        .filter_map(|msg| {
            let mut reader = bace_wire::Reader::new(&msg.bytes);
            if reader.u32() != Ok(GameMessageOpcode::ServerMessage.0) {
                return None;
            }
            let line = reader.string16(4096).ok()?;
            if !line.contains("Dist: ") {
                return None;
            }
            assert_eq!(reader.u32(), Ok(0));
            Some(line)
        })
        .collect();
    assert_eq!(lines.len(), 3);
    assert_eq!(&lines[..2], ["Dist: 0", "2D Dist: 0"]);
    assert!(
        lines[2]
            .strip_prefix("CylDist: ")
            .unwrap()
            .parse::<f64>()
            .unwrap()
            < 0.
    );
    world.shutdown().await;
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn developer_distance_static_and_carried_items_over_udp() {
    use bace_types::EntityId;
    async fn identify(world: &mut EnteredFixture, seq: u32, id: u32) {
        let start = world.client.messages.len();
        world.client.send_message_on_queue(
            &world.runtime,
            world.key,
            3,
            &travel_packet(seq, GameActionType::IdentifyObject, &id.to_le_bytes()),
        );
        poll_until(&mut world.runtime, &mut world.client, |_, client| {
            client.messages[start..].iter().any(|msg| {
                msg.queue == 9
                    && msg.bytes.get(12..16) == Some(&0xc9u32.to_le_bytes())
                    && msg.bytes.get(16..20) == Some(&id.to_le_bytes())
                    && msg.bytes.get(24..28) == Some(&1u32.to_le_bytes())
            })
        })
        .await;
    }
    let mut world = Box::pin(entered_traveler(false)).await;
    // A world job may still hold the region service when LoginComplete
    // returns. Wait for an actual visible static from the active region.
    let key = world.key;
    let visible_static = |runtime: &crate::game_runtime::GameRuntime| {
        let service = &runtime.visibility.service;
        runtime
            .world
            .as_ref()?
            .regions
            .prepared_region(0x8602)?
            .content
            .instances
            .iter()
            .find_map(|i| {
                let target = EntityId(i.source.guid);
                (!matches!(i.template.weenie_type, 10 | 69 | 71)
                    && service.knows(key, target)
                    && service.test_accepted_view(target).is_some())
                .then_some(target.0)
            })
    };
    poll_until(&mut world.runtime, &mut world.client, |runtime, _| {
        visible_static(runtime).is_some()
    })
    .await;
    let id = visible_static(&world.runtime).expect("visible stationary Academy object");
    let wand = world.runtime.sessions[&world.key]
        .loading
        .as_ref()
        .unwrap()
        .loaded
        .inventory
        .iter()
        .find(|i| i.entity.state.weenie_id == 12748)
        .expect("starter wand")
        .entity
        .object_id;
    identify(&mut world, 2, id).await;
    invoke(&mut world, 3, "@dist", "CylDist: ", None).await;
    identify(&mut world, 4, wand).await;
    let start = world.client.messages.len();
    let mut input = bace_wire::Writer::new();
    input.string16("@dist").unwrap();
    world.client.send_message_on_queue(
        &world.runtime,
        world.key,
        3,
        &travel_packet(5, GameActionType::Talk, &input.into_bytes()),
    );
    // Queue a known response behind the silent inspection as an ordering fence.
    invoke(
        &mut world,
        6,
        "@fellow-dist",
        "You must be in a fellowship to use this command.",
        None,
    )
    .await;
    for msg in &world.client.messages[start..] {
        let mut reader = bace_wire::Reader::new(&msg.bytes);
        if reader.u32() == Ok(GameMessageOpcode::ServerMessage.0) {
            let text = reader.string16(4096).unwrap();
            assert!(
                !text.contains("Dist: ") && !text.starts_with("GetLastAppraisedObject()"),
                "{text}"
            );
        }
    }
    world.shutdown().await;
}
