mod deltas;
mod segments;
mod staff_storage;
use super::*;
use crate::tests::Fault;
use bace_persistence::{OperationOutcome, OwnershipState, SaveSnapshot};
fn row(id: u32, expected: i64) -> SaveSnapshot {
    SaveSnapshot {
        object_id: id,
        expected_version: expected,
        mutation_revision: (expected + 1) as u64,
        bytes: vec![id as u8, expected as u8],
    }
}

#[test]
fn failed_partial_transaction_never_publishes_rows_or_receipt() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = GameDatabase::create(&dir.path().join("db"), Limits::default()).unwrap();
    db.transaction(|tx| tx.save_batch(&[row(2, 0)])).unwrap();
    assert!(
        db.transaction(|tx| {
            assert!(tx.valuable("trade", &[row(1, 0), row(2, 0)]).is_err());
            Ok(())
        })
        .is_err()
    );
    drop(db);
    let mut db = GameDatabase::open(&dir.path().join("db"), Limits::default()).unwrap();
    db.transaction(|tx| {
        assert!(tx.load(1)?.is_none());
        assert!(tx.resolve_operation("trade")?.is_none());
        assert_eq!(tx.load(2)?.unwrap().persisted_version, 1);
        Ok(())
    })
    .unwrap();
}

#[test]
fn lost_reply_and_torn_group_resolve_all_or_none_before_retry() {
    for fault in [Fault::NoSpace, Fault::Sync, Fault::LostAck] {
        let d = tempfile::tempdir().unwrap();
        let mut db = GameDatabase::create(&d.path().join("db"), Limits::default()).unwrap();
        db.transaction(|tx| tx.save_batch(&[row(1, 0), row(2, 0)]))
            .unwrap();
        db.checkpoint().unwrap();
        db.0.fault = Some(fault);
        let transfer = |tx: &mut Transaction<'_>| tx.valuable("trade", &[row(1, 1), row(2, 1)]);
        assert!(matches!(db.transaction(transfer), Err(Error::Uncertain(_))));
        assert!(matches!(db.transaction(transfer), Err(Error::Poisoned)));
        drop(db);
        let mut db = GameDatabase::open(&d.path().join("db"), Limits::default()).unwrap();
        let applied = db
            .transaction(|tx| Ok(tx.resolve_operation("trade")?.is_some()))
            .unwrap();
        if fault == Fault::NoSpace {
            assert!(!applied)
        }
        if fault == Fault::LostAck {
            assert!(applied)
        }
        for id in [1, 2] {
            let actual = db.transaction(|tx| tx.load(id)).unwrap().unwrap();
            assert_eq!(actual.persisted_version, 1 + i64::from(applied));
            assert_eq!(actual.bytes, row(id, i64::from(applied)).bytes);
        }
        assert_eq!(
            db.transaction(transfer).unwrap() == OperationOutcome::AlreadyCommitted,
            applied
        );
        assert_eq!(
            db.transaction(transfer).unwrap(),
            OperationOutcome::AlreadyCommitted
        );
        assert!(matches!(
            db.transaction(|tx| tx.valuable("trade", &[row(1, 2)])),
            Err(Error::OperationMismatch)
        ));
    }
}

#[test]
fn world_epoch_fences_all_states_with_one_write() {
    let d = tempfile::tempdir().unwrap();
    let mut db = GameDatabase::create(&d.path().join("db"), Limits::default()).unwrap();
    let leases = db
        .transaction(|tx| {
            tx.recover_leases()?;
            let mut leases = Vec::new();
            for id in 1..=4 {
                let mut l = tx.create_owned_character(&row(id, 0))?;
                if id > 1 {
                    l = tx.begin_login(l)?.lease;
                }
                if id > 2 {
                    l = tx.finish_login_receipt(l)?.lease;
                }
                if id > 3 {
                    l = tx.begin_logout(l)?;
                }
                leases.push(l);
            }
            Ok(leases)
        })
        .unwrap();
    db.checkpoint().unwrap();
    drop(db);
    let mut db = GameDatabase::open(&d.path().join("db"), Limits::default()).unwrap();
    assert_eq!(db.transaction(|tx| tx.recover_leases()).unwrap(), 4);
    drop(db);
    let mut db = GameDatabase::open(&d.path().join("db"), Limits::default()).unwrap();
    for stale in leases {
        let current = db
            .transaction(|tx| tx.character_lease(stale.character_id))
            .unwrap()
            .unwrap();
        assert_eq!(current.state, OwnershipState::Offline);
        assert_eq!(current.epoch, stale.epoch + 1);
        assert!(db.transaction(|tx| tx.check_lease(stale)).is_err());
        db.transaction(|tx| tx.begin_login(current)).unwrap();
    }
}

#[test]
fn blocked_checkpoint_preserves_fresh_updates_and_bounds_writes() {
    let dir = tempfile::tempdir().unwrap();
    let limits = Limits {
        checkpoint_bytes: 1,
        ..Limits::default()
    };
    let mut db = GameDatabase::create(&dir.path().join("db"), limits).unwrap();
    let (release, gate) = std::sync::mpsc::channel();
    db.0.gate = Some(gate);
    db.transaction(|tx| tx.save_batch(&[row(1, 0), row(2, 0)]))
        .unwrap();
    db.transaction(|tx| tx.save_batch(&[row(1, 1), row(3, 0)]))
        .unwrap();
    assert!(matches!(
        db.transaction(|tx| tx.save_batch(&[row(1, 2)])),
        Err(Error::Full)
    ));
    assert_eq!(
        db.transaction(|tx| tx.load(1)).unwrap().unwrap().bytes,
        row(1, 1).bytes
    );
    release.send(()).unwrap();
    db.checkpoint().unwrap();
    drop(db);
    let mut db = GameDatabase::open(&dir.path().join("db"), limits).unwrap();
    for (id, v) in [(1, 1), (2, 0), (3, 0)] {
        assert_eq!(
            db.transaction(|tx| tx.load(id)).unwrap().unwrap().bytes,
            row(id, v).bytes
        );
    }
    drop(db);
    let file = dir.path().join("db").join("current.journal");
    let mut bytes = std::fs::read(&file).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    std::fs::write(file, bytes).unwrap();
    assert!(GameDatabase::open(&dir.path().join("db"), limits).is_err());
}

#[test]
fn interrupted_checkpoint_replays_the_exact_committed_transfer() {
    const PATH: &str = "BACE_CHECKPOINT_CRASH_FIXTURE";
    if let Some(path) = std::env::var_os(PATH) {
        let mut db = GameDatabase::create(Path::new(&path), Limits::default()).unwrap();
        db.transaction(|tx| tx.save_batch(&[row(1, 0), row(2, 0)]))
            .unwrap();
        db.checkpoint().unwrap();
        db.transaction(|tx| tx.valuable("transfer", &[row(1, 1), row(2, 1)]))
            .unwrap();
        db.0.fault = Some(if std::env::var_os("BACE_GAME_AFTER_RENAME").is_some() {
            Fault::AfterHead
        } else {
            Fault::BeforeHead
        });
        db.checkpoint().unwrap();
        panic!("fault injection missed the publication boundary");
    }
    for after in [false, true] {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("db");
        let mut child = std::process::Command::new(std::env::current_exe().unwrap());
        child
            .args([
                "--exact",
                "game::tests::interrupted_checkpoint_replays_the_exact_committed_transfer",
            ])
            .env(PATH, &path)
            .env_remove("BACE_GAME_AFTER_RENAME");
        if after {
            child.env("BACE_GAME_AFTER_RENAME", "1");
        }
        let output = child.output().unwrap();
        assert_eq!(output.status.code(), Some(75), "{output:?}");
        let mut db = GameDatabase::open(&path, Limits::default()).unwrap();
        assert_eq!(db.0.generation, if after { 3 } else { 2 });
        db.transaction(|tx| {
            assert_eq!(
                tx.valuable("transfer", &[row(1, 1), row(2, 1)])?,
                OperationOutcome::AlreadyCommitted
            );
            for id in [1, 2] {
                let current = tx.load(id)?.unwrap();
                assert_eq!(current.persisted_version, 2);
                assert_eq!(current.bytes, row(id, 1).bytes);
            }
            Ok(())
        })
        .unwrap();
    }
}

#[tokio::test]
async fn world_verification_reads_only_published_epochs_during_a_stalled_sync() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = GameDatabase::create(&dir.path().join("db"), Limits::default()).unwrap();
    let first = db.transaction(|tx| tx.begin_world()).unwrap();
    let (ready, waiting) = std::sync::mpsc::channel();
    let (release, gate) = std::sync::mpsc::channel();
    db.0.sync_gate = Some((ready, gate));
    let game = GameHandle::new(db);
    let writer = game.clone();
    let commit = tokio::spawn(async move { writer.call(|tx| tx.begin_world()).await });
    tokio::task::spawn_blocking(move || waiting.recv().unwrap())
        .await
        .unwrap();
    let verifier = game.reserved();
    tokio::time::timeout(
        std::time::Duration::from_secs(1),
        verifier.check_world(first),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(matches!(
        verifier.check_world(first + 1).await,
        Err(Error::OwnershipConflict)
    ));
    release.send(()).unwrap();
    let second = commit.await.unwrap().unwrap();
    assert!(matches!(
        verifier.check_world(first).await,
        Err(Error::OwnershipConflict)
    ));
    verifier.check_world(second).await.unwrap();
    game.close().await.unwrap();
    assert!(matches!(
        verifier.check_world(second).await,
        Err(Error::Poisoned)
    ));
}
mod groups;
