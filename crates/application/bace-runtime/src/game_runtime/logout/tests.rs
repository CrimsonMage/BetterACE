use super::*;
use crate::game_runtime::tests::entered::{EnteredFixture, fixture, poll_until};

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn rejected_detach_gives_critical_work_a_turn_before_retry() {
    let mut fixture = Box::pin(fixture()).await;
    let key = fixture.key;
    let binding = fixture.binding;
    let actor = binding.actor.0;
    let poll_logout = |runtime: &mut GameRuntime| {
        let elapsed = runtime.clock.monotonic.elapsed();
        let unix = runtime.clock.unix_millis + u64::try_from(elapsed.as_millis()).unwrap();
        runtime.poll_logout(elapsed, unix).unwrap();
    };

    // Already-reserved valuable work is an ordinary wait for logout.
    fixture
        .runtime
        .online_saves
        .begin_critical(&[actor])
        .unwrap();
    fixture.runtime.logoff_requested.insert(key);
    poll_logout(&mut fixture.runtime);
    assert!(fixture.runtime.logout[&key].request.is_none());
    assert!(fixture.runtime.sessions[&key].failure.is_none());
    fixture
        .runtime
        .online_saves
        .cancel_critical(&[actor])
        .unwrap();

    // Force one real simulation rejection at the revision fence. The test
    // owns this sole detach request and observes the adapter turn that adopts it.
    let correlation = fixture.runtime.token().unwrap();
    assert!(
        fixture
            .runtime
            .simulation
            .input()
            .try_submit(Command::DetachPlayer(PlayerDetachRequest {
                correlation,
                binding,
                expected_revision: u64::MAX,
                capture_final: true,
                expected_items: Vec::new(),
            }))
            .is_ok()
    );
    fixture.runtime.logout.get_mut(&key).unwrap().request = Some(correlation);
    fixture
        .runtime
        .online_saves
        .set_detach_pending(actor, true)
        .unwrap();
    fixture
        .runtime
        .begin_portal_disconnect(key, correlation)
        .unwrap();

    tokio::time::timeout(Duration::from_secs(3), async {
        while fixture.runtime.logout[&key].detach_retries == 0 {
            poll_logout(&mut fixture.runtime);
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    let work = &fixture.runtime.logout[&key];
    assert_eq!(work.detach_blocker, Some("character revision fence"));
    assert!(work.request.is_none());
    fixture
        .runtime
        .online_saves
        .begin_critical(&[actor])
        .unwrap();
    poll_logout(&mut fixture.runtime);
    assert!(fixture.runtime.logout[&key].request.is_none());
    assert!(fixture.runtime.sessions[&key].failure.is_none());
    fixture
        .runtime
        .online_saves
        .cancel_critical(&[actor])
        .unwrap();

    tokio::time::timeout(
        Duration::from_secs(12),
        poll_until(&mut fixture.runtime, &mut fixture.client, |runtime, _| {
            runtime.sessions[&key].loading.is_none()
        }),
    )
    .await
    .unwrap();
    let lease = fixture
        .runtime
        .bootstrap
        .store
        .character_lease(actor)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(lease.state, OwnershipState::Offline);
    fixture.shutdown().await;
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn rejected_unloaded_admission_aborts_the_exact_lease_on_shutdown() {
    let rejection = "world rejected preparation: Capacity; original admission retained";
    let mut fixture = logged_off_fixture().await;
    let key = fixture.key;
    let binding = fixture.binding;
    let actor = binding.actor.0;
    let store = fixture.runtime.bootstrap.store.clone();
    let before = store.load(actor).await.unwrap().unwrap();

    // Use a real SQL Loading lease and submit an already-stamped body to the
    // live simulation. Admission must reject it before adopting the player.
    let action = PlayerIoAction::Load(actor);
    let work = fixture.runtime.players.begin_io(key, action).unwrap();
    fixture.runtime.login_owner = Some((key, action));
    fixture.runtime.login_job = Some(Box::pin(work.execute()));
    while fixture.runtime.login_job.is_some() {
        fixture.runtime.wait_for_lifecycle_io().await.unwrap();
    }
    assert_eq!(fixture.runtime.sessions[&key].failure, None);
    let loaded = fixture.runtime.players.loaded(key).unwrap();
    let loading_lease = loaded.lease;
    let mut prepared = crate::player_service::tests::fixture::fixture(binding).1;
    prepared.identity = Some(loaded.identity);
    prepared
        .combatant
        .stamp_body(bace_types::ObjectGuid((1_u64 << 63) | 1))
        .unwrap();
    fixture
        .runtime
        .sessions
        .get_mut(&key)
        .unwrap()
        .loading
        .as_mut()
        .unwrap()
        .phase = lifecycle::Phase::Admission;
    fixture
        .runtime
        .players
        .stage_admission(key, prepared)
        .unwrap_or_else(|(error, _)| panic!("{error}"));
    assert_eq!(
        fixture
            .runtime
            .players
            .flush_admissions(&fixture.runtime.simulation.input(), 1),
        1
    );
    poll_failing_admission(&mut fixture, rejection, |runtime| {
        runtime.players.loading_lease_for_abort(key) == Some(loading_lease)
    })
    .await;
    assert_eq!(
        fixture.runtime.sessions[&key].failure.as_deref(),
        Some(rejection)
    );
    assert!(fixture.runtime.players.replication(binding.actor).is_none());
    assert_eq!(
        store.character_lease(actor).await.unwrap(),
        Some(loading_lease)
    );
    assert_unadopted_lease_drains(fixture, loading_lease, before, rejection).await;
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn failed_decode_without_loaded_runtime_owner_aborts_the_exact_lease() {
    let mut fixture = logged_off_fixture().await;
    let key = fixture.key;
    let actor = fixture.binding.actor.0;
    let store = fixture.runtime.bootstrap.store.clone();
    let before = store.load(actor).await.unwrap().unwrap();

    // Preserve the real durable claim while injecting a failed decode result
    // at the same boundary where the runtime would otherwise receive the player.
    let action = PlayerIoAction::Load(actor);
    let work = fixture.runtime.players.begin_io(key, action).unwrap();
    fixture.runtime.login_owner = Some((key, action));
    fixture.runtime.login_job = Some(Box::pin(async move {
        work.execute().await.with_fixture_decode_failure()
    }));
    while fixture.runtime.login_job.is_some() {
        fixture.runtime.wait_for_lifecycle_io().await.unwrap();
    }
    assert!(fixture.runtime.sessions[&key].loading.is_none());
    assert!(fixture.runtime.players.loaded(key).is_none());
    let loading_lease = store.character_lease(actor).await.unwrap().unwrap();
    assert_eq!(loading_lease.state, OwnershipState::Loading);
    assert_eq!(
        fixture.runtime.players.loading_lease_for_abort(key),
        Some(loading_lease)
    );
    let failure = "fixture decode failure after durable claim";
    assert_eq!(
        fixture.runtime.sessions[&key].failure.as_deref(),
        Some(failure)
    );
    assert_unadopted_lease_drains(fixture, loading_lease, before, failure).await;
}

async fn logged_off_fixture() -> EnteredFixture {
    let mut fixture = Box::pin(fixture()).await;
    let key = fixture.key;
    fixture.client.send_message(
        &fixture.runtime,
        key,
        &bace_wire::opcode::GameMessageOpcode::CharacterLogOff
            .0
            .to_le_bytes(),
    );
    poll_until(&mut fixture.runtime, &mut fixture.client, |runtime, _| {
        runtime.sessions[&key].loading.is_none()
    })
    .await;
    fixture
}

async fn assert_unadopted_lease_drains(
    mut fixture: EnteredFixture,
    loading_lease: CharacterLease,
    before: bace_persistence::StoredAggregate,
    failure: &str,
) {
    let key = fixture.key;
    let actor = fixture.binding.actor.0;
    let store = fixture.runtime.bootstrap.store.clone();
    fixture.runtime.quiesce_now().unwrap();
    poll_failing_admission(&mut fixture, failure, |runtime| {
        !runtime.sessions.contains_key(&key)
    })
    .await;
    let offline = store.character_lease(actor).await.unwrap().unwrap();
    assert_eq!(offline.state, OwnershipState::Offline);
    assert_eq!(offline.epoch, loading_lease.epoch + 1);
    let after = store.load(actor).await.unwrap().unwrap();
    assert_eq!(after.persisted_version, before.persisted_version);
    assert_eq!(after.bytes, before.bytes);
    fixture.shutdown().await;
}

async fn poll_failing_admission(
    fixture: &mut EnteredFixture,
    expected_failure: &str,
    ready: impl Fn(&GameRuntime) -> bool,
) {
    let key = fixture.key;
    tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            let elapsed = fixture.runtime.clock.monotonic.elapsed();
            fixture.runtime.poll(elapsed).unwrap();
            fixture.client.drain(&fixture.runtime);
            for (session, failure) in
                fixture
                    .runtime
                    .sessions
                    .iter()
                    .filter_map(|(session, state)| {
                        state.failure.as_deref().map(|failure| (session, failure))
                    })
            {
                assert_eq!((*session, failure), (key, expected_failure));
            }
            if ready(&fixture.runtime) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("bounded progress for the rejected admission owner");
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn due_drain_capture_does_not_take_the_next_detach_slot() {
    let mut fixture = Box::pin(fixture()).await;
    let key = fixture.key;
    let actor = fixture.binding.actor.0;
    let runtime = &mut fixture.runtime;
    let now = runtime.clock.monotonic.elapsed();
    // The baseline is free, but a capture is due immediately. This also
    // happens when a prior routine acknowledgment arrives after its deadline.
    runtime.online_saves.drain_player(actor, now).unwrap();
    assert!(!runtime.online_saves.player_clean(actor));
    assert!(runtime.online_saves.detach_ready(actor).unwrap());
    runtime.logoff_requested.insert(key);
    runtime.poll(now).unwrap();
    assert!(runtime.logout[&key].request.is_some());
    tokio::time::timeout(
        Duration::from_secs(12),
        poll_until(runtime, &mut fixture.client, |runtime, _| {
            runtime.sessions[&key].loading.is_none()
        }),
    )
    .await
    .unwrap();
    fixture.shutdown().await;
}
