use super::*;
use bace_gameplay_api::{GeneratorDestination, GeneratorSpawnIntent};

fn idle_worker() -> SimulationWorker {
    let mut kernel = bace_simulation::Kernel::new(bace_world::World::default(), 16).unwrap();
    kernel.require_prepared_generator_births().unwrap();
    SimulationWorker::spawn_with_output_capacity(kernel, SimulationConfig::default(), 4).unwrap()
}

#[tokio::test]
async fn sqlite_busy_seed_refill_defers_without_advancing_the_durable_range() {
    let (dir, fixture, mut regions) = service_with_capacity(Some(2));
    let url = format!(
        "sqlite://{}",
        dir.path().join("allocation.sqlite3").display()
    );
    let store = SqliteStore::connect_writer(&url, Duration::from_millis(200))
        .await
        .unwrap();
    store.migrate().await.unwrap();
    let sql = sqlx::SqlitePool::connect(&url).await.unwrap();
    let next_id = || {
        sqlx::query_scalar::<_, i64>("SELECT next_id FROM object_ids WHERE kind = 'dynamic'")
            .fetch_one(&sql)
    };
    let first = next_id().await.unwrap();
    let mut service = GeneratorService::start_prepared(store.clone(), fixture.config).unwrap();
    fixture.cold.shutdown().unwrap();
    let worker = idle_worker();
    let saves = spawn_save_worker(NoSave, SaveWorkerConfig::default()).unwrap();

    let lock = sql.begin_with("BEGIN IMMEDIATE").await.unwrap();
    service
        .poll(&worker, &mut regions, &saves.handle)
        .await
        .unwrap();
    assert!(service.failure().is_none());
    assert!(service.id_allocation_retry_at.is_some());
    assert!(service.seed.is_none() && service.spare_ids.is_empty());
    assert!(service.pending_seeds.as_ref().unwrap().is_empty());
    assert_eq!(next_id().await.unwrap(), first);
    lock.rollback().await.unwrap();

    // Exercise the deadline without depending on when the test thread runs.
    service.id_allocation_retry_at = Some(Instant::now() + Duration::from_secs(60));
    service
        .poll(&worker, &mut regions, &saves.handle)
        .await
        .unwrap();
    assert!(service.seed.is_none());
    assert_eq!(next_id().await.unwrap(), first);

    service.id_allocation_retry_at = Some(Instant::now());
    service
        .poll(&worker, &mut regions, &saves.handle)
        .await
        .unwrap();
    let id = EntityId(u32::try_from(first).unwrap());
    assert!(
        matches!(service.seed.as_ref().unwrap().action, GeneratorAction::SupplyId(actual) if actual == id)
    );
    assert_eq!(service.pending_seeds.as_ref().unwrap(), &[id]);
    assert_eq!(next_id().await.unwrap(), first + 2);
    assert!(service.id_allocation_retry_at.is_none());
    assert!(service.failure().is_none());

    let _exit = worker.shutdown_recover().unwrap();
    service.cold.shutdown().unwrap();
    saves.handle.close();
    saves.task.await.unwrap();
    sql.close().await;
    store.close().await;
}

fn stage_nested_request(
    service: &mut GeneratorService<Repository>,
    regions: &Regions,
) -> (GeneratorHostRequest, Arc<materialization::Materialized>) {
    let mut definition = definition::definition();
    definition.identity.content_revision = regions.region.fence.content_generation;
    let profile = &mut definition.profiles[0];
    profile.where_create = 8;
    let request = GeneratorHostRequest {
        intent: GeneratorSpawnIntent {
            key: GeneratorSpawnKey {
                generator: definition.identity,
                profile_id: 0,
                occurrence: 1,
            },
            profile: profile.clone(),
            destination: GeneratorDestination::Contain {
                container: EntityId(1),
            },
            first_spawn: true,
            due_tick: 1,
            random_identity: [5; 16],
            random_key_version: 1,
        },
        entities: vec![EntityId(0x8000_0001)],
        landblock: 0x0101,
        next_slots: Some((0, 0)),
    };
    let raw = Arc::new(
        materialization::materialize(
            &regions.region,
            &request,
            &service.config.treasure_assets,
            &service.config.random,
            false,
        )
        .unwrap(),
    );
    assert_eq!(raw.count(), 2);
    service.accept_request(request.clone()).unwrap();
    let work = service.jobs.get_mut(&request.intent.key).unwrap();
    work.phase = Phase::Ids;
    work.raw = Some(raw.clone());
    (request, raw)
}

#[tokio::test]
async fn contended_child_refill_keeps_the_exact_request_and_cold_roll() {
    let (_dir, mut service, mut regions) = service();
    let worker = idle_worker();
    let saves = spawn_save_worker(NoSave, SaveWorkerConfig::default()).unwrap();
    let (request, materialized) = stage_nested_request(&mut service, &regions);
    let key = request.intent.key;
    service.quiesce();
    *service.store.1.lock().unwrap() = Some(GeneratorIdAllocationError::Contended);
    service
        .poll(&worker, &mut regions, &saves.handle)
        .await
        .unwrap();
    let work = &service.jobs[&key];
    assert_eq!(work.request, request);
    assert!(Arc::ptr_eq(work.raw.as_ref().unwrap(), &materialized));
    assert!(work.ids.is_empty() && work.delivery.is_none());
    assert_eq!(service.blocked().count(), 0);
    assert!(service.has_pending());

    service.id_allocation_retry_at = Some(Instant::now());
    service
        .poll(&worker, &mut regions, &saves.handle)
        .await
        .unwrap();
    let work = &service.jobs[&key];
    assert_eq!(work.request, request);
    assert!(Arc::ptr_eq(work.raw.as_ref().unwrap(), &materialized));
    assert_eq!(*service.store.0.lock().unwrap(), [1]);
    assert!(matches!(&work.delivery.as_ref().unwrap().action,
        GeneratorAction::SupplyRequestIds { key: actual, expected: 1, ids } if *actual == key && ids == &work.ids));
    assert_eq!(work.ids, [EntityId(0x8000_0000)]);

    let _exit = worker.shutdown_recover().unwrap();
    service.cold.shutdown().unwrap();
    saves.handle.close();
    saves.task.await.unwrap();
}

#[tokio::test]
async fn uncertain_seed_and_request_allocations_cannot_be_reissued() {
    let (_dir, mut service, mut regions) = service();
    let (_other_dir, mut keyed, mut keyed_regions) = service_with_capacity(Some(1));
    let worker = idle_worker();
    let saves = spawn_save_worker(NoSave, SaveWorkerConfig::default()).unwrap();
    let (request, materialized) = stage_nested_request(&mut keyed, &keyed_regions);
    let key = request.intent.key;
    keyed.quiesce();

    for owner in [&service, &keyed] {
        *owner.store.1.lock().unwrap() = Some(GeneratorIdAllocationError::CommitUncertain(
            "synthetic ambiguous allocation acknowledgement".into(),
        ));
    }
    service
        .poll(&worker, &mut regions, &saves.handle)
        .await
        .unwrap();
    keyed
        .poll(&worker, &mut keyed_regions, &saves.handle)
        .await
        .unwrap();
    service.retry_lifecycle();
    assert!(keyed.retry(key).is_err());
    service
        .poll(&worker, &mut regions, &saves.handle)
        .await
        .unwrap();
    keyed
        .poll(&worker, &mut keyed_regions, &saves.handle)
        .await
        .unwrap();

    assert!(service.failure().is_some());
    assert!(service.seed.is_none() && service.spare_ids.is_empty());
    assert!(service.store.0.lock().unwrap().is_empty());
    assert_eq!(keyed.blocked().next().unwrap().0, key);
    assert!(keyed.store.0.lock().unwrap().is_empty());
    let work = &keyed.jobs[&key];
    assert_eq!(work.request, request);
    assert!(Arc::ptr_eq(work.raw.as_ref().unwrap(), &materialized));
    assert!(work.ids.is_empty() && work.delivery.is_none());

    let _exit = worker.shutdown_recover().unwrap();
    service.cold.shutdown().unwrap();
    keyed.cold.shutdown().unwrap();
    saves.handle.close();
    saves.task.await.unwrap();
}
