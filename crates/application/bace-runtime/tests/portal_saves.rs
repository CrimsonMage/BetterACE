use bace_content::{Property, SecondaryAttribute, WeenieV1};
use bace_entity::{EntityVital, VitalMutation};
use bace_persistence::{CharacterLease, OwnershipState};
use bace_runtime::portal_saves::{PortalSavePlayer, freeze_portal_service};
use bace_simulation::{PortalServiceEffect, PortalServiceOrigin, PortalServiceTicket};
use bace_storage_codec::{EntitySaveV1, PlayerSaveV1, PlayerSaveV6};
use bace_types::{CellId, EntityId};
const ACTOR: EntityId = EntityId(0x50000001);
fn saved() -> PlayerSaveV6 {
    let mut state = WeenieV1 {
        schema_version: 1,
        weenie_id: 1,
        class_name: "portal_fixture".into(),
        weenie_type: 10,
        last_modified: None,
        properties: Default::default(),
    };
    state.properties.secondary_attributes = vec![Property {
        id: 5,
        value: SecondaryAttribute {
            init_level: 100,
            level_from_cp: 0,
            cp_spent: 0,
            current_level: 100,
        },
    }];
    PlayerSaveV6::migrate_v1(PlayerSaveV1 {
        entity: EntitySaveV1 {
            object_id: ACTOR.0,
            template_revision: 1,
            mutation_revision: 7,
            state,
        },
        account_id: 1,
        name: "Portal Fixture".into(),
        metadata: Default::default(),
        quests: vec![],
    })
    .unwrap()
}
fn ticket() -> PortalServiceTicket {
    PortalServiceTicket {
        origin: PortalServiceOrigin::Spell,
        operation: 11,
        cast: 12,
        actor: ACTOR,
        cast_actor: ACTOR,
        before_revision: 7,
        after_revision: 8,
        participants: vec![(ACTOR, 7, 8)],
        mana: Some(VitalMutation {
            actor: ACTOR,
            vital: EntityVital::Mana,
            before: 100,
            after: 70,
        }),
        effect: PortalServiceEffect::Teleport(vec![bace_world::WorldTeleport {
            actor: ACTOR,
            expected_epoch: 0,
            destination: CellId(0x12340001),
            position: bace_geometry::Vec3::new(12., 15., 8.),
            heading: 1.,
        }]),
    }
}
fn input(saved: &PlayerSaveV6) -> PortalSavePlayer<'_> {
    PortalSavePlayer {
        saved,
        version: 5,
        lease: CharacterLease {
            character_id: saved.player.entity.object_id,
            epoch: 3,
            state: OwnershipState::Online,
        },
    }
}
#[test]
fn portal_destination_and_mana_share_one_recoverable_checkpoint() {
    let saved = saved();
    let ticket = ticket();
    let result = freeze_portal_service(4, &ticket, &[input(&saved)]).unwrap();
    assert_eq!(result.operation.operation_id, "portal:4:11");
    let restored = PlayerSaveV6::decode(&result.operation.snapshots[0].bytes).unwrap();
    assert_eq!(restored.player.entity.mutation_revision, 8);
    assert_eq!(
        restored.player.entity.state.properties.secondary_attributes[0]
            .value
            .current_level,
        70
    );
    let position = &restored.player.entity.state.properties.positions[0].value;
    assert_eq!(position.obj_cell_id, 0x12340001);
    assert_eq!(position.position_z, 8.);
    assert_eq!(result.receipt.revisions, vec![(ACTOR, 8)]);
    assert_eq!(saved.player.entity.mutation_revision, 7);
    assert!(saved.player.entity.state.properties.positions.is_empty());
}
#[test]
fn stale_or_incomplete_portal_tickets_cannot_freeze_partial_success() {
    let saved = saved();
    let mut t = ticket();
    t.mana.as_mut().unwrap().before = 99;
    assert!(freeze_portal_service(4, &t, &[input(&saved)]).is_err());
    t = ticket();
    t.participants.push((ACTOR, 7, 8));
    assert!(freeze_portal_service(4, &t, &[input(&saved)]).is_err());
    t = ticket();
    t.after_revision = 9;
    assert!(freeze_portal_service(4, &t, &[input(&saved)]).is_err());
    t = ticket();
    t.origin = PortalServiceOrigin::Binding;
    assert!(freeze_portal_service(4, &t, &[input(&saved)]).is_err());
    t = ticket();
    if let PortalServiceEffect::Teleport(targets) = &mut t.effect {
        targets.push(targets[0]);
    }
    assert!(freeze_portal_service(4, &t, &[input(&saved)]).is_err());
}
#[test]
fn resource_free_world_source_checkpoints_only_actual_player_participants() {
    let saved = saved();
    let mut t = ticket();
    t.cast_actor = EntityId(0x70000001);
    t.mana = None;
    let result = freeze_portal_service(4, &t, &[input(&saved)]).unwrap();
    assert_eq!(result.operation.snapshots.len(), 1);
    assert_eq!(result.operation.snapshots[0].object_id, ACTOR.0);
    let restored = PlayerSaveV6::decode(&result.operation.snapshots[0].bytes).unwrap();
    assert_eq!(
        restored.player.entity.state.properties.secondary_attributes[0]
            .value
            .current_level,
        100
    );
    assert_eq!(
        restored.player.entity.state.properties.positions[0]
            .value
            .obj_cell_id,
        0x12340001
    );
    t.cast_actor = ACTOR;
    assert!(
        freeze_portal_service(4, &t, &[input(&saved)]).is_err(),
        "player source cannot omit its resource ownership"
    );
}

#[test]
fn sentinel_return_point_survives_restart_until_the_return_receipt() {
    // ACE PositionType.TeleportedCharacter (27) is independent of Sanctuary
    // and LastPortal. Set and consume it with the respective placement rows.
    use bace_gameplay_api::{ActionContext, SessionId};
    use bace_interactions::PortalPosition;
    use bace_types::AccountId;
    let prior = PortalPosition {
        cell: 0x860201ad,
        origin: [12.3199, -28.482, 0.005],
        rotation: [1., 0., 0., 0.],
    };
    let issuer = ActionContext {
        account: AccountId(1),
        actor: ACTOR,
        session: SessionId(3),
        sequence: 4,
    };
    let mut t = ticket();
    t.cast = 0;
    t.mana.as_mut().unwrap().after = 100;
    let target = EntityId(ACTOR.0 + 1);
    t.participants.push((target, 7, 8));
    if let PortalServiceEffect::Teleport(targets) = &mut t.effect {
        targets[0].actor = target;
    }
    t.origin = PortalServiceOrigin::StaffMove {
        issuer,
        target,
        saved: Some(prior),
    };
    let staff = saved();
    let mut original = saved();
    original.player.entity.object_id = target.0;
    original.player.account_id = 2;
    original.player.name = "Visitor".into();
    let moved = freeze_portal_service(4, &t, &[input(&staff), input(&original)]).unwrap();
    let unchanged = PlayerSaveV6::decode(&moved.operation.snapshots[0].bytes).unwrap();
    assert_eq!(unchanged.player.entity.state, staff.player.entity.state);
    let moved = PlayerSaveV6::decode(&moved.operation.snapshots[1].bytes).unwrap();
    let links = |p: &PlayerSaveV6| {
        bace_runtime::portal_preparation::prepare_portal_links(
            &p.player.entity.state,
            p.player.entity.mutation_revision,
        )
        .unwrap()
    };
    assert_eq!(links(&moved).position(27), Some(prior));
    assert!(links(&moved).position(9).is_none());
    assert!(links(&original).position(27).is_none());
    t.origin = PortalServiceOrigin::StaffMove {
        issuer,
        target,
        saved: None,
    };
    assert!(freeze_portal_service(4, &t, &[input(&staff), input(&original)]).is_err());
    t.operation += 1;
    t.before_revision = 8;
    t.after_revision = 9;
    t.participants = vec![(ACTOR, 8, 9), (target, 8, 9)];
    if let PortalServiceEffect::Teleport(targets) = &mut t.effect {
        targets[0].destination = CellId(prior.cell);
        targets[0].position = bace_geometry::Vec3::new(12.3199, -28.482, 0.010);
        targets[0].heading = 0.;
    }
    let returned = freeze_portal_service(4, &t, &[input(&unchanged), input(&moved)]).unwrap();
    let returned = PlayerSaveV6::decode(&returned.operation.snapshots[1].bytes).unwrap();
    assert!(links(&returned).position(27).is_none());
    assert_eq!(
        returned
            .player
            .entity
            .state
            .properties
            .positions
            .iter()
            .find(|p| p.id == 1)
            .unwrap()
            .value
            .obj_cell_id,
        prior.cell
    );
}

#[test]
fn only_an_authored_academy_exit_clears_recalls_disabled_in_the_teleport_checkpoint() {
    use bace_runtime::portal_preparation::prepare_portal_template;
    let mut player = saved();
    player.player.entity.state.properties.bools.push(Property {
        id: 107,
        value: true,
    });
    let mut exit = player.player.entity.state.clone();
    exit.weenie_type = 7;
    exit.weenie_id = 29338;
    let mut ticket = ticket();
    ticket.cast = 0;
    // Player traversal keeps its mana ownership even at zero cost.
    let mana = ticket.mana.as_mut().unwrap();
    mana.after = mana.before;
    // ACE-World v0.9.295 WCIDs 29337–29340. Portal category 4,
    // SetBoolStat 69, PropertyBool.RecallsDisabled 107, amount zero.
    for (category, probability, amount, delay, should_clear) in [
        (4, 1., 0, 0., true),
        (4, 0.5, 0, 0., false),
        (4, 1., 1, 0., false),
        (4, 1., 0, 0.25, false),
        (22, 1., 0, 0., false),
    ] {
        exit.properties.emotes = vec![bace_content::Emote {
            category,
            probability,
            actions: vec![bace_content::EmoteAction {
                r#type: 69,
                stat: Some(107),
                amount: Some(amount),
                delay,
                ..Default::default()
            }],
            ..Default::default()
        }];
        let prepared = prepare_portal_template(&exit).unwrap();
        assert_eq!(prepared.clears_recall_restriction, should_clear);
        ticket.origin = PortalServiceOrigin::Traversal {
            last_portal: None,
            explicit_use: false,
            clears_recall_restriction: prepared.clears_recall_restriction,
        };
        let result = freeze_portal_service(4, &ticket, &[input(&player)]).unwrap();
        let restored = PlayerSaveV6::decode(&result.operation.snapshots[0].bytes).unwrap();
        let props = &restored.player.entity.state.properties;
        assert_eq!(props.secondary_attributes[0].value.current_level, 100);
        assert_eq!(
            props.bools.iter().any(|p| p.id == 107 && p.value),
            !should_clear
        );
        assert!(
            props
                .positions
                .iter()
                .any(|p| p.id == 1 && p.value.obj_cell_id == 0x12340001)
        );
    }
}
