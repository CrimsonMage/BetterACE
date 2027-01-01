use super::*;

fn publish(service: &mut VisibilityService, open: Option<bool>, ethereal: Option<bool>) {
    service
        .publish_door(bace_simulation::DoorEvent {
            activated: false,
            door: EntityId(7),
            style: 0x3d,
            motion: open.map(|open| bace_interactions::DoorMotion {
                open,
                generation: 1,
                server_control: 1,
                animation_sequence: 1,
                autonomous: false,
            }),
            physics: ethereal.map(|ethereal| bace_interactions::DoorPhysics {
                ethereal,
                retry_solidity: false,
            }),
            switch_motion: None,
            locked: None,
        })
        .unwrap();
}

#[test]
fn retained_door_receives_only_missed_channels_in_original_order_and_sequence() {
    let mut service = VisibilityService::new(limits()).unwrap();
    service
        .register_object(1, 1, 0, description(7), vec![])
        .unwrap();
    for n in [1, 2] {
        service.bind(key(n), binding(u32::from(n))).unwrap();
        stage(&mut service, key(n), 1, &[7], 1.);
        acknowledge(&mut service, key(n));
    }
    stage(&mut service, key(2), 2, &[], 1.);
    assert!(acknowledge(&mut service, key(2)).is_empty());
    publish(&mut service, Some(true), None);
    publish(&mut service, None, Some(true));
    stage(&mut service, key(1), 3, &[7], 1.);
    let opened = acknowledge(&mut service, key(1));
    assert_eq!(opened.len(), 2);
    // GameMessageUpdateMotion F74C, outer NonCombat and interpreted On.
    // Compare the layout against the independent retail vectors in ACE #4619.
    assert_eq!(&opened[0][..8], &[0x4c, 0xf7, 0, 0, 7, 0, 0, 0]);
    assert_eq!(&opened[0][16..], &[0, 0, 0x3d, 0, 2, 0, 0, 0, 11, 0, 0, 0]);
    assert_eq!(
        &opened[1][..12],
        &[0x4b, 0xf7, 0, 0, 7, 0, 0, 0, 4, 0, 0, 0]
    );
    // A held door closes visually before the solidity retry succeeds.
    publish(&mut service, Some(false), None);
    stage(&mut service, key(1), 4, &[7], 1.);
    let closed = acknowledge(&mut service, key(1));
    assert_eq!(closed.len(), 1);
    assert_eq!(closed[0][24], 12);
    stage(&mut service, key(2), 5, &[7], 1.);
    assert_eq!(
        acknowledge(&mut service, key(2)),
        vec![opened[1].clone(), closed[0].clone()]
    );
    stage(&mut service, key(2), 6, &[7], 1.);
    assert!(acknowledge(&mut service, key(2)).is_empty());
    publish(&mut service, None, Some(false));
    stage(&mut service, key(2), 7, &[7], 1.);
    let solid = acknowledge(&mut service, key(2));
    assert_eq!(solid.len(), 1);
    assert_eq!(&solid[0][..12], &[0x4b, 0xf7, 0, 0, 7, 0, 0, 0, 0, 0, 0, 0]);
    stage(&mut service, key(2), 8, &[], 1.);
    acknowledge(&mut service, key(2));
    stage(&mut service, key(2), 758, &[7], 1.);
    let expired = acknowledge(&mut service, key(2));
    assert_eq!(expired.len(), 2);
    assert_eq!(&expired[1][..4], &[0x45, 0xf7, 0, 0]);
}
