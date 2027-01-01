#[allow(dead_code, unused_imports)]
#[path = "magic_common/mod.rs"]
mod common;
#[path = "staff/fellowbuff.rs"]
mod fellowbuff;
#[path = "staff/regen.rs"]
mod regen;
#[path = "staff/teleports.rs"]
mod teleports;
use bace_gameplay_api::staff::{
    MapTeleportRequest, PreparedMapTeleport, StaffDestination, StaffError, StaffEvent,
    StaffPrivileges, StaffRegistration,
};
use common::*;
fn registration(admin: bool) -> StaffRegistration {
    StaffRegistration {
        binding: CharacterBinding {
            session: SessionId(7),
            account: AccountId(1),
            actor: EntityId(1),
        },
        privileges: StaffPrivileges {
            account_access: if admin { 5 } else { 2 },
            admin,
            sentinel: !admin,
            ..Default::default()
        },
    }
}
fn request() -> MapTeleportRequest {
    MapTeleportRequest {
        cell: 1,
        origin: [2., 0., 9000.],
        rotation: [1., 0., 0., 0.],
    }
}
fn prepared(k: &Kernel) -> PreparedMapTeleport {
    PreparedMapTeleport {
        requested_cell: 1,
        requested_xy: [2., 0.],
        destination: StaffDestination {
            cell: 1,
            origin: [2., 0., 0.5],
            rotation: [1., 0., 0., 0.],
        },
        entirely_water: false,
        expected_epoch: k.world().actor_state(EntityId(1)).unwrap().1.epoch(),
    }
}
#[test]
fn map_privilege_water_and_prepared_destination() {
    let mut k = kernel(8);
    k.register_staff(registration(false)).unwrap();
    assert_eq!(
        k.staff_map_teleport(context(1), request(), prepared(&k)),
        Err(StaffError::NotAuthorized)
    );
    k.refresh_staff(registration(true)).unwrap();
    let mut water = prepared(&k);
    water.entirely_water = true;
    assert_eq!(
        k.staff_map_teleport(context(1), request(), water),
        Err(StaffError::Water)
    );
    let old = k.world().actor_state(EntityId(1)).unwrap().1;
    k.staff_map_teleport(context(1), request(), prepared(&k))
        .unwrap();
    let after = k.world().actor_state(EntityId(1)).unwrap().1;
    assert_eq!(after.position(), Vec3::new(2., 0., 0.5));
    assert_ne!(after.epoch(), old.epoch());
    assert!(matches!(
        k.peek_staff_event(),
        Some(StaffEvent::Teleported { .. })
    ));
    assert_eq!(
        k.staff_map_teleport(context(1), request(), prepared(&k)),
        Err(StaffError::Stale)
    );
}
#[test]
fn heal_is_authorized_player_only_and_retains_output() {
    let mut k = kernel(8);
    k.register_staff(registration(true)).unwrap();
    k.staff_heal(context(1), EntityId(2), Some("Drudge"), false)
        .unwrap();
    assert!(matches!(
        k.take_staff_event(),
        Some(StaffEvent::Inspection { target: EntityId(2), lines, .. })
            if lines == ["You cannot heal Drudge because it is not a player."]
    ));
    k.staff_heal(context(2), EntityId(999), None, false)
        .unwrap();
    assert!(matches!(
        k.take_staff_event(),
        Some(StaffEvent::Inspection { target: EntityId(999), lines, .. })
            if lines == ["Unable to locate what you have selected."]
    ));
    k.staff_heal(context(3), EntityId(1), None, false).unwrap();
    assert_eq!(
        k.world()
            .vital(EntityId(1), EntityVital::Health)
            .unwrap()
            .current,
        100
    );
    assert!(matches!(
        k.peek_staff_event(),
        Some(StaffEvent::Healed {
            target: EntityId(1),
            ..
        })
    ));
    assert!(k.take_staff_event().is_some());
    assert!(k.take_staff_event().is_none());
}

#[test]
fn barber_authorization_rechecks_current_role_and_action_sequence() {
    use bace_gameplay_api::staff::{StaffAction, StaffCommand};
    let mut k = kernel(8);
    k.register_staff(registration(false)).unwrap();
    let command = StaffCommand {
        token: 20,
        action: StaffAction::Barber {
            context: context(1),
            sudo: false,
        },
    };
    k.apply_staff_command(command.clone()).unwrap();
    assert!(matches!(
        k.take_staff_event(),
        Some(StaffEvent::Outcome {
            token: 20,
            result: Err(StaffError::NotAuthorized),
            ..
        })
    ));
    let mut dev = registration(false);
    dev.privileges = StaffPrivileges {
        account_access: 4,
        developer: true,
        ..Default::default()
    };
    k.refresh_staff(dev).unwrap();
    k.apply_staff_command(command.clone()).unwrap();
    assert!(matches!(
        k.take_staff_event(),
        Some(StaffEvent::Outcome {
            token: 20,
            result: Ok(()),
            ..
        })
    ));
    k.apply_staff_command(command).unwrap();
    assert!(matches!(
        k.take_staff_event(),
        Some(StaffEvent::Outcome {
            token: 20,
            result: Err(StaffError::Stale),
            ..
        })
    ));
}

#[test]
fn developer_fellow_dist_reports_self_and_members_in_join_order() {
    use bace_gameplay_api::staff::StaffInspection::FellowshipDistance;
    let mut k = teleports::pair();
    k.refresh_staff(registration(true)).unwrap();
    let actor = EntityId(1);
    let inspect = |k: &mut Kernel, sequence| {
        k.staff_inspect(context(sequence), actor, FellowshipDistance, false)
            .unwrap();
        let Some(StaffEvent::Inspection {
            context: seen,
            lines,
            ..
        }) = k.take_staff_event()
        else {
            panic!("missing @fellow-dist reply")
        };
        assert_eq!(seen, context(sequence));
        lines
    };
    // ACE 47edade3 DeveloperCommands.HandleFellowDist includes the issuer.
    assert_eq!(
        inspect(&mut k, 1),
        ["You must be in a fellowship to use this command."]
    );
    let mut group = bace_fellowship::Fellowship::new(1, "Travelers".into(), actor, false).unwrap();
    group.join(EntityId(2)).unwrap();
    k.register_fellowship(group).unwrap();
    assert_eq!(
        inspect(&mut k, 2),
        [
            "Sentinel | 2d: 0 | 3d: 0 | Scalar: 1",
            "Visitor | 2d: 5 | 3d: 5 | Scalar: 1",
        ]
    );
    assert_eq!(
        k.staff_inspect(context(3), EntityId(2), FellowshipDistance, false),
        Err(StaffError::Invalid)
    );
}
