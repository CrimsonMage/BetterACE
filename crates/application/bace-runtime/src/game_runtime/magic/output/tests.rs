//! Production lifecycle fixture; source spell, inventory, motion and geometry
//! remain native. The fixture uses real SQLite and reliable UDP transport.
use super::*;
use crate::game_runtime::tests::entered;

fn action(id: u32, fields: &[u32]) -> Vec<u8> {
    let mut writer = bace_wire::Writer::new();
    writer.u32(bace_wire::opcode::GameMessageOpcode::GameAction.0);
    writer.u32(1);
    writer.u32(id);
    for field in fields {
        writer.u32(*field);
    }
    writer.into_bytes()
}

fn use_done(message: &bace_transport::ReceivedMessage) -> Option<u32> {
    let bytes = &message.bytes;
    if bytes.get(..4)
        != Some(
            &bace_wire::opcode::GameMessageOpcode::GameEvent
                .0
                .to_le_bytes(),
        )
        || bytes.get(12..16) != Some(&bace_wire::opcode::GameEventType::UseDone.0.to_le_bytes())
    {
        return None;
    }
    bytes
        .get(16..20)
        .map(|v| u32::from_le_bytes(v.try_into().unwrap()))
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn native_player_cast_finishes_and_old_incarnation_vitals_are_discarded() {
    let mut fixture = Box::pin(entered::fixture()).await;
    let actor = fixture.binding.actor;
    let key = fixture.key;
    let loading = fixture.runtime.sessions[&key].loading.as_ref().unwrap();
    let table = loading.spell_table.as_ref().unwrap();
    let spell =
        loading
            .loaded
            .player
            .player
            .entity
            .state
            .properties
            .spell_book
            .iter()
            .filter_map(|row| u32::try_from(row.id).ok())
            .find(|id| {
                table.spells.get(id).is_some_and(|base| {
                    base.school == 2 && base.meta_type == 3 && base.flags & 8 != 0
                }) && fixture
                    .runtime
                    .assets
                    .spell_rows
                    .get(id)
                    .is_some_and(|row| row.boost.is_some_and(|boost| boost > 0))
            })
            .expect("native Life-trained creation grants a beneficial self boost");
    fixture
        .client
        .send_message(&fixture.runtime, key, &action(0x53, &[8]));
    let start = fixture.client.messages.len();
    fixture
        .client
        .send_message(&fixture.runtime, key, &action(0x4a, &[actor.0, spell]));
    entered::poll_until(
        &mut fixture.runtime,
        &mut fixture.client,
        |runtime, client| {
            !runtime.magic_ingress_blocked(key)
                && client
                    .messages
                    .iter()
                    .skip(start)
                    .any(|message| use_done(message).is_some())
        },
    )
    .await;
    assert!(fixture.runtime.magic.failures.is_empty());
    let results: Vec<_> = fixture
        .client
        .messages
        .iter()
        .skip(start)
        .filter_map(use_done)
        .collect();
    assert_eq!(
        results,
        [0],
        "native ordinary cast must complete successfully"
    );
    assert!(
        fixture
            .runtime
            .players
            .replication(actor)
            .unwrap()
            .vital_revisions[2]
            .is_some(),
        "accepted cast mana reaches the canonical output revision fence"
    );

    // A delayed output from a previous incarnation must not update the new
    // recipient, even when its scalar revision would otherwise be newer.
    let before = fixture
        .runtime
        .players
        .replication(actor)
        .unwrap()
        .vital_revisions;
    let queued = fixture.runtime.network_output.len();
    assert!(
        fixture
            .runtime
            .project_magic_event(&MagicEvent::Vital {
                actor,
                incarnation: key.generation.checked_add(1).unwrap(),
                vital: bace_entity::EntityVital::Mana,
                before: 1,
                after: 0,
                revision: u64::MAX,
            })
            .unwrap()
    );
    assert_eq!(
        fixture
            .runtime
            .players
            .replication(actor)
            .unwrap()
            .vital_revisions,
        before
    );
    assert_eq!(fixture.runtime.network_output.len(), queued);

    // Malformed unaccepted ingress must close this peer without turning a
    // recoverable protocol rejection into a permanent durability failure.
    let malformed = bace_transport::ReceivedMessage {
        sequence: u32::MAX,
        id: 1,
        queue: 9,
        bytes: action(0x4a, &[]),
    };
    assert!(matches!(
        fixture
            .runtime
            .handle_magic_message(key, &malformed)
            .unwrap(),
        MagicIngress::Accepted
    ));
    assert!(fixture.runtime.sessions[&key].terminated);
    assert!(fixture.runtime.sessions[&key].failure.is_none());
    fixture.shutdown().await;
}

/// A private delta gives the starter wand a native built-in Life boost.
/// The target is the player, the pool is the wand, and no spellbook
/// request or player-owned component stack should be used.
#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn targeted_wand_debits_the_owned_item_through_real_udp_and_sqlite() {
    use bace_storage_codec::{PackKey, PackLookup, PackRecord};
    let path = std::path::PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let generation = bace_storage_codec::load_manifest(&path, Default::default())
        .unwrap()
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    let key = PackKey {
        namespace: 1,
        id: 12748,
    };
    let PackLookup::Record(row) = generation.lookup(key).unwrap() else {
        panic!("starter wand")
    };
    let mut source = bace_content_tools::decode(row.bytes()).unwrap();
    assert_eq!(source.weenie_type, 35);
    for (id, value) in [
        (16, 0x600008),
        (94, 16),
        (106, 450),
        (107, 1000),
        (108, 1000),
        (117, 25),
    ] {
        crate::game_inventory::set(&mut source.properties.ints, id, value);
    }
    crate::game_inventory::set(&mut source.properties.data_ids, 28, 2072);
    crate::game_inventory::set(&mut source.properties.data_ids, 27, 0x400000e1);
    let delta = PackRecord {
        key,
        schema: 1,
        value: Some(bace_content_tools::compile_template(&source).unwrap()),
    };
    drop(generation);
    let mut fixture = Box::pin(entered::fixture_with_start_area(vec![delta], 0)).await;
    let actor = fixture.binding.actor.0;
    let key = fixture.key;
    let loading = fixture.runtime.sessions[&key].loading.as_ref().unwrap();
    let wand = loading
        .loaded
        .inventory
        .iter()
        .find(|i| i.entity.state.weenie_id == 12748)
        .expect("caster item")
        .entity
        .object_id;
    assert!(
        !loading
            .loaded
            .player
            .player
            .entity
            .state
            .properties
            .spell_book
            .iter()
            .any(|s| s.id == 2072)
    );
    fixture
        .client
        .send_message_on_queue(&fixture.runtime, key, 3, &action(0xa1, &[]));
    entered::poll_until(&mut fixture.runtime, &mut fixture.client, |r, _| {
        r.visibility
            .service
            .test_accepted_view(fixture.binding.actor)
            .is_some_and(|view| view.grounded && !view.held)
    })
    .await;
    let mut mode = action(0x53, &[8]);
    mode[4..8].copy_from_slice(&2u32.to_le_bytes());
    fixture
        .client
        .send_message_on_queue(&fixture.runtime, key, 3, &mode);
    let sent = std::time::Instant::now();
    entered::poll_until(&mut fixture.runtime, &mut fixture.client, |r, _| {
        !r.combat_ingress_blocked(key) && sent.elapsed() >= std::time::Duration::from_secs(1)
    })
    .await;
    let start = fixture.client.messages.len();
    let mut request = action(0x35, &[wand, actor]);
    request[4..8].copy_from_slice(&3u32.to_le_bytes());
    fixture
        .client
        .send_message_on_queue(&fixture.runtime, key, 3, &request);
    entered::poll_until(
        &mut fixture.runtime,
        &mut fixture.client,
        |runtime, client| {
            assert!(
                runtime.magic.failures.is_empty(),
                "{:?}",
                runtime.magic.failures
            );
            !runtime.magic_ingress_blocked(key)
                && client.messages[start..]
                    .iter()
                    .any(|m| use_done(m).is_some())
        },
    )
    .await;
    let events = &fixture.client.messages[start..];
    assert_eq!(events.iter().filter_map(use_done).collect::<Vec<_>>(), [0]);
    let saved = fixture
        .runtime
        .bootstrap
        .store
        .load(wand)
        .await
        .unwrap()
        .unwrap();
    let item = bace_storage_codec::ItemSaveV5::decode(&saved.bytes).unwrap();
    let current = item
        .entity
        .state
        .properties
        .ints
        .iter()
        .find(|p| p.id == 107)
        .unwrap()
        .value;
    assert!(
        (0..1000).contains(&current),
        "unchanged item mana {current}"
    );
    let baseline = fixture
        .runtime
        .online_saves
        .inventory_baseline(actor, wand)
        .unwrap();
    assert!(
        baseline
            .entity
            .state
            .properties
            .ints
            .iter()
            .any(|i| i.id == 107 && i.value == current)
    );
    fixture.shutdown().await;
}
