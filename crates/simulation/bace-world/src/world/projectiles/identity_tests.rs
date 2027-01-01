use super::*;
use bace_geometry::Aabb;
use bace_physics::SyntheticScene;

fn fixture(epoch: u64) -> World {
    let mut world = World::default();
    world.bind_transient_epoch(epoch).unwrap();
    let scene = SyntheticScene::new(
        0.,
        Aabb::new(Vec3::new(-8., -8., -1.), Vec3::new(8., 8., 8.)).unwrap(),
        vec![],
    )
    .unwrap();
    world.register_scene(CellId(1), scene).unwrap();
    world
}
fn projectile() -> OwnedProjectile {
    OwnedProjectile {
        source: EntityId(1),
        target: None,
        cell: CellId(1),
        body: ProjectileBody::new(Vec3::new(2., 0., 1.), Vec3::new(1., 0., 0.), 0.1, 0., 10.)
            .unwrap(),
    }
}

#[test]
fn stale_retirement_cannot_remove_a_later_incarnation_or_restarted_world() {
    let alias = EntityId(0x8000_0021);
    let mut world = fixture(17);
    let guid = world.insert_projectile(alias, projectile()).ok().unwrap();
    let first = ObjectIdentity { guid, alias };
    assert!(guid.is_transient());
    assert!(!guid.is_durable());
    assert_eq!(world.projectile_identity(alias), Some(first));
    assert!(world.retire_projectile(first).is_some());
    assert!(world.retire_projectile(first).is_none());
    // Isolate the world guard here. Runtime tests cover quarantine and
    // observer drain before the allocator can return this alias.
    let next = world.insert_projectile(alias, projectile()).ok().unwrap();
    assert_ne!(next, guid);
    assert!(world.retire_projectile(first).is_none());
    assert!(world.projectile(alias).is_some());
    assert!(world.bind_transient_epoch(18).is_err());
    let mut restarted = fixture(18);
    let fresh = restarted
        .insert_projectile(alias, projectile())
        .ok()
        .unwrap();
    assert_ne!(fresh, guid);
    assert_ne!(fresh, next);
    assert!(restarted.retire_projectile(first).is_none());
    assert_eq!(restarted.projectile_identity(alias).unwrap().guid, fresh);
}

#[test]
fn transient_counter_exhaustion_rejects_before_mutation() {
    let mut invalid = World::default();
    assert!(invalid.bind_transient_epoch(0).is_err());
    assert!(invalid.bind_transient_epoch(1 << 31).is_err());
    let mut world = fixture(0x7fff_ffff);
    world.transient_serial = u32::MAX - 1;
    assert_eq!(
        world.insert_projectile(EntityId(9), projectile()).ok(),
        Some(ObjectGuid(u64::MAX))
    );
    assert!(matches!(
        world.insert_projectile(EntityId(10), projectile()),
        Err((WorldError::InvalidObjectGuid, _))
    ));
    assert!(!world.contains_identity(EntityId(10)));
    assert!(world.projectile_identity(EntityId(10)).is_none());
}

#[test]
fn offset_setup_sphere_sweeps_the_wall_without_moving_the_visual_origin() {
    let mut world = World::default();
    let wall = Aabb::new(Vec3::new(2.4, -0.5, 0.1), Vec3::new(2.5, 0.5, 0.6)).unwrap();
    world
        .register_scene(
            CellId(1),
            SyntheticScene::new(
                0.,
                Aabb::new(Vec3::new(-8., -8., -1.), Vec3::new(8., 8., 8.)).unwrap(),
                vec![wall],
            )
            .unwrap(),
        )
        .unwrap();
    let mut shot = projectile();
    shot.body = ProjectileBody::new(Vec3::new(2., 0., 1.), Vec3::new(5., 0., 0.), 0.1, 0., 10.)
        .unwrap()
        .with_collision_offset(Vec3::new(0., 0., -0.6))
        .unwrap();
    let id = EntityId(0x8000_1234);
    world.insert_projectile(id, shot).ok().unwrap();
    assert_eq!(
        world.step_projectile(id, 0.2).unwrap(),
        ProjectileStep::Impact { target: None }
    );
    assert_eq!(world.projectile(id).unwrap().body.position().z, 1.);
}
