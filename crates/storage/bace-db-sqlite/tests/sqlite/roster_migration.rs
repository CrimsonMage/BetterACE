use super::Cluster;
use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
use std::str::FromStr;

#[tokio::test]
async fn roster_upgrade_preserves_populated_housing_and_allegiance_foreign_keys() {
    let cluster = Cluster::start();
    let options = SqliteConnectOptions::from_str(&cluster.url())
        .unwrap()
        .create_if_missing(true)
        .foreign_keys(true);
    let mut connection = SqliteConnection::connect_with(&options).await.unwrap();

    let mut initial = connection.begin().await.unwrap();
    sqlx::raw_sql(include_str!("../../migrations/0001_native_storage.sql"))
        .execute(&mut *initial)
        .await
        .unwrap();
    sqlx::raw_sql(
        "INSERT INTO accounts(id, canonical_name, password_phc) VALUES (1, 'migration', 'fixture');
         INSERT INTO entity_snapshots(object_id, version, payload)
         VALUES (0x50000001, 3, X'01'), (0x50000002, 4, X'02'), (0x80000001, 5, X'03');
         INSERT INTO character_ownership(character_id, epoch)
         VALUES (0x50000001, 6), (0x50000002, 7);
         INSERT INTO players(object_id, account_id, name, canonical_name, slot, is_plussed)
         VALUES (0x50000001, 1, 'Monarch', 'monarch', 0, 1),
                (0x50000002, 1, 'Vassal', 'vassal', 1, 0);
         INSERT INTO house_ownership(object_id, house_id, owner_id, access_generation)
         VALUES (0x80000001, 42, 0x50000001, 8);
         INSERT INTO allegiance_nodes(character_id, account_id, patron_id, monarch_id,
                                      version, mutation_revision, payload)
         VALUES (0x50000001, 1, NULL, 0x50000001, 9, 10, X'04'),
                (0x50000002, 1, 0x50000001, 0x50000001, 11, 12, X'05');
         INSERT INTO allegiance_metadata(chat_room, monarch_id, version, mutation_revision, payload)
         VALUES (0x80000000, 0x50000001, 13, 14, X'06');",
    )
    .execute(&mut *initial)
    .await
    .unwrap();
    initial.commit().await.unwrap();

    let mut upgrade = connection.begin().await.unwrap();
    sqlx::raw_sql(include_str!(
        "../../migrations/0002_character_roster_retirement.sql"
    ))
    .execute(&mut *upgrade)
    .await
    .unwrap();
    upgrade.commit().await.unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, i64>("PRAGMA foreign_keys")
            .fetch_one(&mut connection)
            .await
            .unwrap(),
        1
    );
    connection.close().await.unwrap();

    let mut connection = SqliteConnection::connect_with(&options).await.unwrap();
    let house: (i64, i64, i64) =
        sqlx::query_as("SELECT owner_id, house_id, access_generation FROM house_ownership")
            .fetch_one(&mut connection)
            .await
            .unwrap();
    assert_eq!(house, (0x50000001, 42, 8));

    let membership: Vec<(i64, Option<i64>, i64)> = sqlx::query_as(
        "SELECT character_id, patron_id, monarch_id FROM allegiance_nodes ORDER BY character_id",
    )
    .fetch_all(&mut connection)
    .await
    .unwrap();
    assert_eq!(
        membership,
        [
            (0x50000001, None, 0x50000001),
            (0x50000002, Some(0x50000001), 0x50000001),
        ]
    );
    let metadata: (i64, i64, i64, Vec<u8>) = sqlx::query_as(
        "SELECT monarch_id, chat_room, mutation_revision, payload FROM allegiance_metadata",
    )
    .fetch_one(&mut connection)
    .await
    .unwrap();
    assert_eq!(metadata, (0x50000001, 0x80000000, 14, vec![6]));

    let roster: (String, bool, Option<i64>, i64, bool) = sqlx::query_as(
        "SELECT name, is_plussed, delete_at, roster_revision, retired
         FROM players WHERE object_id = 0x50000001",
    )
    .fetch_one(&mut connection)
    .await
    .unwrap();
    assert_eq!(roster, ("Monarch".into(), true, None, 0, false));
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM pragma_foreign_key_check")
            .fetch_one(&mut connection)
            .await
            .unwrap(),
        0
    );

    for invalid_reference in [
        "UPDATE house_ownership SET owner_id = 0x50000003 WHERE house_id = 42",
        "INSERT INTO allegiance_nodes(character_id, account_id, patron_id, monarch_id,
                                      version, mutation_revision, payload)
         VALUES (0x50000003, 1, NULL, 0x50000003, 1, 1, X'01')",
        "DELETE FROM players WHERE object_id = 0x50000001",
    ] {
        let error = sqlx::query(invalid_reference)
            .execute(&mut connection)
            .await
            .expect_err("the migrated schema must reject a broken player reference");
        assert!(
            error
                .as_database_error()
                .is_some_and(|error| error.is_foreign_key_violation()),
            "{error}"
        );
    }
}

#[tokio::test]
async fn durable_keys_backfill_legacy_snapshots_without_rewriting_membership() {
    let cluster = Cluster::start();
    let opts = SqliteConnectOptions::from_str(&cluster.url())
        .unwrap()
        .create_if_missing(true)
        .foreign_keys(true);
    let mut db = SqliteConnection::connect_with(&opts).await.unwrap();
    for sql in [
        include_str!("../../migrations/0001_native_storage.sql"),
        include_str!("../../migrations/0002_character_roster_retirement.sql"),
        "INSERT INTO entity_snapshots(object_id,version,payload) VALUES(0x50000001,5,X'AA'),(0x80000001,7,X'BB');",
        include_str!("../../migrations/0003_durable_object_guids.sql"),
    ] {
        sqlx::raw_sql(sql).execute(&mut db).await.unwrap();
    }
    db.close().await.unwrap();
    let store = bace_db_sqlite::SqliteStore::connect(&cluster.url(), 2)
        .await
        .unwrap();
    for (alias, version, payload) in [(0x50000001, 5, 0xAA), (0x80000001, 7, 0xBB)] {
        let identity = store
            .identity_for_alias(bace_types::EntityId(alias))
            .await
            .unwrap()
            .unwrap();
        assert!(identity.guid.is_durable());
        assert_eq!(
            store.identity_for_guid(identity.guid).await.unwrap(),
            Some(identity)
        );
        let saved = store.load_identity(identity).await.unwrap().unwrap();
        assert_eq!(saved.persisted_version, version);
        assert_eq!(saved.bytes, [payload]);
    }
    store.close().await;
}
