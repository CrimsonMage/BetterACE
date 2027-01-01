use super::*;
use bace_geometry::{Aabb, Vec3};
use bace_motion::Capabilities;
use bace_physics::{Body, SyntheticScene};

fn fixture(locked: bool) -> (World, Doors) {
    let mut world = World::default();
    let cell = CellId(1);
    world
        .register_scene(
            cell,
            SyntheticScene::new(
                0.,
                Aabb::new(Vec3::new(-10., -10., -1.), Vec3::new(10., 10., 3.)).unwrap(),
                vec![],
            )
            .unwrap(),
        )
        .unwrap();
    for (entity, x) in [(EntityId(1), 0.), (EntityId(2), 1.5)] {
        let body = Body::spawn(
            world.scene(cell).unwrap(),
            Vec3::new(x, 0., 0.3),
            0.3,
            Capabilities {
                speed: 0.,
                jump_impulse: 0.,
            },
        )
        .unwrap();
        world
            .insert(bace_entity::Actor {
                id: entity,
                cell,
                body,
            })
            .unwrap();
    }
    let switches = [PreparedDoorSwitch {
        entity: EntityId(2),
        target: EntityId(3),
        cell,
        use_radius: 1.,
        reset_ticks: 10,
        animation: Some(PreparedSwitchAnimation {
            style: 0x003d,
            forward: 3,
            command: 0x0051,
            duration_ticks: 2,
        }),
    }];
    let mut doors = Doors::new(8);
    doors
        .register(
            EntityId(3),
            PreparedDoor {
                collider: DoorCollider {
                    cell,
                    position: Vec3::new(8., 0., 0.3),
                    bounds: Aabb::new(Vec3::new(7.9, -1., 0.), Vec3::new(8.1, 1., 2.)).unwrap(),
                    solid: true,
                },
                style: 0x003d,
                initially_open: false,
                initially_locked: locked,
                lock_code: None,
                reset_interval_ticks: None,
                use_radius: 1.,
                open: PreparedDoorAnimation {
                    duration_ticks: 2,
                    hooks: vec![PreparedDoorHook {
                        offset_ticks: 1,
                        ethereal: true,
                    }],
                },
                close: PreparedDoorAnimation {
                    duration_ticks: 2,
                    hooks: vec![PreparedDoorHook {
                        offset_ticks: 1,
                        ethereal: false,
                    }],
                },
            },
            &mut world,
        )
        .unwrap();
    assert!(doors.preflight_switches(&switches, &std::collections::BTreeSet::from([EntityId(3)])));
    doors.register_switch(switches[0]);
    (world, doors)
}

#[test]
fn switch_opens_remote_unlocked_door_on_the_exact_asset_hook_and_obeys_reset() {
    let (mut world, mut doors) = fixture(false);
    let actor = EntityId(1);
    let switch = EntityId(2);
    let door = EntityId(3);
    assert!(doors.in_use_range(actor, switch, &world, 1.).unwrap());
    assert!(!doors.in_use_range(actor, door, &world, 1.).unwrap());
    assert!(
        matches!(doors.apply_use(actor, switch, &world, 10), Ok(DoorChange::Motion { door: target, open: true, .. }) if target == door)
    );
    assert_eq!(doors.take_event().unwrap().door, door);
    assert_eq!(
        doors.take_event().unwrap().switch_motion.unwrap().sequence,
        1
    );
    assert!(world.door(door).unwrap().solid);
    doors.step(&mut world, 11);
    assert!(!world.door(door).unwrap().solid);
    assert!(doors.take_event().unwrap().physics.unwrap().ethereal);
    doors.step(&mut world, 12);
    assert_eq!(
        doors.apply_use(actor, switch, &world, 19),
        Ok(DoorChange::Unchanged)
    );
    assert!(doors.take_event().is_none());
    assert!(
        matches!(doors.apply_use(actor, switch, &world, 20), Ok(DoorChange::Motion { door: target, open: false, .. }) if target == door)
    );
    doors.step(&mut world, 21);
    assert!(world.door(door).unwrap().solid);
}

#[test]
fn linked_use_honors_the_doors_lock_and_rejects_cyclic_content() {
    let (mut world, mut doors) = fixture(true);
    assert_eq!(
        doors.apply_use(EntityId(1), EntityId(2), &world, 10),
        Ok(DoorChange::Locked { door: EntityId(3) })
    );
    assert!(doors.take_event().unwrap().switch_motion.is_some());
    assert!(doors.take_event().is_none());
    doors.step(&mut world, 11);
    assert!(world.door(EntityId(3)).unwrap().solid);
    let doors = std::collections::BTreeSet::from([EntityId(3)]);
    assert!(!reaches_door(
        EntityId(5),
        &BTreeMap::from([(EntityId(5), EntityId(6)), (EntityId(6), EntityId(5)),]),
        &doors
    ));
}

#[test]
fn switch_use_range_includes_both_radii_and_gdle_tolerance() {
    // The fixture origins are 1.5 m apart. GDLE subtracts the two 0.3 m
    // radii and compares the resulting 0.9 m against range + 0.0002 m.
    let (world, doors) = fixture(false);
    let in_range = |radius| {
        doors
            .in_use_range(EntityId(1), EntityId(2), &world, radius)
            .unwrap()
    };
    assert!(in_range(0.8999));
    assert!(!in_range(0.8997));
}

#[test]
fn scripted_activation_is_block_local_honors_locks_and_reports_only_started_uses() {
    let (mut world, mut doors) = fixture(false);
    let door = EntityId(3);
    assert_eq!(
        doors.scripted_activate(door, CellId(0x10001), 10),
        Err(DoorRejection::MissingDoor)
    );
    assert!(doors.take_event().is_none());
    assert!(matches!(
        doors.scripted_activate(door, CellId(1), 10),
        Ok(DoorChange::Motion { open: true, .. })
    ));
    let event = doors.take_event().unwrap();
    assert_eq!(event.door, door);
    assert!(event.activated);
    assert_eq!(
        doors.scripted_activate(door, CellId(1), 10),
        Ok(DoorChange::Busy)
    );
    assert!(doors.take_event().is_none());
    doors.step(&mut world, 11);
    assert!(!doors.take_event().unwrap().activated);
    assert!(!world.door(door).unwrap().solid);

    let (_, mut locked) = fixture(true);
    assert_eq!(
        locked.scripted_activate(door, CellId(1), 10),
        Ok(DoorChange::Locked { door })
    );
    assert!(locked.take_event().is_none());
}
