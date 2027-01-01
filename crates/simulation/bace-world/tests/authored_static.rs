use bace_entity::Actor;
use bace_geometry::{Aabb, Vec3};
use bace_motion::Capabilities;
use bace_physics::{
    Body, CollisionFace, CollisionPlane, CollisionShape, CollisionSphere, GdlePolygon,
    GeometryCell, GeometryRegion, GeometrySpawn,
};
use bace_types::{CellId, EntityId};
use bace_world::{DoorCollider, World};
use std::sync::Arc;

const CELL: u32 = 0xe74e0014;

fn terrain() -> Arc<GeometryRegion> {
    Arc::new(
        GeometryRegion::prepare(vec![GeometryCell {
            id: CELL,
            terrain: true,
            restriction: None,
            solids: vec![],
            static_primitives: vec![],
            boundary: vec![
                CollisionPlane {
                    normal: Vec3::new(1., 0., 0.),
                    distance: 0.,
                },
                CollisionPlane {
                    normal: Vec3::new(-1., 0., 0.),
                    distance: 24.,
                },
                CollisionPlane {
                    normal: Vec3::new(0., 1., 0.),
                    distance: 0.,
                },
                CollisionPlane {
                    normal: Vec3::new(0., -1., 0.),
                    distance: 24.,
                },
            ],
            faces: vec![CollisionFace {
                polygon: GdlePolygon::prepare(vec![
                    Vec3::new(0., 0., 0.),
                    Vec3::new(24., 0., 0.),
                    Vec3::new(24., 24., 0.),
                    Vec3::new(0., 24., 0.),
                ])
                .unwrap(),
                two_sided: false,
                object: None,
            }],
            portals: vec![],
        }])
        .unwrap(),
    )
}

#[test]
fn authored_portal_and_hook_survive_admission_tick_and_geometry_replacement() {
    let region = terrain();
    let shape = Arc::new(
        CollisionShape::prepare(
            vec![CollisionSphere {
                center: Vec3::ZERO,
                radius: 1.0,
            }],
            0.0,
            0.0,
        )
        .unwrap(),
    );
    let spawn = || GeometrySpawn {
        cell: CELL,
        position: Vec3::new(8., 7., 0.1),
        shape: shape.clone(),
        capabilities: Capabilities {
            speed: 0.,
            jump_impulse: 0.,
        },
        heading: 0.,
        maximum_turn_rate: 0.,
    };
    assert!(Body::spawn_geometry(&region, spawn()).is_err());
    let body = Body::spawn_authored_static_geometry(&region, spawn()).unwrap();
    let position = body.accepted().position();
    let actor = Actor {
        id: EntityId(7),
        cell: CellId(CELL),
        body,
    };
    let mut world = World::default();
    world
        .install_geometry_and_actors(region.clone(), vec![actor])
        .unwrap();
    let anchor = Actor {
        id: EntityId(8),
        cell: CellId(CELL),
        body: Body::spawn_authored_static_geometry(&region, spawn()).unwrap(),
    };
    world
        .install_geometry_with_anchors(region, vec![], vec![(anchor, None)])
        .unwrap();
    world.tick().unwrap();
    world.install_geometry(terrain()).unwrap();
    assert_eq!(
        world.body(EntityId(8)).unwrap().accepted().position(),
        position
    );
    assert_eq!(
        world.body(EntityId(7)).unwrap().accepted().position(),
        position
    );
}

#[test]
fn overlapping_authored_stationary_objects_keep_collision_against_mobile_actors() {
    let region = terrain();
    let shape = Arc::new(
        CollisionShape::prepare(
            vec![CollisionSphere {
                center: Vec3::new(0., 0., 1.),
                radius: 0.3,
            }],
            0.0,
            0.0,
        )
        .unwrap(),
    );
    let spawn = |x| GeometrySpawn {
        cell: CELL,
        position: Vec3::new(x, 7., 0.5),
        shape: shape.clone(),
        capabilities: Capabilities {
            speed: 0.,
            jump_impulse: 0.,
        },
        heading: 0.,
        maximum_turn_rate: 0.,
    };
    let mut world = World::default();
    world.install_geometry(region.clone()).unwrap();
    for (id, x) in [(1, 8.0), (2, 8.1)] {
        world
            .insert(Actor {
                id: EntityId(id),
                cell: CellId(CELL),
                body: Body::spawn_authored_stationary_geometry(&region, spawn(x)).unwrap(),
            })
            .unwrap();
    }
    let mobile = Actor {
        id: EntityId(3),
        cell: CellId(CELL),
        body: Body::spawn_geometry(&region, spawn(8.2)).unwrap(),
    };
    assert!(matches!(
        world.insert(mobile),
        Err(bace_world::WorldError::ActorOverlap(_))
    ));
    world.tick().unwrap();
    assert_eq!(
        world.body(EntityId(2)).unwrap().accepted().position(),
        Vec3::new(8.1, 7., 0.5)
    );
}

#[test]
fn ethereal_generator_anchor_allows_an_overlapping_mobile_actor() {
    let region = terrain();
    let spawn = || GeometrySpawn {
        cell: CELL,
        position: Vec3::new(8., 7., 0.5),
        shape: Arc::new(
            CollisionShape::prepare(
                vec![CollisionSphere {
                    center: Vec3::new(0., 0., 1.),
                    radius: 0.3,
                }],
                0.,
                0.,
            )
            .unwrap(),
        ),
        capabilities: Capabilities {
            speed: 0.,
            jump_impulse: 0.,
        },
        heading: 0.,
        maximum_turn_rate: 0.,
    };
    let anchor = Actor {
        id: EntityId(1),
        cell: CellId(CELL),
        body: Body::spawn_authored_stationary_geometry(&region, spawn()).unwrap(),
    };
    let mut world = World::default();
    world
        .install_geometry_with_anchors(region.clone(), vec![], vec![(anchor, None)])
        .unwrap();
    assert!(world.is_anchor(EntityId(1)));
    let mobile = |id| Actor {
        id: EntityId(id),
        cell: CellId(CELL),
        body: Body::spawn_geometry(&region, spawn()).unwrap(),
    };
    world.insert(mobile(2)).unwrap();
    assert!(matches!(
        world.insert(mobile(3)),
        Err(bace_world::WorldError::ActorOverlap(EntityId(2)))
    ));
}

#[test]
fn authored_door_attaches_to_one_stationary_root_and_changes_solidity() {
    let region = terrain();
    let shape = Arc::new(
        CollisionShape::prepare(
            vec![CollisionSphere {
                center: Vec3::new(0., 0., 1.),
                radius: 0.3,
            }],
            0.,
            0.,
        )
        .unwrap(),
    );
    let position = Vec3::new(8., 7., 0.5);
    let body = Body::spawn_authored_stationary_geometry(
        &region,
        GeometrySpawn {
            cell: CELL,
            position,
            shape,
            capabilities: Capabilities {
                speed: 0.,
                jump_impulse: 0.,
            },
            heading: 0.,
            maximum_turn_rate: 0.,
        },
    )
    .unwrap();
    let mut world = World::default();
    world
        .install_geometry_and_actors(
            region,
            vec![Actor {
                id: EntityId(10),
                cell: CellId(CELL),
                body,
            }],
        )
        .unwrap();
    let collider = DoorCollider {
        cell: CellId(CELL),
        position,
        bounds: Aabb::new(position, position + Vec3::new(0.4, 0.4, 2.)).unwrap(),
        solid: true,
    };
    let mut wrong = collider;
    wrong.position.x += 1.;
    assert!(world.register_door(EntityId(10), wrong).is_err());
    assert!(world.door(EntityId(10)).is_none());
    world.register_door(EntityId(10), collider).unwrap();
    assert!(world.register_door(EntityId(10), collider).is_err());
    world.set_door_solid(EntityId(10), false).unwrap();
    assert!(!world.door(EntityId(10)).unwrap().solid);
    assert_eq!(
        world.body(EntityId(10)).unwrap().accepted().position(),
        position
    );
    world.install_geometry(terrain()).unwrap();
    assert!(!world.door(EntityId(10)).unwrap().solid);
    world.set_door_solid(EntityId(10), true).unwrap();
    assert!(world.door(EntityId(10)).unwrap().solid);
}

#[test]
fn ethereal_mobile_object_keeps_its_shape_but_cannot_push_or_block_other_actors() {
    let region = terrain();
    let actor = |id, ethereal| {
        let mut shape = CollisionShape::prepare(
            vec![CollisionSphere {
                center: Vec3::new(0., 0., 1.),
                radius: 0.3,
            }],
            0.,
            0.,
        )
        .unwrap();
        shape.set_ethereal(ethereal);
        let spawn = GeometrySpawn {
            cell: CELL,
            position: Vec3::new(8., 7., 0.5),
            shape: Arc::new(shape),
            capabilities: Capabilities {
                speed: 3.,
                jump_impulse: 1.,
            },
            heading: 0.,
            maximum_turn_rate: 1.,
        };
        Actor {
            id: EntityId(id),
            cell: CellId(CELL),
            body: Body::spawn_geometry(&region, spawn).unwrap(),
        }
    };
    let mut world = World::default();
    world.install_geometry(region.clone()).unwrap();
    world.insert(actor(1, true)).unwrap();
    world.insert(actor(2, false)).unwrap();
    world.insert(actor(3, true)).unwrap();
    assert!(matches!(
        world.insert(actor(4, false)),
        Err(bace_world::WorldError::ActorOverlap(EntityId(2)))
    ));
    world.tick().unwrap();
    assert!(world.take_geometry_blocked().is_none());
    let center = Vec3::new(8., 7., 0.5);
    world.teleport(EntityId(2), CellId(CELL), center).unwrap();
    assert!(
        world
            .teleport(EntityId(1), CellId(CELL), Vec3::new(8., 7., -2.))
            .is_err()
    );
    let shape = world.body(EntityId(1)).unwrap().collision_shape().unwrap();
    assert_eq!(shape.spheres().len(), 1);
    assert_eq!(shape.movement_obstacles().count(), 0);
}

// A setup with a local +X center. At +90 degrees a mobile's center lies
// north of its origin. Stationary assets arrive in the world frame already.
fn off_axis_actor(
    region: &GeometryRegion,
    id: u32,
    position: Vec3,
    offset_x: f32,
    heading: f32,
    stationary: bool,
) -> Actor {
    let shape = CollisionShape::prepare(
        vec![CollisionSphere {
            center: Vec3::new(offset_x, 0., 0.5),
            radius: 0.2,
        }],
        0.,
        0.,
    )
    .unwrap()
    .with_cylinders(vec![bace_physics::CollisionCylinder {
        base: Vec3::new(offset_x, 0., 0.),
        radius: 0.2,
        height: 1.,
    }])
    .unwrap();
    let spawn = GeometrySpawn {
        cell: CELL,
        position,
        shape: Arc::new(shape),
        capabilities: Capabilities {
            speed: 0.,
            jump_impulse: 0.,
        },
        heading,
        maximum_turn_rate: 0.,
    };
    let body = if stationary {
        Body::spawn_authored_stationary_geometry(region, spawn)
    } else {
        Body::spawn_geometry(region, spawn)
    }
    .unwrap();
    Actor {
        id: EntityId(id),
        cell: CellId(CELL),
        body,
    }
}

#[test]
fn off_axis_mobile_and_stationary_contacts_use_distinct_frames() {
    let region = terrain();
    let origin = Vec3::new(8., 7., 0.5);
    let north = Vec3::new(8., 8., 0.5);
    let east = Vec3::new(9., 7., 0.5);
    let mut world = World::default();
    world.install_geometry(region.clone()).unwrap();
    for (id, stationary) in [(1, false), (2, true)] {
        world
            .insert(off_axis_actor(
                &region,
                id,
                origin,
                1.,
                std::f32::consts::FRAC_PI_2,
                stationary,
            ))
            .unwrap();
    }
    world.install_geometry(terrain()).unwrap();
    let probe = |position| off_axis_actor(&region, 3, position, 0., 0., false);
    for (center, id) in [(north, 1), (east, 2)] {
        assert!(matches!(
            world.insert(probe(center)),
            Err(bace_world::WorldError::ActorOverlap(other)) if other == EntityId(id)
        ));
        let hit = world
            .sweep_projectile(
                CellId(CELL),
                center + Vec3::new(-0.5, 0., 0.5),
                center + Vec3::new(0.5, 0., 0.5),
                0.05,
                EntityId(99),
            )
            .unwrap()
            .unwrap();
        assert_eq!(hit.target, Some(id));
    }
    world.insert(probe(Vec3::new(4., 4., 0.5))).unwrap();
    assert!(world.teleport(EntityId(3), CellId(CELL), north).is_err());
}

#[test]
fn batch_teleport_checks_destination_facing_before_changing_any_actor() {
    use bace_world::WorldTeleport;
    let region = terrain();
    let origin = Vec3::new(8., 7., 0.5);
    let north = Vec3::new(8., 8., 0.5);
    let turn = std::f32::consts::FRAC_PI_2;
    let mut world = World::default();
    world.install_geometry(region.clone()).unwrap();
    world
        .insert(off_axis_actor(&region, 1, north, 0., 0., false))
        .unwrap();
    assert!(matches!(
        world.insert(off_axis_actor(&region, 2, origin, 1., turn, false)),
        Err(bace_world::WorldError::ActorOverlap(EntityId(1)))
    ));
    world
        .insert(off_axis_actor(&region, 2, origin, 1., 0., false))
        .unwrap();
    let rotate = WorldTeleport {
        actor: EntityId(2),
        expected_epoch: 0,
        destination: CellId(CELL),
        position: origin,
        heading: turn,
    };
    let before = world.actor_state(EntityId(2)).unwrap();
    assert!(world.teleport_batch(&[rotate]).is_err());
    assert_eq!(world.actor_state(EntityId(2)).unwrap(), before);

    // The first actor can move into the space vacated by the second's cylinder.
    let swap = WorldTeleport {
        actor: EntityId(1),
        position: Vec3::new(9., 7., 0.5),
        heading: 0.,
        ..rotate
    };
    world.teleport_batch(&[swap, rotate]).unwrap();
    assert_eq!(
        world
            .body(EntityId(2))
            .unwrap()
            .accepted()
            .heading_radians(),
        turn
    );
    assert!(world.teleport(EntityId(1), CellId(CELL), north).is_err());
}

#[test]
fn blocked_turn_preserves_the_visible_and_colliding_facing() {
    check_blocked_turn(Vec3::new(8., 8., 0.5));
    // Endpoints and their direct chord clear this blocker. Only the
    // intermediate arc of the offset sphere intersects it.
    check_blocked_turn(Vec3::new(8.85, 7.85, 0.5));
}

fn check_blocked_turn(blocker: Vec3) {
    let region = terrain();
    let origin = Vec3::new(8., 7., 0.5);
    let mut world = World::default();
    world.install_geometry(region.clone()).unwrap();
    world
        .insert(off_axis_actor(&region, 1, origin, 1., 0., false))
        .unwrap();
    world
        .insert(off_axis_actor(&region, 2, blocker, 0., 0., true))
        .unwrap();
    let turn = bace_motion::RootFrame {
        translation: Vec3::ZERO,
        heading: std::f32::consts::FRAC_PI_2,
    };
    let id = EntityId(1);
    world.body_mut(id).unwrap().apply_motion_root(turn).unwrap();
    world.tick().unwrap();
    let body = world.body(id).unwrap();
    assert_eq!(body.collision_heading(), 0.);
    assert_eq!(body.accepted().heading_radians(), 0.);
    assert!(world.remove(EntityId(2)).is_some());
    world.body_mut(id).unwrap().apply_motion_root(turn).unwrap();
    world.tick().unwrap();
    let body = world.body(id).unwrap();
    assert_eq!(body.collision_heading(), turn.heading);
    assert_eq!(body.accepted().heading_radians(), turn.heading);
}

#[test]
fn replacement_ocean_rejects_mobile_actors_but_keeps_stationary_roots() {
    let region = terrain();
    let mut cell = region.cell(CELL).unwrap().clone();
    cell.faces[0].polygon = GdlePolygon::prepare_terrain(
        [Vec3::ZERO, Vec3::new(24., 0., 0.), Vec3::new(0., 24., 0.)],
        [true; 3],
        true,
        true,
    )
    .unwrap();
    let ocean = Arc::new(GeometryRegion::prepare(vec![cell]).unwrap());
    let mut world = World::default();
    world.install_geometry(region.clone()).unwrap();
    world
        .insert(off_axis_actor(
            &region,
            1,
            Vec3::new(8., 7., 0.5),
            0.,
            0.,
            false,
        ))
        .unwrap();
    world
        .insert(off_axis_actor(
            &region,
            2,
            Vec3::new(3., 3., 0.5),
            0.,
            0.,
            true,
        ))
        .unwrap();
    assert!(world.install_geometry(ocean.clone()).is_err());
    assert!(Arc::ptr_eq(world.geometry().unwrap(), &region));
    assert!(world.remove(EntityId(1)).is_some());
    world.install_geometry(ocean).unwrap();
}
