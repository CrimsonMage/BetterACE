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

#[tokio::test]
async fn missing_factory_consumes_one_slot_and_leaves_the_seed_for_its_sibling() {
    // ACE 47edade3 GeneratorProfile.ProcessQueue and Spawn, lines 197–256.
    let (_dir, mut service, mut regions) = service_with_capacity(Some(1));
    Arc::get_mut(&mut regions.region)
        .unwrap()
        .content
        .missing_generator_templates
        .insert(39896);
    let mut def = definition::definition();
    def.initial_count = 2;
    def.maximum_count = 2;
    def.profiles[0].weenie_class_id = 39896;
    def.profiles.push(definition::profile(1));
    let worker = SimulationWorker::spawn_with_output_capacity(
        kernel_with_profiles(service.config.random.clone(), def),
        SimulationConfig::default(),
        4,
    )
    .unwrap();
    let saves = spawn_save_worker(NoSave, SaveWorkerConfig::default()).unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(12);
    let mut observed = Vec::new();
    loop {
        assert!(
            tokio::time::Instant::now() < deadline,
            "generator stalled {observed:?}"
        );
        service
            .poll(&worker, &mut regions, &saves.handle)
            .await
            .unwrap();
        while let Ok(outcome) = worker.generator_outcomes().try_recv() {
            assert!(service.accept_generator_outcome(outcome).is_ok());
        }
        assert!(service.failure().is_none(), "{:?}", service.failure());
        assert_eq!(service.blocked().collect::<Vec<_>>(), vec![]);
        if let Some((key, work)) = service.jobs.first_key_value() {
            let attempt = (key.profile_id, work.request.entities[0]);
            if observed.last() != Some(&attempt) {
                observed.push(attempt);
            }
        }
        if !regions.batches.is_empty() && service.jobs.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    let root = EntityId(0x80000000);
    assert_eq!(observed, [(0, root), (1, root)]);
    assert_eq!(regions.batches.len(), 1);
    assert_eq!(regions.batches[0].ids().count(), 2);
    let exit = worker.shutdown_recover().unwrap();
    assert!(exit.kernel.inventory_item(root).is_some());
    service.cold.shutdown().unwrap();
    saves.handle.close();
    saves.task.await.unwrap();
}
