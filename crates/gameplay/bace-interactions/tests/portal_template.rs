use bace_interactions::*;
#[test]
fn referenced_definition_needs_no_world_identity_and_instantiation_requires_real_identity_and_pose()
{
    let position = PortalPosition {
        cell: 0x12340001,
        origin: [1., 2., 3.],
        rotation: [1., 0., 0., 0.],
    };
    let definition = PortalTemplate {
        template: 900,
        original_template: None,
        kind: PortalKind::Portal,
        destination: Some(position),
        minimum_level: 5,
        maximum_level: 100,
        restrictions: 1,
        no_tie: false,
        ignore_pk_timer: false,
        clears_recall_restriction: false,
        account_requirement: 0,
        advocate_only: false,
        quest_restriction: None,
        use_radius: -0.1,
    };
    definition.validate().unwrap();
    assert!(definition.instantiate(0, position).is_err());
    let mut invalid = position;
    invalid.cell = 0;
    assert!(definition.instantiate(42, invalid).is_err());
    let anchor = definition.instantiate(42, position).unwrap();
    assert_eq!(anchor.entity, 42);
    assert_eq!(anchor.definition(), definition);
    let access = PortalAccess {
        level: 4,
        pk_status: 2,
        pk_recent: false,
        olthoi: false,
        vitae: false,
        account_15_days: true,
        entitlement: 0,
        advocate: false,
        quest_allowed: true,
        teleporting: false,
        recently_teleported: false,
        ignore_restrictions: false,
        enforce_maximum_level: true,
    };
    assert_eq!(definition.check(access), Err(PortalError::TooLow));
    assert_eq!(anchor.check(access), definition.check(access));
}

#[test]
fn authored_access_conditions_follow_pinned_ace_order() {
    let mut portal = PortalTemplate {
        template: 77,
        original_template: None,
        kind: PortalKind::Portal,
        destination: Some(PortalPosition {
            cell: 0x12340001,
            origin: [1., 2., 3.],
            rotation: [1., 0., 0., 0.],
        }),
        minimum_level: 5,
        maximum_level: 100,
        restrictions: 0x39f,
        no_tie: false,
        ignore_pk_timer: false,
        clears_recall_restriction: false,
        account_requirement: 1,
        advocate_only: true,
        quest_restriction: Some("test_flag".into()),
        use_radius: -0.1,
    };
    let mut access = PortalAccess {
        level: 1,
        pk_status: 4,
        pk_recent: true,
        olthoi: true,
        vitae: true,
        account_15_days: false,
        entitlement: 0,
        advocate: false,
        quest_allowed: false,
        teleporting: false,
        recently_teleported: true,
        ignore_restrictions: false,
        enforce_maximum_level: true,
    };
    assert_eq!(portal.check(access), Err(PortalError::RecentTeleport));
    access.recently_teleported = false;
    assert_eq!(portal.check(access), Err(PortalError::PkRecent));
    portal.ignore_pk_timer = true;
    assert_eq!(portal.check(access), Err(PortalError::TooLow));
    access.level = 101;
    assert_eq!(portal.check(access), Err(PortalError::TooHigh));
    access.enforce_maximum_level = false;
    assert_eq!(portal.check(access), Err(PortalError::PkRestricted));
    access.pk_status = 64;
    assert_eq!(portal.check(access), Err(PortalError::PkLiteRestricted));
    access.pk_status = 2;
    assert_eq!(portal.check(access), Err(PortalError::NonPkRestricted));
    portal.restrictions &= !8;
    assert_eq!(portal.check(access), Err(PortalError::OlthoiRestricted));
    access.olthoi = false;
    assert_eq!(portal.check(access), Err(PortalError::Vitae));
    access.vitae = false;
    assert_eq!(portal.check(access), Err(PortalError::NewAccount));
    access.account_15_days = true;
    assert_eq!(portal.check(access), Err(PortalError::Entitlement));
    access.entitlement = 1;
    assert_eq!(portal.check(access), Err(PortalError::Advocate));
    access.advocate = true;
    assert_eq!(portal.check(access), Err(PortalError::Quest));
    access.ignore_restrictions = true;
    assert_eq!(portal.check(access), Ok(()));
}
