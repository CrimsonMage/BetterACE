use super::*;
use bace_wire::{GameEventEnvelope, opcode::GameEventType};

#[tokio::test]
async fn rejected_npc_give_amount_completes_before_the_next_ordered_action() {
    let (_cluster, _directory, mut runtime, key, player) =
        Box::pin(crate::game_runtime::portals::tests::output_runtime()).await;
    runtime.players.test_mark_entered(key, player).unwrap();
    let npc = EntityId(0x8005_7d40);
    let item = EntityId(0x8000_0001);
    let source = crate::npc_persistence::NpcCheckpointBinding {
        source_version: 0,
        source_template: 12719,
        invocation: [1; 16],
        source: npc.0,
        program_hash: [2; 32],
        content_generation: [3; 32],
    };
    runtime.npc.coordinator.bind(source, 0).unwrap();

    for (sequence, amount) in [(55, 0_i32), (56, 1)] {
        let mut payload = Vec::new();
        payload.extend_from_slice(&npc.0.to_le_bytes());
        payload.extend_from_slice(&item.0.to_le_bytes());
        payload.extend_from_slice(&amount.to_le_bytes());
        let bytes = bace_wire::GameActionEnvelope {
            sequence,
            action: bace_wire::opcode::GameActionType::GiveObjectRequest,
            payload: &payload,
        }
        .encode(1024)
        .unwrap();
        runtime.input_bytes += bytes.len();
        runtime.input.push_back(NetworkEvent::Message {
            key,
            message: bace_transport::ReceivedMessage {
                sequence,
                id: sequence,
                queue: 3,
                bytes,
            },
        });
    }

    runtime
        .network_output
        .resize_with(runtime.limits.messages, || NetworkCommand::Terminate {
            key,
        });
    runtime.poll_ingress().unwrap();
    assert_eq!(runtime.input.len(), 2);
    assert_eq!(runtime.npc.coordinator.binding(npc), Some((source, 0)));
    assert!(!runtime.npc.coordinator.busy(npc));
    assert!(runtime.npc.handins.is_empty());
    assert!(runtime.sessions[&key].failure.is_none());

    runtime.network_output.clear();
    runtime.poll_ingress().unwrap();
    assert!(runtime.input.is_empty());
    assert_eq!(runtime.input_bytes, 0);
    assert!(runtime.sessions[&key].failure.is_none());
    assert_eq!(runtime.npc.handins[&npc].request.count, 1);
    assert_eq!(runtime.npc.handins[&npc].request.context.sequence, 56);

    let NetworkCommand::SendOrderedBatch {
        key: recipient,
        messages,
    } = runtime.network_output.pop_front().unwrap()
    else {
        panic!("expected a private NPC hand-in rejection");
    };
    assert_eq!(recipient, key);
    // Pinned ACE GameEventCommunicationTransientString and
    // GameEventInventoryServerSaveFailed use UI queue 9 and consecutive events.
    // Contents and field order come from HandleActionGiveObjectRequest and
    // the original serializer vectors in tools/bace-compat/fixtures/messages.json.
    assert_eq!(messages.len(), 2);
    let expected: [(GameEventType, &[u8]); 2] = [
        (
            GameEventType::CommunicationTransientString,
            b"\x16\x00Give amount not valid!",
        ),
        (
            GameEventType::InventoryServerSaveFailed,
            b"\x01\x00\x00\x80\x00\x00\x00\x00",
        ),
    ];
    for (index, ((queue, bytes), (event, payload))) in messages.iter().zip(expected).enumerate() {
        assert_eq!(*queue, 9);
        let envelope = GameEventEnvelope::decode(bytes, 28).unwrap();
        assert_eq!(envelope.object_id, player.actor.0);
        assert_eq!(envelope.sequence, index as u32 + 1);
        assert_eq!(envelope.event, event);
        assert_eq!(envelope.payload, payload);
    }

    runtime.poll_ingress().unwrap();
    assert!(runtime.network_output.is_empty());
}

#[test]
fn npc_use_preserves_reliable_message_order_when_payload_counter_differs() {
    // ACE GameActionUseItem reads only the target after the common GameAction
    // header. The payload counter is parsed, but character replay authority
    // follows the ordered transport message shared with F61C movement.
    let target = 0x8005_7d40u32;
    let bytes = bace_wire::GameActionEnvelope {
        sequence: 1,
        action: bace_wire::opcode::GameActionType::Use,
        payload: &target.to_le_bytes(),
    }
    .encode(1024)
    .unwrap();
    let message = bace_transport::ReceivedMessage {
        sequence: 55,
        id: 1,
        queue: 3,
        bytes,
    };
    let envelope = bace_wire::GameActionEnvelope::decode(&message.bytes, 1024).unwrap();
    assert_eq!(envelope.sequence, 1);
    assert_eq!(
        bace_wire::InventoryRequest::decode(envelope.action, envelope.payload, 1024, 0)
            .unwrap()
            .action,
        bace_wire::InventoryAction::Use(target)
    );
    let binding = CharacterBinding {
        actor: bace_types::EntityId(0x5000_0001),
        account: bace_types::AccountId(7),
        session: bace_gameplay_api::SessionId(9),
    };
    let context = player_context(binding, &message);
    assert_eq!(context.sequence, 55);
    assert_eq!(context.actor, binding.actor);
    assert_eq!(context.account, binding.account);
    assert_eq!(context.session, binding.session);
}

#[tokio::test]
async fn npc_use_completes_while_an_unrelated_hand_in_fails() {
    let (_cluster, _directory, mut runtime, key, binding) =
        Box::pin(crate::game_runtime::portals::tests::output_runtime()).await;
    let npc = EntityId(0x8005_7d40);
    runtime.npc.uses.insert(
        npc,
        Use {
            binding,
            key,
            result: Some(0),
            approaching: false,
            failure: None,
        },
    );
    let other_npc = EntityId(npc.0 + 1);
    runtime.npc.handins.insert(
        other_npc,
        HandIn {
            request: NpcHandInRequest {
                context: ActionContext {
                    actor: binding.actor,
                    account: binding.account,
                    session: binding.session,
                    sequence: 2,
                },
                source: other_npc,
                item: EntityId(0x8005_7d42),
                item_attunement: Some((1, 0)),
                contents: Default::default(),
                count: 1,
                event: [1; 16],
                operation: 2,
            },
            binding,
            key,
            phase: Phase::Ready,
            ticket: None,
            capture: None,
            snapshot: None,
            pending: None,
            critical: false,
            committed: false,
            coin_change: false,
            rows: vec![],
        },
    );

    // ACE Player.SendUseDoneEvent completes the Use on the player's session.
    let error = runtime.poll_npcs(Duration::ZERO).unwrap_err();
    assert_eq!(error, "NPC hand-in ticket missing");
    let NetworkCommand::SendOrderedBatch {
        key: recipient,
        messages,
    } = runtime.network_output.pop_front().unwrap()
    else {
        panic!("expected a private NPC completion");
    };
    assert_eq!(recipient, key);
    assert_eq!(messages.len(), 1);
    let (queue, bytes) = &messages[0];
    let event = GameEventEnvelope::decode(bytes, 4).unwrap();
    assert_eq!(*queue, 9);
    assert_eq!(event.object_id, binding.actor.0);
    assert_eq!(event.event, GameEventType::UseDone);
    assert_eq!(event.payload, &0_u32.to_le_bytes());

    assert!(!runtime.npc.uses.contains_key(&npc));
    assert!(runtime.npc.handins.contains_key(&other_npc));
    assert_eq!(runtime.poll_npcs(Duration::ZERO).unwrap_err(), error);
    assert!(runtime.network_output.is_empty());
}
