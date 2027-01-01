use super::*;

#[tokio::test]
async fn idle_production_seed_budget_stops_at_one_seed_per_job() {
    let (_dir, mut service, _regions) = service_with_capacity(Some(64));
    let mut kernel = bace_simulation::Kernel::new(bace_world::World::default(), 4096).unwrap();
    kernel.require_prepared_generator_births().unwrap();
    let worker =
        SimulationWorker::spawn_with_output_capacity(kernel, SimulationConfig::default(), 4)
            .unwrap();
    tokio::time::timeout(Duration::from_secs(15), async {
        for _ in 0..64 {
            service.seed_ids(&worker).await.unwrap();
            while service.seed.is_some() {
                if let Ok(outcome) = worker.generator_outcomes().try_recv() {
                    assert!(service.accept_generator_outcome(outcome).is_ok());
                }
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        }
    })
    .await
    .unwrap();
    for _ in 0..4096 {
        service.seed_ids(&worker).await.unwrap();
        assert!(service.seed.is_none());
    }
    assert_eq!(*service.store.0.lock().unwrap(), [8; 8]);
    assert!(service.spare_ids.is_empty());
    let _exit = worker.shutdown_recover().unwrap();
    service.cold.shutdown().unwrap();
}

#[tokio::test]
async fn prepared_birth_request_replenishes_one_credit_even_before_seed_receipt() {
    let (_dir, mut service, mut regions) = service_with_capacity(Some(1));
    let worker = SimulationWorker::spawn_with_output_capacity(
        kernel_with_count(service.config.random.clone(), 3),
        SimulationConfig::default(),
        4,
    )
    .unwrap();
    let saves = spawn_save_worker(NoSave, SaveWorkerConfig::default()).unwrap();
    service.seed_ids(&worker).await.unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    let first = loop {
        if let Ok(request) = worker.generator_requests().try_recv() {
            break request;
        }
        assert!(tokio::time::Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(2)).await;
    };
    assert_eq!(first.entities, [EntityId(0x8000_0000)]);
    service.accept_request(first).unwrap();
    assert!(service.pending_seeds.as_ref().unwrap().is_empty());
    assert!(service.seed.is_some());
    loop {
        assert!(tokio::time::Instant::now() < deadline, "births stalled");
        service
            .poll(&worker, &mut regions, &saves.handle)
            .await
            .unwrap();
        while let Ok(outcome) = worker.generator_outcomes().try_recv() {
            assert!(service.accept_generator_outcome(outcome).is_ok());
        }
        assert!(service.failure().is_none(), "{:?}", service.failure());
        assert!(service.pending_seeds.as_ref().unwrap().len() <= 1);
        if regions.batches.len() == 3 && service.jobs.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    let ids: std::collections::BTreeSet<_> = regions
        .batches
        .iter()
        .flat_map(|batch| batch.ids())
        .collect();
    assert_eq!(ids.len(), 6);
    let _exit = worker.shutdown_recover().unwrap();
    service.cold.shutdown().unwrap();
    saves.handle.close();
    saves.task.await.unwrap();
}
