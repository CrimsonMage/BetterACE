//! Pinned ACE Healer.DoHealing sends a separate recipient notice and
//! Player_Combat.HandleActionChangeCombatMode honours the heal animation.
use super::*;
use bace_wire::{GameActionEnvelope, opcode::GameActionType as A};

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn two_players_heal_and_change_mode_after_motion() {
    let mut fixture = Box::pin(fixture_with_healer()).await;
    let (mut healer, key, actor, _, _) =
        Box::pin(inventory::enter_second_player(&mut fixture, true)).await;
    let patient = fixture.binding.actor;
    let first_key = fixture.key;
    let kit = fixture.runtime.sessions[&key]
        .loading
        .as_ref()
        .unwrap()
        .loaded
        .inventory
        .iter()
        .find(|row| row.entity.state.weenie_id == 12748)
        .expect("private deterministic kit")
        .entity
        .object_id;
    let use_done = |bytes: &[u8]| bytes.get(12..16) == Some(&0x1c7u32.to_le_bytes()[..]);
    // ACE GameMessagePrivateUpdatePropertyInt, PropertyInt.CombatMode = Melee.
    let melee = |bytes: &[u8]| {
        bytes.len() == 13
            && bytes.starts_with(&0x2cdu32.to_le_bytes())
            && bytes[5..9] == 40u32.to_le_bytes()
            && bytes[9..] == 2u32.to_le_bytes()
    };
    let action = |sequence, action, payload: &[u8]| {
        GameActionEnvelope {
            sequence,
            action,
            payload,
        }
        .encode(1024)
        .unwrap()
    };
    let ready = action(1, A::LoginComplete, &[]);
    healer.send_message_on_queue(&fixture.runtime, key, 3, &ready);
    fixture
        .client
        .send_message_on_queue(&fixture.runtime, first_key, 3, &ready);
    poll_until_pair(
        &mut fixture.runtime,
        &mut fixture.client,
        &mut healer,
        |runtime, _, _| {
            [patient, actor].iter().all(|&id| {
                runtime
                    .visibility
                    .service
                    .test_accepted_view(id)
                    .is_some_and(|v| v.grounded && !v.held)
            })
        },
    )
    .await;
    let store = fixture.runtime.bootstrap.store.clone();
    let health = |bytes: &[u8]| {
        bace_storage_codec::PlayerSaveV6::decode_or_migrate(bytes)
            .unwrap()
            .player
            .entity
            .state
            .properties
            .secondary_attributes
            .iter()
            .find(|p| p.id == 1)
            .unwrap()
            .value
            .current_level
    };
    let before = health(&store.load(patient.0).await.unwrap().unwrap().bytes);
    let from_healer = healer.messages.len();
    let from_patient = fixture.client.messages.len();
    let payload = [kit.to_le_bytes(), patient.0.to_le_bytes()].concat();
    healer.send_message_on_queue(
        &fixture.runtime,
        key,
        3,
        &action(2, A::UseWithTarget, &payload),
    );
    poll_until_pair(
        &mut fixture.runtime,
        &mut fixture.client,
        &mut healer,
        |runtime, _, _| {
            runtime.healing_kit_failure(key).is_some() || runtime.healing_delays_combat_mode(key)
        },
    )
    .await;
    assert_eq!(fixture.runtime.healing_kit_failure(key), None);
    assert!(!fixture.runtime.healing_delays_combat_mode(first_key));
    let mode = action(3, A::ChangeCombatMode, &2u32.to_le_bytes());
    let held = bace_transport::ReceivedMessage {
        sequence: 100,
        id: 1,
        queue: 3,
        bytes: mode.clone(),
    };
    assert!(matches!(
        fixture.runtime.handle_combat_message(key, &held).unwrap(),
        movement::MovementIngress::Blocked
    ));
    healer.send_message_on_queue(&fixture.runtime, key, 3, &mode);
    poll_until_pair(
        &mut fixture.runtime,
        &mut fixture.client,
        &mut healer,
        |runtime, patient, healer| {
            runtime.healing_kit_failure(key).is_some()
                || (!runtime.healing_delays_combat_mode(key)
                    && healer.messages[from_healer..]
                        .iter()
                        .any(|m| m.queue == 9 && melee(&m.bytes))
                    && patient.messages[from_patient..]
                        .iter()
                        .any(|m| m.bytes.windows(9).any(|w| w == b"heals you")))
        },
    )
    .await;
    assert_eq!(fixture.runtime.healing_kit_failure(key), None);
    let replies = &healer.messages[from_healer..];
    let done_at = replies
        .iter()
        .position(|m| m.queue == 9 && use_done(&m.bytes))
        .unwrap();
    let mode_at = replies
        .iter()
        .position(|m| m.queue == 9 && melee(&m.bytes))
        .unwrap();
    assert!(done_at < mode_at, "combat mode overtook healing");
    let spent = store.load(kit).await.unwrap().unwrap();
    let saved = bace_storage_codec::ItemSaveV5::decode_or_migrate(&spent.bytes, None).unwrap();
    assert_eq!(
        saved
            .entity
            .state
            .properties
            .ints
            .iter()
            .find(|p| p.id == 92)
            .unwrap()
            .value,
        2
    );
    assert_eq!(
        health(&store.load(patient.0).await.unwrap().unwrap().bytes),
        before + 1
    );
    let healer_saved = store.load(actor.0).await.unwrap().unwrap();
    let saved = bace_storage_codec::PlayerSaveV6::decode_or_migrate(&healer_saved.bytes).unwrap();
    assert_eq!(
        saved
            .player
            .entity
            .state
            .properties
            .skills
            .iter()
            .find(|p| p.id == 21)
            .unwrap()
            .value
            .resistance_at_last_check,
        2
    );
    assert_eq!(
        fixture.client.messages[from_patient..]
            .iter()
            .filter(|m| m.bytes.windows(9).any(|w| w == b"heals you"))
            .count(),
        1
    );
    healer.disconnect(&fixture.runtime, key);
    poll_until_pair(
        &mut fixture.runtime,
        &mut fixture.client,
        &mut healer,
        |runtime, _, _| !runtime.sessions.contains_key(&key),
    )
    .await;
    fixture.shutdown().await;
}
