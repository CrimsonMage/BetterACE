//! Private delta over the real starter wand. Drive creation, owner admission
//! and two Identify actions through the authenticated UDP fixture.
use crate::game_runtime::tests::entered::{EnteredFixture, fixture_with_start_area, poll_until};
use bace_storage_codec::{PackKey, PackLookup, PackRecord};
use bace_wire::{GameActionEnvelope, Reader, opcode::GameActionType};
use std::collections::BTreeMap;

const OTHER_PLAYER: u32 = 0x5abc_ffe9;

fn starter_wand() -> PackRecord {
    use crate::game_inventory::set;
    let path = std::path::PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let generation = bace_storage_codec::load_manifest(&path, Default::default())
        .unwrap()
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    let key = PackKey {
        namespace: 1,
        id: 12748,
    };
    let PackLookup::Record(record) = generation.lookup(key).unwrap() else {
        panic!("starter wand")
    };
    let mut wand = bace_content_tools::decode(record.bytes()).unwrap();
    let properties = &mut wand.properties;
    set(&mut properties.ints, 98, 1000);
    set(&mut properties.ints, 267, 3600);
    set(&mut properties.ints, 268, 555);
    set(&mut properties.ints, 280, 1234);
    set(&mut properties.floats, 167, 12.5);
    set(&mut properties.bools, 108, true);
    set(&mut properties.strings, 25, "Sample Maker".to_owned());
    for id in [31, 38] {
        set(&mut properties.instance_ids, id, OTHER_PLAYER);
    }
    PackRecord {
        key,
        schema: 1,
        value: Some(bace_content_tools::compile_template(&wand).unwrap()),
    }
}

fn read_table<T>(
    reader: &mut Reader<'_>,
    mut value: impl FnMut(&mut Reader<'_>) -> T,
) -> BTreeMap<u32, T> {
    let count = reader.u16().unwrap();
    let buckets = reader.u16().unwrap();
    assert!(count <= 1024 && buckets > 0);
    (0..count)
        .map(|_| (reader.u32().unwrap(), value(reader)))
        .collect()
}

async fn identify(f: &mut EnteredFixture, item: u32, sequence: u32, created: u64) -> u32 {
    let start = f.client.messages.len();
    let request = GameActionEnvelope {
        sequence,
        action: GameActionType::IdentifyObject,
        payload: &item.to_le_bytes(),
    }
    .encode(16)
    .unwrap();
    let actor = f.binding.actor.0;
    let message_is_response = |msg: &bace_transport::ReceivedMessage| {
        msg.queue == 9
            && msg.bytes.get(4..8) == Some(actor.to_le_bytes().as_slice())
            && msg.bytes.get(12..16) == Some(0xc9u32.to_le_bytes().as_slice())
            && msg.bytes.get(16..20) == Some(item.to_le_bytes().as_slice())
    };
    let before = f.runtime.clock.unix_millis + f.runtime.last_elapsed.as_millis() as u64;
    f.client
        .send_message_on_queue(&f.runtime, f.key, 3, &request);
    poll_until(&mut f.runtime, &mut f.client, |_, client| {
        client.messages[start..].iter().any(message_is_response)
    })
    .await;
    let after = f.runtime.clock.unix_millis + f.runtime.last_elapsed.as_millis() as u64;
    let response = f.client.messages[start..]
        .iter()
        .find(|msg| message_is_response(msg))
        .unwrap();
    assert!(
        !response
            .bytes
            .windows(4)
            .any(|b| b == OTHER_PLAYER.to_le_bytes())
    );
    let mut reader = Reader::new(&response.bytes[20..]);
    let flags = reader.u32().unwrap();
    assert_eq!(flags & 0x0f, 0x0f);
    assert_eq!(reader.u32(), Ok(1));
    let ints = read_table(&mut reader, |r| r.u32().unwrap());
    if flags & 0x2000 != 0 {
        read_table(&mut reader, |r| r.u64().unwrap());
    }
    let bools = read_table(&mut reader, |r| r.u32().unwrap());
    let doubles = read_table(&mut reader, |r| r.f64().unwrap());
    let strings = read_table(&mut reader, |r| r.string16(4096).unwrap());
    assert_eq!(u64::from(ints[&98]), created);
    assert_eq!(ints[&267], 3600);
    assert_eq!(ints[&280], 1234);
    assert_eq!(doubles[&167], 12.5);
    assert_eq!(strings[&25], "Sample Maker");
    for id in [85, 94, 108] {
        assert_eq!(bools[&id], 1);
    }
    let expires = (created + 3600) * 1000;
    assert!(
        ((expires - after) / 1000..=(expires - before) / 1000).contains(&u64::from(ints[&268]))
    );
    ints[&268]
}

async fn reject_other_players_wand(f: &mut EnteredFixture, item: u32) {
    // GameEventUseDone and GameEventInventoryServerSaveFailed carry
    // WeenieError.YouDoNotOwnThatItem (0x04BE). Neither includes owner IDs.
    let start = f.client.messages.len();
    for (sequence, action, expected) in [
        (3, GameActionType::Use, vec![0x01c7u32, 0x04be]),
        (
            4,
            GameActionType::GetAndWieldItem,
            vec![0x00a0u32, item, 0x04be],
        ),
    ] {
        let mut payload = item.to_le_bytes().to_vec();
        if action == GameActionType::GetAndWieldItem {
            payload.extend_from_slice(&0x0100_0000u32.to_le_bytes());
        }
        let packet = GameActionEnvelope {
            sequence,
            action,
            payload: &payload,
        }
        .encode(8)
        .unwrap();
        let expected = expected
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect::<Vec<_>>();
        let key = f.key;
        let actor = f.binding.actor.0;
        let offset = f.client.messages.len();
        f.client.send_message_on_queue(&f.runtime, key, 3, &packet);
        poll_until(&mut f.runtime, &mut f.client, |runtime, client| {
            assert_eq!(runtime.inventory_failure(key), None);
            client.messages[offset..].iter().any(|msg| {
                if msg.queue != 9
                    || !msg.bytes.starts_with(&0xf7b0u32.to_le_bytes())
                    || msg.bytes.get(4..8) != Some(actor.to_le_bytes().as_slice())
                {
                    return false;
                }
                let Some(event) = msg.bytes.get(12..) else {
                    return false;
                };
                if ![0x01c7u32, 0x00a0, 0x0023]
                    .into_iter()
                    .any(|id| event.starts_with(&id.to_le_bytes()))
                {
                    return false;
                }
                assert_eq!(event, expected.as_slice(), "denied {action:?}");
                true
            })
        })
        .await;
    }
    assert!(!f.client.has_delete(item, start));
    assert!(matches!(
        f.runtime.online_saves.inventory_baseline(f.binding.actor.0,item).unwrap().placement,
        bace_storage_codec::ItemPlacementV2::Contained{container,equipped:0,..} if container==f.binding.actor.0
    ));
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn timed_item_reappraisal_over_udp_preserves_creator_and_restrictions() {
    let mut f = Box::pin(fixture_with_start_area(vec![starter_wand()], 0)).await;
    let wand = &f.runtime.sessions[&f.key]
        .loading
        .as_ref()
        .unwrap()
        .loaded
        .inventory
        .iter()
        .find(|row| row.entity.state.weenie_id == 12748)
        .unwrap()
        .entity;
    let item = wand.object_id;
    assert_ne!(f.binding.actor.0, OTHER_PLAYER);
    for id in [31, 38] {
        assert!(
            wand.state
                .properties
                .instance_ids
                .iter()
                .any(|p| p.id == id && p.value == OTHER_PLAYER)
        );
    }
    let ints = &wand.state.properties.ints;
    let created = ints.iter().find(|p| p.id == 98).unwrap().value as u64;
    assert!(created > 1000);
    assert!(!ints.iter().any(|p| p.id == 268));
    let create = f
        .client
        .messages
        .iter()
        .find(|m| {
            m.queue == 10
                && m.bytes.starts_with(&0xf745u32.to_le_bytes())
                && m.bytes.get(4..8) == Some(item.to_le_bytes().as_slice())
        })
        .unwrap();
    // WorldObject_Networking.SerializeGameDataOnly: SharedCooldown followed by
    // the threshold-qualified CooldownDuration double. No private name in create.
    let cooldown = [
        1234u32.to_le_bytes().as_slice(),
        12.5f64.to_le_bytes().as_slice(),
    ]
    .concat();
    assert!(create.bytes.windows(cooldown.len()).any(|s| s == cooldown));
    assert!(!create.bytes.windows(12).any(|s| s == b"Sample Maker"));
    assert!(
        !create
            .bytes
            .windows(4)
            .any(|b| b == OTHER_PLAYER.to_le_bytes())
    );
    let initial = identify(&mut f, item, 1, created).await;
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    let later = identify(&mut f, item, 2, created).await;
    assert!(later < initial && later > 0);
    reject_other_players_wand(&mut f, item).await;
    // Advance the fixture UTC boundary, keeping monotonic simulation time
    // independent. Both the private publication and durable row must retire.
    use bace_wire::opcode::GameMessageOpcode as M;
    let start = f.client.messages.len();
    let actor = f.binding.actor;
    let removed = [M::InventoryRemoveObject.0.to_le_bytes(), item.to_le_bytes()].concat();
    f.runtime.clock.unix_millis += 3_601_000;
    poll_until(&mut f.runtime, &mut f.client, |runtime, client| {
        let messages = &client.messages[start..];
        runtime
            .online_saves
            .inventory_baseline(actor.0, item)
            .is_none()
            && messages.iter().any(|m| m.queue == 9 && m.bytes == removed)
            && messages.iter().any(|m| {
                let mut reader = Reader::new(&m.bytes);
                m.queue == 9
                    && reader.u32() == Ok(M::ServerMessage.0)
                    && reader
                        .string16(4096)
                        .is_ok_and(|s| s.contains("crumbles to dust."))
                    && reader.u32() == Ok(0)
            })
    })
    .await;
    assert_eq!(
        f.client.messages[start..]
            .iter()
            .filter(|m| m.bytes == removed)
            .count(),
        1
    );
    f.shutdown().await;
}
