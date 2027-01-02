//! Indexed retail da50a013 ClientCombatSystem.cpp:723–765 can send
//! CancelAttack on jump charge before the movement state arrives.
use super::*;
use bace_gameplay_api::SessionId;
use bace_types::{AccountId, EntityId};
use movement::MovementIngress;

#[tokio::test]
async fn physical_cancel_leaves_the_cast_and_explicit_magic_cancel_in_order() {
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
            runtime.magic.intercept_attack_cancel(key, cancel),
            Some(MovementIngress::Blocked)
        ));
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
        assert!(runtime.magic.intercept_attack_cancel(key, other).is_none());
    }
    runtime.advance_magic_ingress(key).unwrap();
    assert!(matches!(
        runtime.magic.pending[&key].phase,
        Phase::AwaitingCast
    ));
    let talk = |line: &str| {
        let mut writer = bace_wire::Writer::new();
        writer.string16(line).unwrap();
        bace_transport::ReceivedMessage {
            sequence: 69,
            queue: 3,
            id: 1,
            bytes: bace_wire::GameActionEnvelope {
                sequence: 2,
                action: bace_wire::opcode::GameActionType::Talk,
                payload: &writer.into_bytes(),
            }
            .encode(256)
            .unwrap(),
        }
    };
    for phase in [Phase::AwaitingCast, Phase::Active(7)] {
        runtime.magic.pending.get_mut(&key).unwrap().phase = phase;
        assert!(matches!(
            runtime.magic.intercept_attack_cancel(key, cancel),
            Some(MovementIngress::Accepted)
        ));
        assert_eq!(runtime.magic.pending[&key].context, cast);
        for command in ["@fixcast", "/debugcast", "@FIXBUSY", "/castmeter on"] {
            assert_eq!(
                runtime.magic_blocks_message(key, &talk(command)),
                !matches!(runtime.magic.pending[&key].phase, Phase::Active(_))
            );
        }
        for command in [
            "@sudo fixcast",
            "@fixcaster",
            "/config AllowGive",
            "fixcast",
            "Hello",
        ] {
            assert!(runtime.magic_blocks_message(key, &talk(command)));
        }
    }
    // Use a distinct typed cancellation as a FIFO barrier. There must be
    // no cast cancellation receipt for the physical control between them.
    let explicit = ActionContext {
        sequence: 70,
        ..cast
    };
    assert!(
        runtime
            .simulation
            .input()
            .try_submit(Command::Cast {
                context: explicit,
                request: CastRequest::Cancel,
            })
            .is_ok()
    );
    for expected in [cast, explicit] {
        let result = runtime
            .simulation
            .cast_outcomes()
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        assert_eq!(result.context, expected);
        assert!(matches!(result.result, Err(CastRejection::NotBound)));
    }
    runtime.magic.pending.get_mut(&key).unwrap().phase = Phase::Terminal(CastOutcome {
        context: cast,
        result: Err(CastRejection::NotBound),
    });
    assert!(runtime.magic.intercept_attack_cancel(key, cancel).is_none());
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
    // Decode an authenticated untargeted request and retain its real
    // capture owner. This unavailable spell will drain on disconnect.
    let request = bace_transport::ReceivedMessage {
        sequence: 100,
        queue: 3,
        id: 1,
        bytes: GameActionEnvelope {
            sequence: 1,
            action: GameActionType::CastUntargetedSpell,
            payload: &u32::MAX.to_le_bytes(),
        }
        .encode(128)
        .unwrap(),
    };
    assert!(matches!(
        runtime.handle_magic_message(key, &request).unwrap(),
        MagicIngress::Accepted
    ));
    assert!(matches!(runtime.magic.pending[&key].phase, Phase::Capture));
    let cast = runtime.magic.pending[&key].context;
    assert_eq!(cast.sequence, 100);
    assert_eq!(binding(cast), fixture.binding);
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
    assert_eq!(runtime.magic.pending[&key].context, cast);
    assert!(!runtime.combat_ingress_blocked(key));
    fixture.shutdown().await;
}
