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
            gear: None,
            capture: None,
            snapshot: None,
            pending: None,
            critical: false,
            committed: false,
            coin_change: false,
            rejection: None,
            offer: None,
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

// The coordinator has no delivery pending between PrepareHandIn and the
// player capture. A different session cannot replace that source's owner.
#[tokio::test]
async fn another_session_cannot_rebind_an_npc_awaiting_handin_capture() {
    use crate::game_runtime::inventory::InventoryIngress as I;
    use bace_wire::opcode::GameActionType as A;
    let (_cluster, _directory, mut runtime, key, binding) =
        Box::pin(crate::game_runtime::portals::tests::output_runtime()).await;
    runtime.players.test_mark_entered(key, binding).unwrap();
    let source = EntityId(0x8005_7d40);
    let checkpoint = crate::npc_persistence::NpcCheckpointBinding {
        source_version: 0,
        source_template: 12719,
        invocation: [2; 16],
        source: source.0,
        program_hash: [3; 32],
        content_generation: [4; 32],
    };
    runtime.npc.coordinator.bind(checkpoint, 0).unwrap();
    let owner = SessionKey {
        generation: key.generation + 1,
        ..key
    };
    let original = NpcHandInRequest {
        context: ActionContext {
            actor: EntityId(0x5000_0044),
            account: bace_types::AccountId(7),
            session: bace_gameplay_api::SessionId(owner.generation),
            sequence: 8,
        },
        source,
        item: EntityId(0x8005_7d42),
        item_attunement: Some((1, 0)),
        contents: Default::default(),
        count: 1,
        event: [2; 16],
        operation: 9,
    };
    runtime.npc.handins.insert(
        source,
        HandIn {
            request: original.clone(),
            binding: CharacterBinding {
                actor: original.context.actor,
                account: original.context.account,
                session: original.context.session,
            },
            key: owner,
            phase: Phase::Ready,
            ticket: None,
            gear: None,
            capture: Some(88),
            snapshot: None,
            pending: None,
            critical: true,
            committed: false,
            coin_change: false,
            rejection: None,
            offer: None,
            rows: vec![],
        },
    );
    let attempt = |action, fields: &[u32]| bace_transport::ReceivedMessage {
        sequence: 55,
        id: 1,
        queue: 3,
        bytes: bace_wire::GameActionEnvelope {
            sequence: 1,
            action,
            payload: &fields
                .iter()
                .flat_map(|v| v.to_le_bytes())
                .collect::<Vec<_>>(),
        }
        .encode(1024)
        .unwrap(),
    };
    let give = attempt(A::GiveObjectRequest, &[source.0, 0x8000_0001, 1]);
    let use_item = attempt(A::Use, &[source.0]);
    assert!(matches!(
        runtime.handle_npc_message(key, &give),
        Ok(I::Accepted)
    ));
    assert!(matches!(
        runtime.handle_npc_message(key, &use_item),
        Ok(I::Blocked)
    ));
    assert_eq!(
        runtime.npc.coordinator.binding(source),
        Some((checkpoint, 0))
    );
    assert!(!runtime.npc.coordinator.busy(source));
    assert!(!runtime.npc.uses.contains_key(&source));
    let held = &runtime.npc.handins[&source];
    assert_eq!(held.request, original);
    assert_eq!(held.key, owner);
    assert!(held.critical);
    assert_eq!(held.capture, Some(88));
    let NetworkCommand::SendOrderedBatch {
        key: recipient,
        messages,
    } = runtime.network_output.pop_front().unwrap()
    else {
        panic!("expected rejection")
    };
    assert_eq!(recipient, key);
    let failed = GameEventEnvelope::decode(&messages[0].1, 1024).unwrap();
    assert_eq!(failed.event, GameEventType::InventoryServerSaveFailed);
    assert_eq!(failed.payload, b"\x01\x00\x00\x80\x00\x00\x00\x00");
}

// Player_Inventory.cs:3390–3414,3451–3455,3475–3476 and ACE.Entity/Enum/WeenieError*.cs.
#[test]
fn npc_handin_rejections_preserve_ace_event_order_and_reason() {
    use bace_replication::InventoryProjection as P;
    use bace_wire::{GroupEvent::ErrorWithString, InventoryEvent::SaveFailed};
    for (reason, code, named_first) in [
        (Reject::Cowers, 0x058a, false),
        (Reject::NotWanted, 0x046a, true),
        (Reject::GiveDisabled, 0x03ef, false),
        (Reject::Busy, 0x04ce, false),
    ] {
        let mut steps = Vec::new();
        feedback::reject(&mut steps, 27, Some("Alcott"), Some(reason));
        assert_eq!(steps.len(), 2);
        assert!(
            matches!(steps[usize::from(!named_first)],P::Group(ErrorWithString {code: found,text:"Alcott"}) if found==code)
        );
        assert!(matches!(
            steps[usize::from(named_first)],
            P::Event(SaveFailed {
                item_id: 27,
                error: 0
            })
        ));
    }
    for (reason, code) in [
        (Reject::Trading, 0x0453),
        (Reject::ActivePet, 0x0426),
        (Reject::Cancelled, 0x0036),
    ] {
        let mut steps = Vec::new();
        feedback::reject(&mut steps, 27, Some("Alcott"), Some(reason));
        assert!(
            matches!(steps.last(),Some(P::Event(SaveFailed {item_id:27,error})) if *error == code)
        );
        if reason == Reject::ActivePet {
            assert!(matches!(
                steps.first(),
                Some(P::Social(bace_wire::SocialEvent::Transient(
                    "You must unsummon your pet before you can transfer this item!"
                )))
            ));
        }
    }
}

#[test]
fn npc_give_uses_accepted_quantity_and_examination_always_uses_the_singular() {
    use bace_content::{Property, WeenieV1};
    let mut item = WeenieV1 {
        schema_version: 1,
        weenie_id: 1,
        class_name: "fixture".into(),
        weenie_type: 1,
        last_modified: None,
        properties: Default::default(),
    };
    item.properties.strings.push(Property {
        id: 1,
        value: "Torch".into(),
    });
    item.properties.ints.push(Property { id: 131, value: 3 });
    item.properties.bools.push(Property {
        id: 81,
        value: true,
    });
    let materials = BTreeMap::from([(3, "Ivory".to_string())]);
    let offer = feedback::Offer::prepare(&item, 1001, &materials).unwrap();
    assert_eq!(
        offer.message("Alcott", true),
        "You give Alcott 1,001 Ivory Torches."
    );
    assert_eq!(offer.container_type, 2);
    item.properties.strings.push(Property {
        id: 20,
        value: "Staves".into(),
    });
    let offer = feedback::Offer::prepare(&item, 2, &materials).unwrap();
    assert_eq!(
        offer.message("Alcott", true),
        "You give Alcott 2 Ivory Staves."
    );
    let offer = feedback::Offer::prepare(&item, 0, &materials).unwrap();
    assert_eq!(
        offer.message("Alcott", false),
        "You allow Alcott to examine your Ivory Torch."
    );
}
