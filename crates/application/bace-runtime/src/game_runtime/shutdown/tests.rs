use super::*;
#[tokio::test]
async fn admitted_owner_survives_rejected_shutdown_and_releases_only_after_idle_drain() {
    let (_cluster, _directory, runtime) = Box::pin(
        crate::game_runtime::tests::fixture::fixture_with_limits(GameRuntimeLimits::for_host(250)),
    )
    .await;
    assert_eq!(runtime.limits.loading, 16);
    let store = runtime.bootstrap.store.clone();
    let epoch = runtime.bootstrap.world_owner.epoch();
    let mut runtime = match runtime.into_shutdown() {
        Err((_, runtime)) => runtime,
        Ok(_) => panic!("live runtime cannot manufacture a drain proof"),
    };
    assert_eq!(runtime.bootstrap.world_owner.epoch(), epoch);
    assert!(store.acquire_world_owner().await.is_err());
    runtime.quiesce_now().unwrap();
    for _ in 0..1000 {
        runtime.poll_now().unwrap();
        if !runtime.requires_drain() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(!runtime.requires_drain(), "{:?}", runtime.status());
    let mut shutdown = runtime
        .into_shutdown()
        .unwrap_or_else(|(error, _)| panic!("{error}"));
    assert!(!shutdown.complete());
    assert!(store.acquire_world_owner().await.is_err());
    for _ in 0..1000 {
        if shutdown.poll().unwrap() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(shutdown.complete(), "{:?}", shutdown.failure());
    let new_owner = store.acquire_world_owner().await.unwrap();
    assert!(new_owner.epoch() > epoch);
    new_owner.close().await.unwrap();
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn idle_region_holds_shutdown_until_its_exact_unload_notice() {
    use crate::game_runtime::tests::entered::{fixture, poll_until};

    let mut fixture = Box::pin(fixture()).await;
    poll_until(&mut fixture.runtime, &mut fixture.client, |runtime, _| {
        runtime.world.as_ref().is_some_and(|world| {
            !world.regions.has_pending() && world.regions.prepared_region(0x8602).is_some()
        })
    })
    .await;
    let regions = &mut fixture.runtime.world.as_mut().unwrap().regions;
    regions.begin_drain();
    assert!(
        regions.has_pending(),
        "the quiet Academy epoch still owns its unload notice"
    );
    fixture.shutdown().await;
}
