use super::*;
use bace_transport::PeerConfig;

#[test]
fn reliable_preflight_distinguishes_temporary_pressure_from_rejection() {
    let mut peer = Peer::new(
        PeerConfig {
            max_outgoing_messages: 1,
            ..PeerConfig::default()
        },
        PeerSeeds {
            client: 1,
            server: 2,
        },
        0,
    )
    .unwrap();
    let first = (9, vec![1, 0, 0, 0]);
    let next = (9, vec![2, 0, 0, 0]);
    assert_eq!(
        admit_reliable_batch(&mut peer, vec![first.clone()]),
        ReliableBatchResult::Accepted
    );
    assert_eq!(
        admit_reliable_batch(&mut peer, vec![next.clone()]),
        ReliableBatchResult::Backpressure
    );
    assert_eq!(peer.queued_message_bytes(), 4);
    assert!(!peer.is_closed());
    assert!(!peer.poll(0, 0.0).unwrap().is_empty());
    assert_eq!(peer.queued_message_bytes(), 0);
    assert_eq!(
        admit_reliable_batch(&mut peer, vec![first, next.clone()]),
        ReliableBatchResult::Rejected
    );
    assert_eq!(peer.queued_message_bytes(), 0);
    assert_eq!(
        admit_reliable_batch(&mut peer, vec![next]),
        ReliableBatchResult::Accepted
    );
}

#[tokio::test]
async fn network_activity_signals_a_retained_event_when_it_reaches_the_receiver() {
    use std::sync::mpsc;

    let (_commands, command_input) = mpsc::sync_channel(1);
    let (event_output, events) = mpsc::sync_channel(1);
    let activity = Arc::new(tokio::sync::Notify::new());
    let mut engine = Engine::new(
        NetworkThreadConfig {
            bind_address: "127.0.0.1:0".parse().unwrap(),
            ..NetworkThreadConfig::default()
        },
        command_input,
        event_output.clone(),
        event_output,
        Arc::new(AtomicBool::new(false)),
        activity.clone(),
    )
    .unwrap();
    let first = SessionKey {
        id: 1,
        generation: 1,
    };
    let second = SessionKey {
        id: 2,
        generation: 2,
    };
    engine.event(NetworkEvent::Connected { key: first });
    engine.event(NetworkEvent::Connected { key: second });
    tokio::time::timeout(Duration::from_secs(1), activity.notified())
        .await
        .unwrap();
    assert!(matches!(events.try_recv(), Ok(NetworkEvent::Connected { key }) if key == first));
    assert!(events.try_recv().is_err());
    assert!(
        tokio::time::timeout(Duration::ZERO, activity.notified())
            .await
            .is_err()
    );

    engine.flush_application_events().unwrap();
    tokio::time::timeout(Duration::from_secs(1), activity.notified())
        .await
        .unwrap();
    assert!(matches!(events.try_recv(), Ok(NetworkEvent::Connected { key }) if key == second));
}

#[test]
fn command_results_retain_exact_correlation_while_client_events_are_saturated() {
    use std::sync::mpsc;

    let (_commands, command_input) = mpsc::sync_channel(4);
    let (event_output, events) = mpsc::sync_channel(1);
    let (result_output, results) = mpsc::sync_channel(1);
    let mut engine = Engine::new(
        NetworkThreadConfig {
            bind_address: "127.0.0.1:0".parse().unwrap(),
            command_capacity: 4,
            event_capacity: 1,
            ..NetworkThreadConfig::default()
        },
        command_input,
        event_output,
        result_output,
        Arc::new(AtomicBool::new(false)),
        Arc::new(tokio::sync::Notify::new()),
    )
    .unwrap();
    let first = SessionKey {
        id: 1,
        generation: 1,
    };
    let second = SessionKey {
        id: 2,
        generation: 2,
    };
    engine.event(NetworkEvent::Connected { key: first });
    engine.event(NetworkEvent::Connected { key: second });
    for correlation in [91, 92] {
        engine.command(
            NetworkCommand::SendReliableBatch {
                key: second,
                correlation,
                messages: vec![(9, vec![1, 0, 0, 0])],
            },
            0,
        );
    }
    engine.command(NetworkCommand::EnterWorldCommitted { key: second }, 0);
    for expected in [91, 92] {
        engine.flush_application_events().unwrap();
        engine.flush_command_results().unwrap();
        assert!(matches!(
            results.try_recv(),
            Ok(NetworkEvent::ReliableBatchAdmission {
                key,
                correlation,
                result: ReliableBatchResult::Rejected,
            }) if key == second && correlation == expected
        ));
    }
    engine.flush_command_results().unwrap();
    assert!(matches!(
        results.try_recv(),
        Ok(NetworkEvent::CommandRejected { key }) if key == second
    ));
    assert!(results.try_recv().is_err());
    assert!(matches!(events.try_recv(), Ok(NetworkEvent::Connected { key }) if key == first));
    engine.flush_application_events().unwrap();
    assert!(matches!(events.try_recv(), Ok(NetworkEvent::Connected { key }) if key == second));
}
