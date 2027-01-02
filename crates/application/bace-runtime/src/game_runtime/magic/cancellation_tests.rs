//! Indexed retail da50a013 ClientCombatSystem.cpp:723–765 can send
//! CancelAttack on jump charge before the movement state arrives.
use super::*;
use bace_gameplay_api::SessionId;
use bace_types::{AccountId, EntityId};

#[tokio::test]
async fn preparing_cast_precedes_priority_cancel_in_the_same_worker_fifo() {
    // The idle fixture has no bound actors. Both results should be NotBound.
    // The worker receipts establish the exact ordering without a spell pack.
    let (_cluster, _directory, mut runtime) =
        Box::pin(crate::game_runtime::tests::fixture::fixture()).await;
    let key = SessionKey {
        id: 1,
        generation: 9,
    };
    let cast = ActionContext {
        actor: EntityId(0x5000_0001),
        account: AccountId(1),
        session: SessionId(key.generation),
        sequence: 68,
    };
    let cancel = ActionContext {
        sequence: 69,
        ..cast
    };
    runtime.magic.pending.insert(
        key,
        Pending {
            activation: None,
            context: cast,
            request: CastRequest::Untargeted { spell: 1 },
            token: 1,
            phase: Phase::Capture,
        },
    );
    for phase in [
        Phase::Capture,
        Phase::Capturing,
        Phase::AwaitingProgram,
        Phase::Cast,
    ] {
        runtime.magic.pending.get_mut(&key).unwrap().phase = phase;
        assert!(matches!(
            runtime.handle_player_magic_cancel(cancel).unwrap(),
            MagicIngress::Blocked
        ));
        assert!(runtime.magic.cancellations.is_empty());
        assert_eq!(runtime.magic.pending[&key].context, cast);
    }
    for other in [
        ActionContext {
            session: SessionId(10),
            ..cancel
        },
        ActionContext {
            account: AccountId(2),
            ..cancel
        },
        ActionContext {
            actor: EntityId(0x5000_0002),
            ..cancel
        },
    ] {
        assert!(matches!(
            runtime.handle_player_magic_cancel(other).unwrap(),
            MagicIngress::Unsupported
        ));
    }
    runtime.advance_magic_ingress(key).unwrap();
    assert!(matches!(
        runtime.magic.pending[&key].phase,
        Phase::AwaitingCast
    ));
    assert!(matches!(
        runtime.handle_player_magic_cancel(cancel).unwrap(),
        MagicIngress::Accepted
    ));
    assert!(matches!(
        runtime.handle_player_magic_cancel(cancel).unwrap(),
        MagicIngress::Blocked
    ));
    for expected in [cast, cancel] {
        let result = runtime
            .simulation
            .cast_outcomes()
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        assert_eq!(result.context, expected);
        assert!(matches!(result.result, Err(CastRejection::NotBound)));
    }
    assert_eq!(runtime.magic.cancellations.remove(&key), Some(cancel));
    runtime.magic.pending.get_mut(&key).unwrap().phase = Phase::Terminal(CastOutcome {
        context: cast,
        result: Err(CastRejection::NotBound),
    });
    assert!(matches!(
        runtime.handle_player_magic_cancel(cancel).unwrap(),
        MagicIngress::Unsupported
    ));
    runtime.magic.pending.remove(&key);
    runtime.quiesce_now().unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        while runtime.requires_drain() {
            runtime.poll_now().unwrap();
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let mut shutdown = runtime
            .into_shutdown()
            .unwrap_or_else(|(error, _)| panic!("{error}"));
        while !shutdown.poll().unwrap() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn disconnect_drains_while_cancel_waits_for_spell_capture() {
    use bace_wire::{GameActionEnvelope, opcode::GameActionType};
    let mut fixture = Box::pin(crate::game_runtime::tests::entered::fixture()).await;
    let key = fixture.key;
    let runtime = &mut fixture.runtime;
    let cast = ActionContext {
        actor: fixture.binding.actor,
        account: fixture.binding.account,
        session: fixture.binding.session,
        sequence: 100,
    };
    // An unavailable spell terminates at capture without an admitted action.
    // The deferred input must not outlive its session while the owner drains.
    let token = runtime.token().unwrap();
    runtime.magic.pending.insert(
        key,
        Pending {
            activation: None,
            context: cast,
            request: CastRequest::Untargeted { spell: u32::MAX },
            token,
            phase: Phase::Capture,
        },
    );
    let bytes = GameActionEnvelope {
        sequence: 1,
        action: GameActionType::CancelAttack,
        payload: &[],
    }
    .encode(128)
    .unwrap();
    runtime.input_bytes += bytes.len();
    runtime.input.push_back(NetworkEvent::Message {
        key,
        message: bace_transport::ReceivedMessage {
            sequence: 101,
            queue: 3,
            id: 1,
            bytes,
        },
    });
    runtime.poll_ingress().unwrap();
    assert!(runtime.input.iter().any(|event| matches!(event,
        NetworkEvent::Message { key: k, message } if *k == key && message.sequence == 101)));
    assert!(runtime.magic.cancellations.is_empty());
    fixture.shutdown().await;
}
