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

#[test]
fn accepted_geometry_movement_activates_an_ethereal_portal_without_client_use() {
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
            body: body(2., 4.),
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
