use super::*;
use bace_wire::{GameActionEnvelope, opcode::GameActionType};
use std::collections::VecDeque;

fn message(id: u16, sequence: u32, action: GameActionType) -> NetworkEvent {
    NetworkEvent::Message {
        key: SessionKey { id, generation: 1 },
        message: bace_transport::ReceivedMessage {
            id: 0,
            sequence,
            queue: 3,
            bytes: GameActionEnvelope {
                sequence,
                action,
                payload: &[],
            }
            .encode(1024)
            .unwrap(),
        },
    }
}

#[test]
fn backpressure_rotates_peers_without_reordering_their_movement() {
    let mut input = VecDeque::from([
        message(1, 26, GameActionType::MoveToState),
        message(2, 5, GameActionType::Use),
        message(1, 29, GameActionType::MoveToState),
    ]);
    assert_eq!(
        drive_retained_ingress(&mut input, 1, 1024, |event| Err(Box::new(event))),
        0
    );
    let mut delivered = Vec::new();
    drive_retained_ingress(&mut input, 3, 1024, |event| {
        let NetworkEvent::Message { key, message } = event else {
            panic!("retained gameplay message");
        };
        delivered.push((key.id, message.sequence));
        Ok(())
    });
    assert_eq!(delivered, [(2, 5), (1, 26), (1, 29)]);
    assert!(input.is_empty());
}

#[test]
fn movement_can_interrupt_a_waiting_ordinary_request() {
    let mut input = VecDeque::from([
        message(1, 20, GameActionType::Use),
        message(1, 21, GameActionType::MoveToState),
    ]);
    drive_retained_ingress(&mut input, 1, 1024, |event| Err(Box::new(event)));
    let mut seen = Vec::new();
    drive_retained_ingress(&mut input, 2, 1024, |event| {
        let NetworkEvent::Message { message, .. } = event else {
            panic!("retained gameplay message");
        };
        seen.push(message.sequence);
        Ok(())
    });
    assert_eq!(seen, [21, 20]);
}

#[tokio::test]
async fn burst_charges_new_loads_and_retains_the_next_selection_in_order() {
    let (_cluster, _dir, mut runtime) = crate::game_runtime::tests::fixture::fixture().await;
    assert_eq!(runtime.limits.loading, 1);
    let password_hash = bace_auth::PasswordService::new(1)
        .unwrap()
        .hash(b"synthetic-password")
        .unwrap();
    for id in 1..=2 {
        let key = SessionKey { id, generation: 1 };
        let account = bace_auth::AccountRecord {
            id: bace_types::AccountId(id.into()),
            name: bace_auth::AccountName::parse(&format!("burst{id}")).unwrap(),
            password_hash: password_hash.clone(),
            access_level: bace_auth::AccessLevel::Player,
            disabled: false,
        };
        let mut request = bace_wire::Writer::new();
        request.u32(bace_wire::opcode::GameMessageOpcode::CharacterEnterWorld.0);
        request.u32(0x50000000 + u32::from(id));
        request.string16(account.name.as_str()).unwrap();
        runtime.players.authenticated(key, &account).unwrap();
        runtime.sessions.insert(
            key,
            Session {
                account,
                connected: true,
                closing: false,
                terminated: false,
                disconnected: false,
                loading: None,
                failure: None,
            },
        );
        let event = NetworkEvent::Message {
            key,
            message: bace_transport::ReceivedMessage {
                sequence: 1,
                id: 1,
                queue: 9,
                bytes: request.into_bytes(),
            },
        };
        runtime.input_bytes += event_bytes(&event);
        runtime.input.push_back(event);
    }
    runtime.poll_ingress().unwrap();
    assert_eq!(runtime.login_queue.len(), 1);
    assert_eq!(runtime.login_queue[0].0.id, 1);
    assert_eq!(runtime.input.len(), 1);
    // A later pass must count the previous offer even before SQL starts.
    runtime.poll_ingress().unwrap();
    assert_eq!(runtime.login_queue.len(), 1);
    assert_eq!(runtime.input.len(), 1);
    runtime.login_queue.pop_front();
    runtime.poll_ingress().unwrap();
    assert_eq!(runtime.login_queue[0].0.id, 2);
    assert_eq!(runtime.input_bytes, 0);
}
