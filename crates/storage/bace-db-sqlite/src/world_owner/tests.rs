use super::*;

#[tokio::test]
async fn epoch_verification_has_a_reserved_read_connection() {
    let directory = tempfile::tempdir().unwrap();
    let store = SqliteStore::connect(
        &format!(
            "sqlite://{}",
            directory.path().join("world.sqlite3").display()
        ),
        1,
    )
    .await
    .unwrap();
    store.migrate().await.unwrap();
    let mut owner = store.acquire_world_owner().await.unwrap();
    let mut occupied = store.pool.acquire().await.unwrap();

    tokio::time::timeout(Duration::from_secs(1), owner.check())
        .await
        .expect("epoch verification must not wait for the occupied pool")
        .unwrap();
    sqlx::query("UPDATE world_execution_epoch SET epoch=epoch+1 WHERE singleton")
        .execute(&mut *occupied)
        .await
        .unwrap();
    assert!(matches!(
        owner.check().await,
        Err(StoreError::OwnershipConflict)
    ));
}
