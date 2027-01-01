use super::{Cluster, snapshot};
use bace_db_sqlite::{SqliteStore, StoreError};
use bace_types::{EntityId, ObjectGuid, ObjectIdentity};

#[tokio::test]
async fn durable_mapping_is_exact_across_rollback_restart_and_stale_work() {
    let dir = Cluster::start();
    let store = SqliteStore::connect(&dir.url(), 4).await.unwrap();
    store.migrate().await.unwrap();
    let ids = store.allocate_dynamic_ids(3).await.unwrap();
    let [a, b, c] = [EntityId(ids[0]), EntityId(ids[1]), EntityId(ids[2])];
    assert_eq!(store.identity_for_alias(a).await.unwrap(), None);
    store.save_batch(&[snapshot(b.0, 0, b"one")]).await.unwrap();
    assert!(
        store
            .save_batch(&[snapshot(a.0, 0, b"partial"), snapshot(b.0, 0, b"collision")])
            .await
            .is_err()
    );
    assert_eq!(store.identity_for_alias(a).await.unwrap(), None);
    let x = [snapshot(a.0, 0, b"left")];
    let y = [snapshot(c.0, 0, b"right")];
    let (left, right) = tokio::join!(store.save_batch(&x), store.save_batch(&y));
    left.unwrap();
    right.unwrap();
    let all = store.identities_for_aliases(&[c, a, b]).await.unwrap();
    assert_eq!(all.iter().map(|i| i.alias).collect::<Vec<_>>(), [c, a, b]);
    assert!(store.identities_for_aliases(&[a, a]).await.is_err());
    assert!(store.identities_for_aliases(&[EntityId(20)]).await.is_err());
    assert!(store.identities_for_aliases(&[a; 4097]).await.is_err());
    assert!(
        store
            .identity_for_guid(ObjectGuid(a.0.into()))
            .await
            .is_err()
    );
    assert!(store.identity_for_guid(ObjectGuid(u64::MAX)).await.is_err());
    store.close().await;
    let store = SqliteStore::connect(&dir.url(), 2).await.unwrap();
    store.migrate().await.unwrap();
    for &identity in &all {
        assert!(identity.guid.is_durable());
        assert_eq!(
            store.identity_for_guid(identity.guid).await.unwrap(),
            Some(identity)
        );
        assert_eq!(
            store.identity_for_alias(identity.alias).await.unwrap(),
            Some(identity)
        );
    }
    let stale = ObjectIdentity {
        alias: a,
        guid: all[0].guid,
    };
    assert!(store.load_identity(stale).await.unwrap().is_none());
    assert!(matches!(
        store.save_identity(stale, &snapshot(a.0, 1, b"bad")).await,
        Err(StoreError::OwnershipConflict)
    ));
    assert_eq!(
        store.load_identity(all[1]).await.unwrap().unwrap().bytes,
        b"left"
    );
    store
        .save_identity(all[1], &snapshot(a.0, 1, b"next"))
        .await
        .unwrap();
    assert!(matches!(
        store.save_identity(all[1], &snapshot(a.0, 1, b"old")).await,
        Err(StoreError::Conflict(_))
    ));
    assert_eq!(
        store.load_identity(all[1]).await.unwrap().unwrap().bytes,
        b"next"
    );
    let raw = sqlx::SqlitePool::connect(&dir.url()).await.unwrap();
    for bad in [
        "UPDATE object_guids SET guid=guid+100",
        "DELETE FROM object_guids",
        "UPDATE entity_snapshots SET object_id=42",
        "INSERT OR REPLACE INTO object_guids(alias) VALUES(2147483648)",
    ] {
        assert!(sqlx::query(bad).execute(&raw).await.is_err(), "{bad}");
    }
    raw.close().await;
    store.close().await;
}
