use super::*;
pub(in crate::game_runtime) mod entered;
pub(in crate::game_runtime) mod fixture;

#[tokio::test]
async fn verified_login_runs_before_queued_lifecycle_work_reborrows_the_owner() {
    use bace_auth::{
        AccountName, AccountRepository, CreateAccountOutcome, NewAccount, PasswordService,
    };

    let (_cluster, _directory, mut runtime) = fixture::fixture().await;
    let hash = PasswordService::new(1)
        .unwrap()
        .hash(b"synthetic-password")
        .unwrap();
    let create = |name| NewAccount {
        name: AccountName::parse(name).unwrap(),
        password_hash: hash.clone(),
    };
    let CreateAccountOutcome::Created(first) = runtime
        .bootstrap
        .store
        .create(create("first-login"))
        .await
        .unwrap()
    else {
        panic!("first account")
    };
    let CreateAccountOutcome::Created(verified) = runtime
        .bootstrap
        .store
        .create(create("verified-login"))
        .await
        .unwrap()
    else {
        panic!("verified account")
    };
    let first_key = SessionKey {
        id: 3,
        generation: 10,
    };
    let verified_key = SessionKey {
        id: 4,
        generation: 11,
    };
    runtime.players.authenticated(first_key, &first).unwrap();
    runtime
        .login_queue
        .push_back((first_key, PlayerIoAction::Roster));
    runtime.pending_auth = Some(crate::authentication_pool::AuthenticationCompletion {
        key: verified_key,
        result: Ok(verified),
    });

    runtime.poll_lifecycle(Duration::ZERO, 0).unwrap();
    assert!(runtime.sessions.contains_key(&verified_key));
    assert!(runtime.login_busy_for(first_key));
    assert!(runtime.pending_auth.is_none());

    let original = runtime.login_job.take().unwrap();
    let (resume, gated) = tokio::sync::oneshot::channel();
    runtime.login_job = Some(Box::pin(async move {
        gated.await.unwrap();
        original.await
    }));
    tokio::select! {
        biased;
        result = runtime.wait_for_lifecycle_io() => panic!("gated lifecycle ended: {result:?}"),
        _ = std::future::ready(()) => {}
    }
    assert!(runtime.login_busy_for(first_key));
    resume.send(()).unwrap();
    tokio::time::timeout(Duration::from_secs(2), runtime.wait_for_lifecycle_io())
        .await
        .unwrap()
        .unwrap();
    assert!(!runtime.login_busy_for(first_key));
    assert!(runtime.login_job.is_none());
}

#[tokio::test]
async fn unsupported_input_is_ignored_while_unmatched_owner_outcomes_remain_held() {
    use bace_auth::{
        AccountName, AccountRepository, CreateAccountOutcome, NewAccount, PasswordService,
    };
    let (_cluster, directory, mut runtime) = fixture::fixture().await;
    let diagnostics = Arc::new(
        bace_observability::LogStore::open(&directory.path().join("game-diagnostics")).unwrap(),
    );
    runtime.attach_diagnostic_log(diagnostics.clone());
    let CreateAccountOutcome::Created(account) = runtime
        .bootstrap
        .store
        .create(NewAccount {
            name: AccountName::parse("driver-retention").unwrap(),
            password_hash: PasswordService::new(1)
                .unwrap()
                .hash(b"synthetic-password")
                .unwrap(),
        })
        .await
        .unwrap()
    else {
        panic!("new account")
    };
    let key = SessionKey {
        id: 7,
        generation: 11,
    };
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
    let unknown = NetworkEvent::Message {
        key,
        message: bace_transport::ReceivedMessage {
            sequence: 1,
            id: 1,
            queue: 9,
            bytes: vec![0xff; 4],
        },
    };
    runtime.input.push_back(unknown);
    runtime.input_bytes = 4;
    runtime.poll_ingress().unwrap();
    assert!(
        runtime.input.is_empty(),
        "unaccepted unknown packets cannot occupy the shared ingress queue indefinitely"
    );
    assert!(!runtime.sessions[&key].terminated);
    assert!(
        runtime.sessions[&key].failure.is_none(),
        "rejection cannot poison the durable logout owner"
    );
    // ACE's fragment queue is transport metadata: InboundMessageManager routes
    // by opcode and session state, regardless of the queue number.
    let unknown_action = bace_wire::GameActionEnvelope {
        sequence: 1,
        action: bace_wire::opcode::GameActionType(0xdead),
        payload: &[],
    }
    .encode(1024)
    .unwrap();
    for queue in 0..12 {
        runtime.input.push_back(NetworkEvent::Message {
            key,
            message: bace_transport::ReceivedMessage {
                sequence: u32::from(queue) + 2,
                id: 1,
                queue,
                bytes: unknown_action.clone(),
            },
        });
        runtime.input_bytes = unknown_action.len();
        runtime.poll_ingress().unwrap();
        assert!(
            runtime.input.is_empty(),
            "queue {queue} retained unknown action"
        );
        assert!(
            !runtime.sessions[&key].terminated,
            "queue {queue} closed peer"
        );
    }
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if diagnostics.recent(0).records.iter().any(|record| {
                record.event == "game.unsupported_message"
                    && record.message.contains("queue 11")
                    && record.message.contains("action 0x0000dead")
            }) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("unsupported queue and action reached diagnostic log");
    runtime.input.push_back(NetworkEvent::Terminated {
        key,
        reason: crate::network::NetworkStopReason::PeerDisconnected,
    });
    runtime.poll_ingress().unwrap();
    assert!(runtime.sessions[&key].terminated);
    assert!(runtime.sessions[&key].disconnected);
    runtime.poll_ingress().unwrap();
    assert!(
        runtime.input.is_empty(),
        "only unaccepted input is cancelled"
    );
    assert_eq!(runtime.input_bytes, 0);
    let world = runtime.world.as_mut().unwrap();
    world.pending = Some(bace_simulation::GeneratorCommandOutcome {
        correlation: 999,
        admission: None,
        request: None,
        result: Err(bace_simulation::GeneratorServiceError::Invalid),
    });
    assert!(
        runtime
            .poll_world(Duration::ZERO, 1_800_000_000_000)
            .is_err()
    );
    assert_eq!(
        runtime
            .world
            .as_ref()
            .unwrap()
            .pending
            .as_ref()
            .unwrap()
            .correlation,
        999
    );
    runtime.bootstrap.world_owner.check().await.unwrap();
    // Exact injected unknown read-result remains available; neither output value
    // nor error may be mistaken for the routine capture currently owned elsewhere.
    runtime.unexpected_snapshot = Some(bace_simulation::PlayerSnapshotOutcome {
        correlation: 123,
        result: Err(bace_simulation::CharacterRegistrationError::DurabilityPending),
    });
    assert!(
        runtime
            .poll_durability(Duration::ZERO, 1_800_000_000_000)
            .is_err()
    );
    assert_eq!(
        runtime.unexpected_snapshot.as_ref().unwrap().correlation,
        123
    );
    runtime.world.as_mut().unwrap().pending = None;
    runtime.unexpected_snapshot = None;
    // The test injected no gameplay owner. Explicitly quiesce the empty service
    // rather than treating constructor success as a durability receipt.
    runtime.quiesce(Duration::ZERO).unwrap();
    for _ in 0..80 {
        let _ = runtime.poll(runtime.clock.monotonic.elapsed());
        tokio::time::sleep(Duration::from_millis(5)).await;
        if runtime.sessions.is_empty() && runtime.regions_quiesced {
            break;
        }
    }
    assert!(runtime.sessions.is_empty());
    assert!(
        runtime.regions_quiesced,
        "quiesce={:?}, failure={:?}, world_pending={:?}, login={:?}/{}, preparation={}, requests={}",
        runtime.regions_quiesce,
        runtime.failure,
        runtime
            .world
            .as_ref()
            .and_then(|w| w.pending.as_ref())
            .map(|p| (p.correlation, p.result)),
        runtime.login_owner,
        runtime.login_queue.len(),
        runtime.preparation.pending(),
        runtime.request_regions.len()
    );
}
