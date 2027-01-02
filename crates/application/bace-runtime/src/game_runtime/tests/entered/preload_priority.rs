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
