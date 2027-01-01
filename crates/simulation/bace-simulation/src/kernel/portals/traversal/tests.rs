use super::*;
use bace_character::{CharacterProgression, ProgressionTables, RankTable};
use bace_entity::{Actor, Combatant, CombatantProfile, VitalPool};
use bace_gameplay_api::{SessionId, SkillAdvancement};
use bace_interactions::{PortalKind, PortalTemplate};
use bace_motion::{Capabilities, MotionIntent};
use bace_physics::{
    Body, CollisionFace, CollisionPlane, CollisionShape, CollisionSphere, GdlePolygon,
    GeometryCell, GeometryRegion, GeometrySpawn,
};
use bace_types::AccountId;
use bace_world::World;

fn fixture(start: f32) -> (Kernel, CharacterBinding, EntityId) {
    let cell = CellId(0x12340001);
    let geometry = Arc::new(
        GeometryRegion::prepare(vec![GeometryCell {
            id: cell.0,
            terrain: false,
            restriction: None,
            solids: vec![],
            static_primitives: vec![],
            boundary: [(1., 0., 0.), (-1., 0., 20.), (0., 1., 0.), (0., -1., 20.)]
                .map(|(x, y, distance)| CollisionPlane {
                    normal: Vec3::new(x, y, 0.),
                    distance,
                })
                .to_vec(),
            faces: vec![CollisionFace {
                polygon: GdlePolygon::prepare(vec![
                    Vec3::new(0., 0., 0.),
                    Vec3::new(20., 0., 0.),
                    Vec3::new(20., 20., 0.),
                    Vec3::new(0., 20., 0.),
                ])
                .unwrap(),
                two_sided: false,
                object: None,
            }],
            portals: vec![],
        }])
        .unwrap(),
    );
    let shape = Arc::new(
        CollisionShape::prepare(
            vec![CollisionSphere {
                center: Vec3::new(0., 0., 0.45),
                radius: 0.45,
            }],
            0.,
            0.,
        )
        .unwrap()
        .with_nominal_dimensions(0.45, 0.90)
        .unwrap(),
    );
    let actor = EntityId(1);
    let portal = EntityId(2);
    let body = |x, speed| {
        Body::spawn_geometry(
            &geometry,
            GeometrySpawn {
                cell: cell.0,
                position: Vec3::new(x, 4., 0.01),
                shape: shape.clone(),
                capabilities: Capabilities {
                    speed,
                    jump_impulse: 0.,
                },
                heading: 0.,
                maximum_turn_rate: 0.,
            },
        )
        .unwrap()
    };
    let mut world = World::default();
    world.install_geometry(geometry.clone()).unwrap();
    world
        .insert(Actor {
            id: actor,
            cell,
            body: body(start, 4.),
        })
        .unwrap();
    world
        .register_combatant(
            actor,
            Combatant::new(CombatantProfile {
                maximum_health: 100,
                melee_damage: 1,
                melee_range: 2.,
                attack_duration: 1.,
                strike_offsets: vec![0.5],
                player: true,
            })
            .unwrap()
            .with_resources(
                Some(VitalPool {
                    current: 100,
                    maximum: 100,
                }),
                Some(VitalPool {
                    current: 100,
                    maximum: 100,
                }),
            )
            .unwrap(),
        )
        .unwrap();
    let mut properties = bace_entity::EntityProperties::new(8).unwrap();
    let flag = bace_entity::PropertyFamily::Bool;
    let change = properties
        .propose(flag, 107, Some(bace_entity::PropertyValue::Bool(true)))
        .unwrap();
    properties.adopt(change).unwrap();
    world.register_properties(actor, properties).unwrap();
    let mut kernel = Kernel::with_gameplay_limits(world, 16, 8, 64).unwrap();
    let binding = CharacterBinding {
        actor,
        account: AccountId(1),
        session: SessionId(1),
    };
    let rank = RankTable::new(&[0, 10]).unwrap();
    kernel
        .register_character(
            binding,
            CharacterProgression::new(
                &[bace_character::TraitProgress {
                    target: bace_gameplay_api::ProgressionTarget::Attribute(
                        bace_gameplay_api::AttributeId::Strength,
                    ),
                    experience_spent: 0,
                    advancement: SkillAdvancement::Inactive,
                }],
                Arc::new(ProgressionTables {
                    attributes: rank.clone(),
                    vitals: rank.clone(),
                    trained_skills: rank.clone(),
                    specialized_skills: rank,
                }),
                0,
                0,
            )
            .unwrap(),
        )
        .unwrap();
    kernel
        .register_character_ui(
            binding,
            crate::OwnedUiState {
                state: Default::default(),
                known_spells: vec![],
                component_templates: vec![],
                entered: true,
            },
        )
        .unwrap();
    kernel
        .register_portal_links(
            actor,
            PortalLinks::new(0, &[], &[]).unwrap(),
            PortalAccess {
                level: 1,
                pk_status: 2,
                pk_recent: false,
                olthoi: false,
                vitae: false,
                account_15_days: true,
                entitlement: 1,
                advocate: false,
                quest_allowed: true,
                teleporting: false,
                recently_teleported: false,
                ignore_restrictions: false,
                enforce_maximum_level: true,
            },
        )
        .unwrap();
    let position = |x| PortalPosition {
        cell: cell.0,
        origin: [x, 4., 0.01],
        rotation: [1., 0., 0., 0.],
    };
    let anchor = PortalTemplate {
        template: 7,
        original_template: None,
        kind: PortalKind::Portal,
        destination: Some(position(12.)),
        minimum_level: 0,
        maximum_level: 0,
        restrictions: 0x21,
        no_tie: true,
        ignore_pk_timer: false,
        clears_recall_restriction: true,
        account_requirement: 0,
        advocate_only: false,
        quest_restriction: None,
        use_radius: -0.1,
    }
    .instantiate(portal.0, position(4.))
    .unwrap();
    kernel
        .register_portal_anchor(
            anchor,
            Actor {
                id: portal,
                cell,
                body: body(4., 0.),
            },
        )
        .map_err(|(error, _)| error)
        .unwrap();
    (kernel, binding, portal)
}

#[test]
fn accepted_geometry_movement_activates_an_ethereal_portal_without_client_use() {
    let (mut kernel, binding, _) = fixture(2.);
    let actor = binding.actor;
    let flag = bace_entity::PropertyFamily::Bool;
    let epoch = kernel.world.actor_state(actor).unwrap().1.epoch();
    kernel
        .enqueue(crate::Command::Movement {
            actor,
            epoch,
            sequence: 1,
            intent: MotionIntent::new(Vec3::new(1., 0., 0.), false).unwrap(),
        })
        .unwrap();
    let ticket = (0..45)
        .find_map(|_| {
            kernel.step().unwrap();
            kernel.take_portal_proposal()
        })
        .expect("accepted movement produced the automatic crossing");
    assert_eq!(ticket.actor, actor);
    assert_eq!(
        ticket.origin,
        PortalServiceOrigin::Traversal {
            clears_recall_restriction: true,
            last_portal: None,
            explicit_use: false
        }
    );
    let pose = kernel.world.actor_state(actor).unwrap().1;
    assert!((3.0..4.1).contains(&pose.position().x));
    assert!(kernel.world.is_in_portal_transit(actor));
    assert!(kernel.portal_links(actor).unwrap().template(47).is_none());
    assert_eq!(
        kernel.world.properties(actor).unwrap().get(flag, 107),
        Some(&bace_entity::PropertyValue::Bool(true))
    );
    kernel
        .confirm_portal_committed(&PortalServiceReceipt {
            operation: ticket.operation,
            actor,
            after_revision: ticket.after_revision,
            revisions: vec![(actor, ticket.after_revision)],
        })
        .unwrap();
    kernel.step().unwrap();
    kernel.step().unwrap();
    assert!(
        kernel
            .world
            .properties(actor)
            .unwrap()
            .get(flag, 107)
            .is_none()
    );
    assert_eq!(kernel.world.actor_state(actor).unwrap().1.position().x, 12.);
}

fn scripted_portal(response: i32, start: f32) -> (Kernel, CharacterBinding, EntityId) {
    use bace_content::{Emote, EmoteAction};
    use bace_entity::{EntityProperties, PropertyFamily, PropertyValue};
    let (mut kernel, binding, portal) = fixture(start);
    kernel.seed_npc_ticket_epoch(42).unwrap();
    kernel
        .configure_npc_services_with_quests(
            Arc::new(bace_random::RandomRoot::new([7; 32], 1).unwrap()),
            1000,
            vec![(
                "arrived".into(),
                bace_quests::QuestDefinition::new("arrived", 30, -1),
            )],
        )
        .unwrap();
    kernel
        .register_quest_registry(binding.actor, bace_quests::QuestRegistry::new(10).unwrap())
        .unwrap();
    let properties = EntityProperties::restore_snapshot(
        1,
        vec![(PropertyFamily::Int, 83, PropertyValue::Int(response))],
    )
    .unwrap();
    let program = bace_emotes::NativeProgram::prepare(
        vec![
            Emote {
                category: 7,
                probability: 1.,
                actions: vec![EmoteAction {
                    r#type: 9,
                    sound: Some(7),
                    ..Default::default()
                }],
                ..Default::default()
            },
            Emote {
                category: 4,
                probability: 1.,
                actions: vec![EmoteAction {
                    r#type: 22,
                    message: Some("arrived".into()),
                    ..Default::default()
                }],
                ..Default::default()
            },
        ],
        Default::default(),
    )
    .unwrap();
    kernel
        .register_native_npc_with_properties(portal, Arc::new(program), -0.1, properties)
        .unwrap();
    (kernel, binding, portal)
}

fn run_use(
    kernel: &mut Kernel,
    binding: CharacterBinding,
    portal: EntityId,
) -> (Vec<u32>, PortalServiceTicket) {
    kernel
        .use_portal(
            ActionContext {
                actor: binding.actor,
                account: binding.account,
                session: binding.session,
                sequence: 1,
            },
            portal,
        )
        .unwrap();
    let mut sounds = Vec::new();
    for _ in 0..32 {
        assert!(kernel.step().unwrap().is_empty());
        while let Some(n) = kernel.take_npc_notification() {
            assert_eq!(n.context.source, portal);
            assert_eq!(n.context.target, Some(binding.actor));
            let bace_gameplay_api::NpcOperation::Sound(sound) = n.operation else {
                panic!("unexpected notification")
            };
            sounds.push(sound);
        }
        assert!(kernel.take_npc_proposal().is_none());
        if let Some(ticket) = kernel.take_portal_proposal() {
            assert!(matches!(
                ticket.origin,
                PortalServiceOrigin::Traversal {
                    explicit_use: true,
                    ..
                }
            ));
            return (sounds, ticket);
        }
    }
    panic!(
        "missing explicit traversal with {sounds:?} and {:?}",
        kernel.portals.events
    )
}

#[test]
fn explicit_portal_use_and_success_callback_are_distinct_once_only_and_receipt_gated() {
    let (mut kernel, binding, portal) = scripted_portal(2, 3.5);
    let (sounds, ticket) = run_use(&mut kernel, binding, portal);
    assert_eq!(sounds, [7]);
    assert!(kernel.portals.reserved(portal));
    for _ in 0..4 {
        kernel.step().unwrap();
        assert!(kernel.take_npc_notification().is_none());
        assert!(kernel.take_npc_proposal().is_none());
    }
    let actor = binding.actor;
    let mut receipt = PortalServiceReceipt {
        operation: ticket.operation,
        actor,
        after_revision: ticket.after_revision,
        revisions: vec![(actor, ticket.after_revision)],
    };
    receipt.after_revision += 1;
    assert_eq!(
        kernel.confirm_portal_committed(&receipt),
        Err(PortalError::Conflict)
    );
    receipt.after_revision -= 1;
    kernel.confirm_portal_committed(&receipt).unwrap();
    let stamp = (0..8)
        .find_map(|_| {
            assert!(kernel.step().unwrap().is_empty());
            kernel.take_npc_proposal()
        })
        .expect("committed teleport triggers the Portal category");
    assert_eq!(stamp.context.source, portal);
    assert_eq!(stamp.context.target, Some(actor));
    assert_eq!(kernel.world.actor_state(actor).unwrap().1.position().x, 12.);
    assert!(kernel.npc_quest(actor, "arrived").is_none());
    kernel.confirm_npc_committed(&stamp).unwrap();
    assert!(kernel.npc_quest(actor, "arrived").is_some());
    assert!(kernel.confirm_portal_committed(&receipt).is_err());
    for _ in 0..5 {
        kernel.step().unwrap();
        assert!(kernel.take_npc_notification().is_none());
        assert!(kernel.take_npc_proposal().is_none());
    }
}

#[test]
fn rejected_traversal_never_runs_portal_or_unrequested_use() {
    let (mut kernel, binding, portal) = scripted_portal(0x1000, 3.5);
    let (sounds, ticket) = run_use(&mut kernel, binding, portal);
    assert!(sounds.is_empty());
    kernel.reject_portal_proposal(ticket.operation).unwrap();
    assert!(!kernel.portals.reserved(portal));
    for _ in 0..6 {
        kernel.step().unwrap();
        assert!(kernel.take_npc_notification().is_none());
        assert!(kernel.take_npc_proposal().is_none());
    }
    assert!(kernel.npc_quest(binding.actor, "arrived").is_none());
}

#[test]
fn automatic_contact_runs_use_once_and_rejection_cancels_the_portal_callback() {
    let (mut kernel, binding, portal) = scripted_portal(2, 2.);
    let actor = binding.actor;
    kernel
        .enqueue(crate::Command::Movement {
            actor,
            epoch: kernel.world.actor_state(actor).unwrap().1.epoch(),
            sequence: 1,
            intent: MotionIntent::new(Vec3::new(1., 0., 0.), false).unwrap(),
        })
        .unwrap();
    let mut uses = 0;
    let ticket = (0..45)
        .find_map(|_| {
            assert!(kernel.step().unwrap().is_empty());
            while let Some(event) = kernel.take_npc_notification() {
                assert_eq!(event.context.source, portal);
                assert_eq!(event.context.target, Some(actor));
                assert_eq!(event.operation, bace_gameplay_api::NpcOperation::Sound(7));
                uses += 1;
            }
            kernel.take_portal_proposal()
        })
        .expect("automatic movement traversal");
    assert_eq!(uses, 1);
    assert!(matches!(
        ticket.origin,
        PortalServiceOrigin::Traversal {
            explicit_use: false,
            ..
        }
    ));
    kernel.reject_portal_proposal(ticket.operation).unwrap();
    for _ in 0..4 {
        kernel.step().unwrap();
        assert!(kernel.take_npc_notification().is_none());
        assert!(kernel.take_npc_proposal().is_none());
    }
}
