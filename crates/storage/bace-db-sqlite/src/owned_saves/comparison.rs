//! Experiment only. The public SQLite writer always commits one request.
use super::*;
use bace_db_journal::{Journal, Limits, Seed, group_prefix};
use bace_persistence::{SaveSnapshot, StoredAggregate};
use bace_types::{EntityId, ObjectGuid, ObjectIdentity};
use std::path::Path;
mod entry;
mod lifecycle;
mod measurements;
mod portable;
mod workload;

async fn grouped(
    store: &SqliteStore,
    group: &[OwnedSaveBatch],
) -> Result<Vec<Result<Vec<SaveAck>, StoreError>>, StoreError> {
    if group.is_empty() || group_prefix(group, 64).ok() != Some(group.len()) {
        return Err(StoreError::Invalid("group size or overlapping owners"));
    }
    if let [batch] = group {
        return match store.save_owned_batch(batch).await {
            Ok(acks) => Ok(vec![Ok(acks)]),
            Err(
                e @ (StoreError::Invalid(_)
                | StoreError::Conflict(_)
                | StoreError::OwnershipConflict),
            ) => Ok(vec![Err(e)]),
            Err(e) => Err(e),
        };
    }
    let (_turn, mut connection) = store.player_writer().await?;
    let mut tx = connection.begin_with("BEGIN IMMEDIATE").await?;
    let mut results = Vec::with_capacity(group.len());
    for batch in group {
        let guards = match Guards::new(batch) {
            Ok(guards) => guards,
            Err(e) => {
                results.push(Err(e));
                continue;
            }
        };
        let mut point = tx.begin().await?;
        match guards.write(&mut point, batch).await {
            Ok(acks) => {
                point.commit().await?;
                results.push(Ok(acks))
            }
            Err(
                e @ (StoreError::Invalid(_)
                | StoreError::Conflict(_)
                | StoreError::OwnershipConflict),
            ) => {
                point.rollback().await?;
                results.push(Err(e));
            }
            Err(e) => return Err(e),
        }
    }
    tx.commit().await.map_err(crate::store::commit_error)?;
    Ok(results)
}

async fn sqlite(root: &Path) -> SqliteStore {
    SqliteStore::connect(
        &format!("sqlite://{}", root.join("probe.sqlite3").display()),
        1,
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn independent_owners_match_sqlite_after_rejection_checkpoint_and_restart() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("journal");
    let seeds = workload::fixture(12);
    let db = workload::initialize(temp.path(), &seeds).await;
    let mut journal = Journal::create(&path, seeds.clone(), Limits::default()).unwrap();
    let mut requests = workload::wave(12, 0);
    // The first player's valid update precedes its stale child. The SQLite
    // savepoint must undo that first row without affecting adjacent owners.
    requests[0].snapshots[1].expected_version = 2;
    requests[2].leases[0].epoch = 0;
    requests[3].actor_identity = requests[1].actor_identity;
    requests[4].participants.remove(1);
    requests[5].snapshots[0].bytes[53] ^= 1;
    let duplicate = requests[6].leases[0].character_id;
    requests[6].participants.push(duplicate);
    requests[8].item_identities[0].guid = ObjectGuid(1);
    let actual = journal.commit_group(&requests).unwrap();
    let expected = grouped(&db, &requests).await.unwrap();
    for (i, (a, b)) in actual.into_iter().zip(expected).enumerate() {
        assert_eq!(a.is_ok(), matches!(i, 1 | 7 | 9 | 10 | 11), "owner {i}");
        assert_eq!(a.ok(), b.ok(), "owner {i}");
    }
    journal.checkpoint().unwrap();
    let mut next = workload::wave(12, 1);
    let one = next.remove(1);
    let valid = std::slice::from_ref(&one);
    let first = journal.commit_group(valid).unwrap().pop().unwrap().unwrap();
    assert_eq!(first, db.save_owned_batch(&one).await.unwrap());
    assert!(journal.commit_group(valid).unwrap()[0].is_err());
    assert!(db.save_owned_batch(&one).await.is_err());
    db.close().await;
    drop(journal);
    let db = sqlite(temp.path()).await;
    let mut journal = Journal::open(&path, Limits::default()).unwrap();
    assert_eq!(journal.resolve_owned_batch(&one).unwrap(), Some(first));
    assert_eq!(
        journal.resolve_owned_batch(&one).unwrap(),
        db.resolve_owned_batch(&one).await.unwrap()
    );
    for seed in seeds {
        let id = seed.aggregate.object_id;
        assert_eq!(journal.load(id).unwrap(), db.load(id).await.unwrap());
    }
    db.close().await;
}

#[tokio::test]
async fn item_only_writes_preserve_ancestors_and_reject_placement_drift() {
    use bace_storage_codec::{ItemPlacementV2, ItemSaveV5};
    let temp = tempfile::tempdir().unwrap();
    let seeds = workload::fixture(1);
    let db = workload::initialize(temp.path(), &seeds).await;
    let mut journal = Journal::create(
        &temp.path().join("journal"),
        seeds.clone(),
        Limits::default(),
    )
    .unwrap();
    let mut request = workload::wave(1, 0).pop().unwrap();
    request.snapshots.remove(0);
    let mut misplaced = request.clone();
    let mut item = ItemSaveV5::decode(&request.snapshots[0].bytes).unwrap();
    item.placement = ItemPlacementV2::Removed;
    misplaced.snapshots[0].bytes = item.encode().unwrap();
    assert!(db.save_owned_batch(&misplaced).await.is_err());
    assert!(journal.commit_group(&[misplaced]).unwrap()[0].is_err());
    assert_eq!(journal.stats().commits, 0);
    let result = journal
        .commit_group(std::slice::from_ref(&request))
        .unwrap()
        .remove(0)
        .unwrap();
    assert_eq!(result, db.save_owned_batch(&request).await.unwrap());
    assert_eq!(result.len(), 1);
    let mut mixed = workload::wave(1, 0).remove(0);
    assert!(journal.resolve_owned_batch(&mixed).is_err());
    assert!(db.resolve_owned_batch(&mixed).await.is_err());
    mixed.snapshots[1].expected_version = 2;
    assert_eq!(journal.resolve_owned_batch(&mixed).unwrap(), None);
    for seed in seeds.iter().take(2) {
        let id = seed.aggregate.object_id;
        assert_eq!(journal.load(id).unwrap(), Some(seed.aggregate.clone()));
        assert_eq!(db.load(id).await.unwrap(), Some(seed.aggregate.clone()));
    }
    db.close().await;
}

#[tokio::test]
async fn sql_failure_aborts_even_a_released_owner_savepoint() {
    let temp = tempfile::tempdir().unwrap();
    let seeds = workload::fixture(2);
    let db = workload::initialize(temp.path(), &seeds).await;
    let requests = workload::wave(2, 0);
    let fail_on = requests[1].snapshots[0].object_id;
    sqlx::query(&format!(
        "CREATE TRIGGER fail_second BEFORE UPDATE ON entity_snapshots WHEN NEW.object_id={fail_on}
         BEGIN SELECT RAISE(ABORT,'injected SQL failure'); END"
    ))
    .execute(&db.pool)
    .await
    .unwrap();
    assert!(matches!(
        grouped(&db, &requests).await,
        Err(StoreError::Sql(_))
    ));
    for seed in seeds {
        assert_eq!(
            db.load(seed.aggregate.object_id).await.unwrap(),
            Some(seed.aggregate)
        );
    }
    db.close().await;
}

#[tokio::test]
async fn fresh_journal_and_sqlite_agree_on_epochs_login_counts_and_final_save() {
    let dir = tempfile::tempdir().unwrap();
    let db = sqlite(dir.path()).await;
    db.migrate().await.unwrap();
    let path = dir.path().join("players");
    let mut j = Journal::create_players(&path, Limits::default()).unwrap();
    let seed = workload::fixture(1).remove(0);
    let id = seed.aggregate.object_id;
    let snapshot = SaveSnapshot {
        object_id: id,
        expected_version: 0,
        mutation_revision: 1,
        bytes: seed.aggregate.bytes,
    };
    let mut offline = db.create_owned_character(&snapshot).await.unwrap();
    let identity = ObjectIdentity {
        alias: EntityId(id),
        guid: seed.guid,
    };
    assert_eq!(
        j.create_character(identity, snapshot.bytes).unwrap(),
        offline
    );
    for i in 0..3 {
        let load = db.begin_login(offline).await.unwrap();
        assert_eq!(j.begin_login(offline).unwrap(), load.lease);
        assert_eq!(j.load_owner(load.lease).unwrap(), [load.snapshot]);
        assert!(j.begin_login(offline).is_err());
        if i == 0 {
            offline = db.abort_loading(load.lease).await.unwrap();
            assert_eq!(j.abort_loading(load.lease).unwrap(), offline);
            continue;
        }
        let receipt = db.finish_login_receipt(load.lease).await.unwrap();
        assert_eq!(j.finish_login_receipt(load.lease).unwrap(), receipt);
        assert_eq!(receipt.total_logins, i);
        j.checkpoint().unwrap();
        drop(j);
        j = Journal::open(&path, Limits::default()).unwrap();
        assert_eq!(j.online_login_receipt(receipt.lease).unwrap(), receipt);
        let logging_out = db.begin_logout(receipt.lease).await.unwrap();
        assert_eq!(j.begin_logout(receipt.lease).unwrap(), logging_out);
        let row = workload::wave(1, i - 1).remove(0).snapshots.remove(0);
        let result = db.finish_logout(logging_out, &row).await.unwrap();
        assert_eq!(j.finish_logout(logging_out, row).unwrap(), result);
        assert_eq!(j.load(id).unwrap(), db.load(id).await.unwrap());
        offline = result.0;
    }
    db.close().await;
}
mod database;
mod names;
mod scale;
