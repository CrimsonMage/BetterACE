use super::*;
use bace_persistence::OwnedSaveBatch;

fn seed(db: &mut GameDatabase, n: u32) -> Vec<OwnedSaveBatch> {
    db.transaction(|tx| {
        (1..=n)
            .map(|id| {
                let lease = tx.create_owned_character(&row(id, 0))?;
                let item = id + 100;
                tx.save_batch(&[row(item, 0)])?;
                tx.attach(
                    item,
                    bace_persistence::DurableItemPlace::Contained {
                        container: id,
                        slot: 0,
                        pack_slot: false,
                        equipped: 0,
                    },
                )?;
                Ok(OwnedSaveBatch {
                    leases: vec![lease],
                    participants: vec![id, item],
                    actor_identity: Some(tx.identity(id)?),
                    item_identities: vec![tx.identity(item)?],
                    snapshots: vec![row(id, 1), row(item, 1)],
                })
            })
            .collect()
    })
    .unwrap()
}

#[test]
fn one_sync_isolates_stale_child_lease_and_identity_then_replays_exactly() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("db");
    let mut db = GameDatabase::create(&path, Limits::default()).unwrap();
    let valid = seed(&mut db, 16);
    let mut requests = valid.clone();
    requests[1].snapshots[1].expected_version = 2;
    requests[2].leases[0].epoch += 1;
    requests[3].actor_identity = valid[4].actor_identity;
    requests[4].item_identities = valid[5].item_identities.clone();
    // Try saving a contained item alone, omitting its leased parent.
    requests[5].participants.remove(0);
    requests[5].snapshots.remove(0);
    requests[5].leases.clear();
    requests[5].actor_identity = None;
    let syncs = db.stats().syncs;
    let results = db.transaction(|tx| tx.routine_group(&requests)).unwrap();
    assert_eq!(db.stats().syncs, syncs + 1);
    assert_eq!(results.len(), 16);
    for (i, r) in results.iter().enumerate() {
        assert_eq!(r.is_ok(), !(1..=5).contains(&i));
    }
    assert!(matches!(results[1], Err(Error::Conflict(102))));
    assert!(matches!(
        results[5],
        Err(Error::Invalid("missing ancestor"))
    ));
    let rejected = db.transaction(|tx| tx.routine_group(&requests)).unwrap();
    assert!(rejected.iter().all(Result::is_err));
    assert_eq!(db.stats().syncs, syncs + 1);
    for _ in 0..2 {
        drop(db);
        db = GameDatabase::open(&path, Limits::default()).unwrap();
        for (batch, result) in valid.iter().zip(&results) {
            let ack = db.transaction(|tx| tx.resolve_owned_batch(batch)).unwrap();
            assert_eq!(ack.as_ref(), result.as_ref().ok());
            for s in &batch.snapshots {
                let stored = db.transaction(|tx| tx.load(s.object_id)).unwrap().unwrap();
                assert_eq!(
                    stored.bytes,
                    row(s.object_id, i64::from(result.is_ok())).bytes
                );
            }
        }
        db.checkpoint().unwrap();
    }
}

#[test]
fn torn_frame_sync_failure_and_lost_ack_require_recovery_for_every_owner() {
    for fault in [Fault::NoSpace, Fault::Sync, Fault::LostAck] {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("db");
        let mut db = GameDatabase::create(&path, Limits::default()).unwrap();
        let requests = seed(&mut db, 16);
        db.checkpoint().unwrap();
        db.0.fault = Some(fault);
        assert!(matches!(
            db.transaction(|tx| tx.routine_group(&requests)),
            Err(Error::Uncertain(_))
        ));
        assert!(matches!(
            db.transaction(|tx| tx.routine_group(&requests)),
            Err(Error::Poisoned)
        ));
        drop(db);
        let mut db = GameDatabase::open(&path, Limits::default()).unwrap();
        let states: Vec<_> = requests
            .iter()
            .map(|b| {
                db.transaction(|tx| tx.resolve_owned_batch(b))
                    .unwrap()
                    .is_some()
            })
            .collect();
        assert!(states.iter().all(|s| *s == states[0]));
        if fault == Fault::NoSpace {
            assert!(!states[0]);
        }
        if fault == Fault::LostAck {
            assert!(states[0]);
        }
        if !states[0] {
            assert!(
                db.transaction(|tx| tx.routine_group(&requests))
                    .unwrap()
                    .iter()
                    .all(Result::is_ok)
            );
        }
        for b in &requests {
            assert!(
                db.transaction(|tx| tx.resolve_owned_batch(b))
                    .unwrap()
                    .is_some()
            );
        }
    }
}

#[test]
fn prefix_stops_on_count_clean_ancestor_or_byte_limit_and_rejects_bypass() {
    let d = tempfile::tempdir().unwrap();
    let mut db = GameDatabase::create(&d.path().join("db"), Limits::default()).unwrap();
    let mut requests = seed(&mut db, 17);
    assert_eq!(routine_prefix(requests.iter()), 16);
    assert!(db.transaction(|tx| tx.routine_group(&requests)).is_err());
    requests.truncate(3);
    requests[0].participants.push(900);
    requests[1].participants.push(900);
    assert_eq!(routine_prefix(requests.iter()), 1);
    assert!(db.transaction(|tx| tx.routine_group(&requests)).is_err());
    requests[1].participants.pop();
    requests[0].snapshots[0].bytes = vec![0; (1 << 20) - 2];
    assert_eq!(routine_prefix(requests.iter()), 1);
    requests[0].snapshots[0].bytes.push(1);
    assert_eq!(routine_prefix(requests.iter()), 0);
    assert!(db.transaction(|tx| tx.routine_group(&requests)).is_err());
    assert_eq!(db.transaction(|tx| tx.version(1)).unwrap(), 1);
}

#[tokio::test]
async fn stalled_group_never_acknowledges_early_and_cancellation_cannot_overtake_it() {
    let d = tempfile::tempdir().unwrap();
    let mut db = GameDatabase::create(&d.path().join("db"), Limits::default()).unwrap();
    let requests = seed(&mut db, 2);
    let (ready, waiting) = std::sync::mpsc::channel();
    let (release, gate) = std::sync::mpsc::channel();
    db.0.sync_gate = Some((ready, gate));
    let handle = GameHandle::new(db);
    let writer = handle.reserved();
    let input = requests.clone();
    let job = tokio::spawn(async move { writer.save_routine_group(input).await });
    tokio::task::spawn_blocking(move || {
        waiting
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap()
    })
    .await
    .unwrap();
    assert!(!job.is_finished());
    job.abort();
    assert!(job.await.unwrap_err().is_cancelled());
    let reader = handle.clone();
    let read = tokio::spawn(async move {
        reader
            .call(move |tx| {
                for b in &requests {
                    assert!(tx.resolve_owned_batch(b)?.is_some());
                }
                Ok(())
            })
            .await
    });
    tokio::task::yield_now().await;
    assert!(!read.is_finished());
    release.send(()).unwrap();
    read.await.unwrap().unwrap();
    handle.close().await.unwrap();
}

#[test]
fn blocked_checkpoint_applies_backpressure_to_whole_group_then_recovers() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("db");
    let limits = Limits {
        checkpoint_bytes: 1,
        ..Default::default()
    };
    let mut db = GameDatabase::create(&path, limits).unwrap();
    let (release, gate) = std::sync::mpsc::channel();
    db.0.gate = Some(gate);
    let first = seed(&mut db, 16);
    let mut next = first.clone();
    for s in next.iter_mut().flat_map(|b| &mut b.snapshots) {
        *s = row(s.object_id, 2);
    }
    assert!(
        db.transaction(|tx| tx.routine_group(&first))
            .unwrap()
            .iter()
            .all(Result::is_ok)
    );
    assert!(matches!(
        db.transaction(|tx| tx.routine_group(&next)),
        Err(Error::Full)
    ));
    for b in &next {
        assert!(
            db.transaction(|tx| tx.resolve_owned_batch(b))
                .unwrap()
                .is_none()
        );
    }
    release.send(()).unwrap();
    db.checkpoint().unwrap();
    assert!(
        db.transaction(|tx| tx.routine_group(&next))
            .unwrap()
            .iter()
            .all(Result::is_ok)
    );
    drop(db);
    let mut db = GameDatabase::open(&path, limits).unwrap();
    for b in &next {
        assert!(
            db.transaction(|tx| tx.resolve_owned_batch(b))
                .unwrap()
                .is_some()
        );
    }
}

#[tokio::test]
async fn reserved_handle_honors_smaller_owner_limit() {
    let d = tempfile::tempdir().unwrap();
    let limits = Limits {
        owners: 2,
        ..Limits::default()
    };
    let mut db = GameDatabase::create(&d.path().join("db"), limits).unwrap();
    let mut requests = seed(&mut db, 3);
    let writer = GameHandle::new(db).reserved();
    assert!(matches!(
        writer.save_routine_group(requests.clone()).await,
        Err(Error::Invalid(_))
    ));
    requests.pop();
    assert!(
        writer
            .save_routine_group(requests)
            .await
            .unwrap()
            .iter()
            .all(Result::is_ok)
    );
    writer.close().await.unwrap();
}

#[tokio::test]
async fn point_reads_see_committed_rows_through_a_632ms_save_barrier() {
    use std::time::Duration;
    let d = tempfile::tempdir().unwrap();
    let mut db = GameDatabase::create(
        &d.path().join("db"),
        Limits {
            checkpoint_bytes: 1 << 20,
            ..Default::default()
        },
    )
    .unwrap();
    let requests = seed(&mut db, 2);
    db.transaction(|tx| Ok(super::staff_storage::player(tx, 1)))
        .unwrap();
    let (ready, waiting) = std::sync::mpsc::channel();
    let (release, gate) = std::sync::mpsc::channel();
    db.0.sync_gate = Some((ready, gate));
    let game = GameHandle::new(db);
    let writer = game.reserved();
    let job = tokio::spawn(async move { writer.save_routine_group(requests).await });
    tokio::task::spawn_blocking(move || waiting.recv_timeout(Duration::from_secs(5)).unwrap())
        .await
        .unwrap();
    let start = std::time::Instant::now();
    tokio::time::timeout(Duration::from_millis(250), async {
        assert_eq!(
            game.load_snapshot(1)
                .await
                .unwrap()
                .unwrap()
                .persisted_version,
            1
        );
        let name = bace_auth::AccountName::parse("placement1").unwrap();
        assert!(game.lookup_account(&name).await.unwrap().is_some());
    })
    .await
    .unwrap();
    eprintln!(
        "Two point reads during stalled save took {:?}",
        start.elapsed()
    );
    tokio::time::sleep(Duration::from_millis(632)).await;
    assert!(!job.is_finished());
    release.send(()).unwrap();
    assert!(job.await.unwrap().unwrap().iter().all(Result::is_ok));
    assert_eq!(
        game.load_snapshot(1)
            .await
            .unwrap()
            .unwrap()
            .persisted_version,
        2
    );
    assert!(game.stats().await.unwrap().longest_tail_sync >= Duration::from_millis(600));
    game.close().await.unwrap();
    assert!(game.load_snapshot(1).await.is_err());
}

#[tokio::test]
async fn point_reads_wait_for_account_publication_and_fail_closed_on_uncertain_save() {
    use std::time::Duration;
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("db");
    let limits = Limits {
        checkpoint_bytes: 1 << 20,
        ..Default::default()
    };
    let mut db = GameDatabase::create(&path, limits).unwrap();
    let requests = seed(&mut db, 2);
    let (ready, waiting) = std::sync::mpsc::channel();
    let (release, gate) = std::sync::mpsc::channel();
    db.0.sync_gate = Some((ready, gate));
    let game = GameHandle::new(db);
    let admin = game.clone();
    let job = tokio::spawn(async move {
        admin
            .call(|tx| Ok(super::staff_storage::player(tx, 1)))
            .await
    });
    tokio::task::spawn_blocking(move || waiting.recv_timeout(Duration::from_secs(5)).unwrap())
        .await
        .unwrap();
    let name = bace_auth::AccountName::parse("placement1").unwrap();
    assert!(
        tokio::time::timeout(Duration::from_millis(25), game.lookup_account(&name))
            .await
            .is_err()
    );
    release.send(()).unwrap();
    job.await.unwrap().unwrap();
    assert!(game.lookup_account(&name).await.unwrap().is_some());
    game.close().await.unwrap();

    let mut db = GameDatabase::open(&path, limits).unwrap();
    db.0.fault = Some(Fault::Sync);
    let game = GameHandle::new(db);
    assert!(matches!(
        game.save_routine_group(requests).await,
        Err(Error::Uncertain(_))
    ));
    assert!(matches!(game.load_snapshot(1).await, Err(Error::Poisoned)));
    assert!(matches!(
        game.lookup_account(&name).await,
        Err(Error::Poisoned)
    ));
}
