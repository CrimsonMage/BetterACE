use super::*;
use bace_db_sqlite::SqliteStore;
use bace_geometry::{Aabb, Vec3};
use bace_physics::{ProjectileBody, SyntheticScene};
use bace_types::{CellId, ObjectGuid, ObjectIdentity};
use bace_world::{OwnedProjectile, World};
use std::time::Duration;

const GRACE: Duration = Duration::from_secs(10_800);

fn observer(generation: u64) -> SessionKey {
    SessionKey { id: 1, generation }
}

fn start(service: &mut VisibilityService, id: EntityId, guid: ObjectGuid, tick: u64) -> u16 {
    let instance = service.begin_projectile(id, guid).unwrap();
    let mut model = description(id.0);
    Arc::make_mut(&mut model).physics.sequences.instance = instance;
    service
        .register_object(guid.0, 1, tick, model, vec![])
        .unwrap();
    instance
}

fn create(
    service: &mut VisibilityService,
    key: SessionKey,
    alias: EntityId,
    tick: u64,
    instance: u16,
) {
    service.bind(key, binding(1)).unwrap();
    let mut snapshot = projectiles::launch();
    let launch = Arc::make_mut(&mut snapshot);
    launch.tick = tick;
    launch.view.entity = alias;
    assert!(
        !service
            .publish_projectile_launch_inner(snapshot.clone(), None)
            .unwrap()
    );
    let messages = acknowledge(service, key);
    // Pinned WorldObject_Networking.SerializePhysicsData. The launch fixture
    // has a four-byte model, position, velocity, then nine UInt16 sequences.
    let create = &messages[0];
    assert_eq!(&create[..4], &[0x45, 0xf7, 0, 0]);
    assert_eq!(&create[4..8], &alias.0.to_le_bytes());
    assert_eq!(&create[80..82], &instance.to_le_bytes());
    assert!(
        service
            .publish_projectile_launch_inner(snapshot, None)
            .unwrap()
    );
}

#[tokio::test]
async fn projectile_reuse_waits_for_late_viewers_roster_return_and_exact_receipts() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteStore::connect(&format!("sqlite://{}/world.db", dir.path().display()), 2)
        .await
        .unwrap();
    store.migrate().await.unwrap();
    let owner = store.acquire_world_owner().await.unwrap();
    let mut service = VisibilityService::new(limits()).unwrap();
    let first = store
        .claim_projectile_aliases(owner.epoch(), Duration::ZERO, 1, vec![])
        .await
        .unwrap();
    let id = service.issue_projectiles(first).unwrap()[0];
    let old = ObjectGuid(0x8000_0001_0000_0011);
    let new = ObjectGuid(old.0 + 1);
    assert_eq!(start(&mut service, id, old, 1), 0);
    let shooter = observer(10);
    let late = SessionKey {
        id: 2,
        generation: 11,
    };
    create(&mut service, shooter, id, 1, 0);
    service.bind(late, binding(2)).unwrap();
    stage(&mut service, late, 2, &[id.0], 1.);
    acknowledge(&mut service, late);
    // The late viewer drops out of PVS before destruction.
    service.reset_observer(late, 3).unwrap();
    acknowledge(&mut service, late);
    assert!(!service.knows(late, id));
    let at = Duration::from_secs(123);
    assert!(service.retire_projectile(id, new, 4, at).is_err());
    service.retire_projectile(id, old, 4, at).unwrap();
    assert!(service.retire_projectile(id, old, 4, at).is_err());
    service.publish_retirement(shooter).unwrap();
    service.publish_retirement(late).unwrap();
    let deletion = acknowledge(&mut service, shooter);
    // ACE GameMessageDeleteObject writes the alias, instance and padding.
    assert_eq!(deletion[0], [0x47, 0xf7, 0, 0, 0, 0, 0, 0x80, 0, 0, 0, 0]);
    service.unbind(shooter);
    service.unbind(late);
    let due = at + GRACE;
    assert!(
        service
            .reusable_projectiles(due - Duration::from_nanos(1), 1, [].into_iter())
            .is_empty()
    );
    for held in [10, 11] {
        assert!(
            service
                .reusable_projectiles(due, 1, [held].into_iter())
                .is_empty()
        );
    }
    let next = observer(12);
    service.bind(next, binding(1)).unwrap();
    let released = service.reusable_projectiles(due, 1, [12].into_iter());
    assert_eq!(released.len(), 1);
    assert!(
        service
            .reusable_projectiles(due, 1, [].into_iter())
            .is_empty()
    );
    let second = store
        .claim_projectile_aliases(owner.epoch(), due, 1, released)
        .await
        .unwrap();
    assert_eq!(service.issue_projectiles(second).unwrap(), [id]);
    assert!(service.begin_projectile(id, old).is_err());
    assert_eq!(start(&mut service, id, new, 5), 1);
    create(&mut service, next, id, 5, 1);
    assert!(service.retire_projectile(id, old, 6, due).is_err());
    assert!(service.knows(next, id));
    service.retire_projectile(id, new, 6, due).unwrap();
    service.publish_retirement(next).unwrap();
    let correlation = service.next().unwrap();
    service
        .observers
        .get_mut(&next)
        .unwrap()
        .publication
        .as_mut()
        .unwrap()
        .inflight = Some(correlation);
    service.unbind(next);
    assert!(
        !service
            .reliable_admission(shooter, correlation, true)
            .unwrap()
    );
    assert!(
        service
            .reusable_projectiles(due + GRACE, 1, [].into_iter())
            .is_empty()
    );
    assert!(service.reliable_admission(next, correlation, true).unwrap());
    assert_eq!(
        service
            .reusable_projectiles(due + GRACE, 1, [].into_iter())
            .len(),
        1
    );
}

#[tokio::test]
async fn projectile_reuse_drains_old_views_and_rotates_one_exposed_alias_under_churn() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteStore::connect(&format!("sqlite://{}/world.db", dir.path().display()), 2)
        .await
        .unwrap();
    store.migrate().await.unwrap();
    let owner = store.acquire_world_owner().await.unwrap();
    let mut world = World::default();
    world.bind_transient_epoch(owner.epoch()).unwrap();
    let scene = SyntheticScene::new(
        0.,
        Aabb::new(Vec3::new(-8., -8., -1.), Vec3::new(8., 8., 8.)).unwrap(),
        vec![],
    )
    .unwrap();
    world.register_scene(CellId(1), scene).unwrap();
    let mut service = VisibilityService::new(limits()).unwrap();
    let mut retired = vec![];
    let alias = EntityId(0x8000_0000);
    let mut previous = None;
    for index in 0..128u16 {
        let now = GRACE * u32::from(index);
        let claims = store
            .claim_projectile_aliases(owner.epoch(), now, 1, retired)
            .await
            .unwrap();
        assert_eq!(service.issue_projectiles(claims).unwrap(), [alias]);
        let shot = OwnedProjectile {
            source: EntityId(1),
            target: None,
            cell: CellId(1),
            body: ProjectileBody::new(Vec3::new(2., 0., 1.), Vec3::new(1., 0., 0.), 0.1, 0., 10.)
                .unwrap(),
        };
        let guid = world.insert_projectile(alias, shot).ok().unwrap();
        if let Some(old) = previous {
            assert!(world.retire_projectile(old).is_none());
            assert!(service.begin_projectile(alias, old.guid).is_err());
        }
        let identity = ObjectIdentity { alias, guid };
        previous = Some(identity);
        assert_eq!(start(&mut service, alias, guid, 1), index);
        let peer = observer(u64::from(index) + 1);
        create(&mut service, peer, alias, 1, index);
        let other = SessionKey {
            id: 2,
            generation: 999,
        };
        service.bind(other, binding(2)).unwrap();
        let read = visibility_read(&mut service, other, 2, &[alias.0]);
        service.accept_visibility(read).unwrap();
        let view = object_view_read(&mut service, other, 2, 1.);
        assert!(world.retire_projectile(identity).is_some());
        service.retire_projectile(alias, guid, 3, now).unwrap();
        service.unbind(peer);
        assert!(
            service
                .reusable_projectiles(now + GRACE, 1, [].into_iter())
                .is_empty()
        );
        service.accept_views_inner(&view, None).unwrap();
        assert!(!service.knows(other, alias));
        service.publish_retirement(other).unwrap();
        retired = service.reusable_projectiles(now + GRACE, 1, [999].into_iter());
        assert_eq!(retired.len(), 1);
        service.unbind(other);
    }
    assert_eq!(store.allocate_dynamic_ids(1).await.unwrap(), [alias.0 + 1]);
}
