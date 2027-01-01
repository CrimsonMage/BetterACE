use super::*;
use bace_types::{EntityId, ObjectGuid};
use std::time::Duration;

const GRACE: Duration = Duration::from_secs(10_800);

#[tokio::test]
async fn projectile_aliases_survive_restart_and_cannot_become_snapshots() {
    let cluster = Cluster::start();
    let store = SqliteStore::connect(&cluster.url(), 4).await.unwrap();
    store.migrate().await.unwrap();
    let owner = store.acquire_world_owner().await.unwrap();
    let epoch = owner.epoch();
    let imported = 0x8000_0001;
    store
        .save_batch(&[snapshot(imported, 0, b"legacy")])
        .await
        .unwrap();
    let first = store
        .claim_projectile_aliases(epoch, Duration::ZERO, 2, vec![])
        .await
        .unwrap();
    assert_eq!(first[0].alias(), EntityId(imported - 1));
    assert_eq!(first[1].alias(), EntityId(imported + 1));
    assert!(
        store
            .save_batch(&[snapshot(imported + 1, 0, b"collision")])
            .await
            .is_err()
    );
    assert!(
        store
            .identity_for_alias(first[1].alias())
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(store.allocate_dynamic_ids(1).await.unwrap(), [imported + 2]);
    let mut first = first.into_iter();
    let guid = ObjectGuid(0x8000_0001_0000_002a);
    let now = Duration::from_secs(77);
    let early = first.next().unwrap().retire(guid, now).unwrap();
    assert!(
        store
            .claim_projectile_aliases(epoch, now + GRACE - Duration::from_nanos(1), 1, vec![early])
            .await
            .is_err()
    );
    let ready = first.next().unwrap().retire(guid, now).unwrap();
    let next = store
        .claim_projectile_aliases(epoch, now + GRACE, 2, vec![ready])
        .await
        .unwrap();
    assert_eq!(next.len(), 1);
    assert_eq!(next[0].alias(), EntityId(imported + 1));
    assert_eq!(next[0].instance(), 1);
    assert!(!next[0].accepts(guid));
    assert!(!next[0].accepts(ObjectGuid(guid.0 - 1)));
    assert!(next[0].accepts(ObjectGuid(guid.0 + 1)));
    drop(owner);
    store.close().await;
    let store = SqliteStore::connect(&cluster.url(), 4).await.unwrap();
    store.migrate().await.unwrap();
    let owner = store.acquire_world_owner().await.unwrap();
    assert!(
        store
            .claim_projectile_aliases(epoch, GRACE, 1, vec![])
            .await
            .is_err()
    );
    let current = owner.epoch();
    let cold = store
        .claim_projectile_aliases(current, GRACE - Duration::from_nanos(1), 1, vec![])
        .await
        .unwrap();
    assert_eq!(cold[0].alias(), EntityId(imported + 3));
    let (left, right) = tokio::join!(
        store.claim_projectile_aliases(current, GRACE, 1, vec![]),
        store.claim_projectile_aliases(current, GRACE, 1, vec![])
    );
    let mut claims = left.unwrap();
    claims.extend(right.unwrap());
    claims.sort_by_key(|c| c.alias());
    assert_eq!(claims[0].alias(), EntityId(imported - 1));
    assert_eq!(claims[1].alias(), EntityId(imported + 1));
    assert_eq!(claims[1].instance(), 2);
    assert!(!claims[1].accepts(guid));
    assert_eq!(store.allocate_dynamic_ids(1).await.unwrap(), [imported + 4]);
}

#[tokio::test]
async fn projectile_renewal_at_exhaustion_is_atomic_and_rejects_stale_instance() {
    let cluster = Cluster::start();
    let store = SqliteStore::connect(&cluster.url(), 3).await.unwrap();
    store.migrate().await.unwrap();
    let owner = store.acquire_world_owner().await.unwrap();
    let epoch = owner.epoch();
    let raw = sqlx::SqlitePool::connect(&cluster.url()).await.unwrap();
    sqlx::query("UPDATE object_ids SET next_id=4294967292 WHERE kind='dynamic'")
        .execute(&raw)
        .await
        .unwrap();
    let leases = store
        .claim_projectile_aliases(epoch, Duration::ZERO, 64, vec![])
        .await
        .unwrap();
    assert_eq!(leases[2].alias(), EntityId(0xffff_fffe));
    assert!(store.allocate_dynamic_ids(1).await.is_err());
    assert!(
        store
            .claim_projectile_aliases(epoch, GRACE, 1, vec![])
            .await
            .is_err()
    );
    let mut retired = leases
        .into_iter()
        .enumerate()
        .map(|(i, lease)| {
            lease
                .retire(ObjectGuid(0x8000_0001_0000_0001 + i as u64), Duration::ZERO)
                .unwrap()
        })
        .collect::<Vec<_>>();
    let last = retired.pop().unwrap();
    // Simulate a competing renewal of just the second lease.
    sqlx::query("UPDATE projectile_aliases SET instance=1 WHERE alias=4294967293")
        .execute(&raw)
        .await
        .unwrap();
    assert!(matches!(
        store
            .claim_projectile_aliases(epoch, GRACE, 2, retired)
            .await,
        Err(StoreError::OwnershipConflict)
    ));
    let instances: Vec<i64> =
        sqlx::query_scalar("SELECT instance FROM projectile_aliases ORDER BY alias")
            .fetch_all(&raw)
            .await
            .unwrap();
    assert_eq!(instances, [0, 1, 0]);
    let reused = store
        .claim_projectile_aliases(epoch, GRACE, 64, vec![last])
        .await
        .unwrap();
    assert_eq!(reused[0].alias(), EntityId(0xffff_fffe));
    assert_eq!(reused[0].instance(), 1);
    for sql in [
        "UPDATE projectile_aliases SET instance=0 WHERE alias=4294967294",
        "DELETE FROM projectile_aliases",
        "INSERT OR REPLACE INTO projectile_aliases VALUES (4294967294,1,0)",
        "UPDATE projectile_aliases SET alias=42",
    ] {
        assert!(sqlx::query(sql).execute(&raw).await.is_err(), "{sql}");
    }
}
