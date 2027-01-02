use super::*;

#[tokio::test]
#[ignore = "requires approved retail DATs and accepted world pack"]
async fn demanded_academy_entry_and_permanent_preload_admit_approved_geometry() {
    let mut fixture = Box::pin(fixture_with_region_preload(
        Vec::new(),
        0,
        false,
        false,
        false,
        None,
        None,
        4,
        Some(0xe74e),
        None,
    ))
    .await;
    assert!(fixture.runtime.players.entered(fixture.binding.actor));
    poll_until(&mut fixture.runtime, &mut fixture.client, |runtime, _| {
        runtime.world.as_ref().is_some_and(|world| {
            world.regions.prepared_region(0x8602).is_some()
                && world.regions.prepared_region(0xe74e).is_some()
        })
    })
    .await;
    let world = fixture.runtime.world.as_ref().unwrap();
    let academy = world.regions.prepared_region(0x8602).unwrap();
    let hebian_to = world.regions.prepared_region(0xe74e).unwrap();
    assert!(academy.geometry.cell_ids().any(|id| id == 0x8602_01b0));
    assert!(hebian_to.geometry.cell_ids().any(|id| id == 0xe74e_0001));
    assert!(hebian_to.geometry.cell_ids().count() >= 64);
    // Patches v0.9.295, WCID 70820, rows 150321–150336. RecoveryReady
    // releases the Viridian Stopgap's OnGeneration event rotation. Shutting
    // down before that receipt misses the 900-second StopEvent/Goto wait.
    poll_until(&mut fixture.runtime, &mut fixture.client, |runtime, _| {
        runtime.npc_template_ready(0xe74e, 70820)
    })
    .await;
    fixture.shutdown().await;
}

#[tokio::test]
#[ignore = "requires approved retail DATs and accepted world pack"]
async fn holiday_preload_drains_before_the_delayed_raid() {
    // Patches v0.9.295, WCID 80018. January 1, 2027 at 20:00 Eastern
    // is inside the holiday generator window [1796360460, 1798865940].
    // The regular fixture clock is January 15, outside this window.
    let mut fixture = Box::pin(fixture_with_starting_weapon(
        vec![],
        0,
        false,
        false,
        None,
        None,
        None,
        4,
        Some(FixturePreload {
            landblock: 0xe74e,
            unix_millis: 1_798_851_600_000,
        }),
        None,
    ))
    .await;
    // WCID 73224, rows 151732–151741. Ensure the Generation source
    // is active before draining the two regions.
    poll_until(&mut fixture.runtime, &mut fixture.client, |runtime, _| {
        runtime.npc_template_ready(0xe74e, 73224)
    })
    .await;
    // The timer follows an initial five-second Motion and two StopEvent
    // rows. Keep polling the runtime through that lead-in before shutdown.
    let start = std::time::Instant::now();
    poll_until(&mut fixture.runtime, &mut fixture.client, |_, _| {
        start.elapsed() >= Duration::from_secs(13)
    })
    .await;
    fixture.shutdown().await;
}
