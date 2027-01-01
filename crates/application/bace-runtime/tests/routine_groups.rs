use bace_persistence::{OperationOutcome, OwnedSaveBatch, SaveAck, SaveSnapshot};
use bace_runtime::saves::{
    SaveBackend, SaveFailure, SaveWorkerConfig, WriteOutcome, spawn_save_worker,
};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::time::Instant;

struct Writer {
    order: Arc<Mutex<Vec<Vec<u32>>>>,
    mode: Mode,
}
#[derive(Clone, Copy)]
enum Mode {
    Normal,
    Hang,
    Short,
    Uncertain,
}

fn batch(id: u32) -> OwnedSaveBatch {
    OwnedSaveBatch {
        leases: vec![],
        participants: vec![id],
        actor_identity: None,
        item_identities: vec![],
        snapshots: vec![SaveSnapshot {
            object_id: id,
            mutation_revision: 5,
            expected_version: 2,
            bytes: vec![1],
        }],
    }
}

impl SaveBackend for Writer {
    fn supports_routine_groups(&self) -> bool {
        true
    }
    async fn owned_group(
        &self,
        batches: Vec<OwnedSaveBatch>,
    ) -> Result<Vec<Result<Vec<SaveAck>, SaveFailure>>, SaveFailure> {
        self.order
            .lock()
            .unwrap()
            .push(batches.iter().map(|b| b.participants[0]).collect());
        match self.mode {
            Mode::Hang => std::future::pending().await,
            Mode::Short => Ok(vec![Ok(vec![])]),
            Mode::Uncertain => Err(SaveFailure::Storage {
                uncertain: true,
                message: "sync".into(),
            }),
            Mode::Normal => Ok(batches
                .iter()
                .map(|b| {
                    let object_id = b.participants[0];
                    if object_id == 3 {
                        Err(SaveFailure::Storage {
                            uncertain: false,
                            message: "stale".into(),
                        })
                    } else {
                        Ok(vec![SaveAck {
                            object_id,
                            mutation_revision: 5,
                            persisted_version: 3,
                        }])
                    }
                })
                .collect()),
        }
    }
    async fn owned_batch(&self, b: &OwnedSaveBatch) -> Result<Vec<SaveAck>, SaveFailure> {
        self.order.lock().unwrap().push(vec![b.participants[0]]);
        Ok(vec![SaveAck {
            object_id: b.participants[0],
            mutation_revision: 5,
            persisted_version: 3,
        }])
    }
    async fn routine(&self, _: &[SaveSnapshot]) -> Result<Vec<SaveAck>, SaveFailure> {
        panic!("unfenced")
    }
    async fn valuable(&self, _: &str, _: &[SaveSnapshot]) -> Result<OperationOutcome, SaveFailure> {
        panic!("wrong lane")
    }
}

#[tokio::test]
async fn drains_in_original_age_order_with_per_ticket_results_and_overlap_barrier() {
    let order = Arc::default();
    let worker = spawn_save_worker(
        Writer {
            order: Arc::clone(&order),
            mode: Mode::Normal,
        },
        SaveWorkerConfig {
            admission_per_turn: 32,
            ..Default::default()
        },
    )
    .unwrap();
    let now = Instant::now();
    let mut tickets = Vec::new();
    for id in (1..=20).rev() {
        let mut b = batch(id);
        if id == 1 || id == 4 {
            b.participants.push(900);
        }
        let since = now - Duration::from_secs(u64::from(30 - id));
        tickets.push((id, since, worker.handle.try_owned_batch(&b, since).unwrap()));
    }
    worker.handle.close();
    let summary = worker.task.await.unwrap();
    assert_eq!((summary.routine_completed, summary.failed), (19, 1));
    assert_eq!(
        *order.lock().unwrap(),
        vec![vec![1, 2, 3], (4..=19).collect(), vec![20]]
    );
    for (id, since, ticket) in tickets {
        let report = ticket.await.unwrap();
        assert_eq!(report.dirty_since, Some(since));
        assert!(report.started_late_by >= Duration::from_secs(5));
        if id == 3 {
            assert!(matches!(
                report.result,
                Err(SaveFailure::Storage {
                    uncertain: false,
                    ..
                })
            ));
        } else {
            let WriteOutcome::Routine(acks) = report.result.unwrap() else {
                panic!("wrong receipt")
            };
            assert_eq!(acks[0].object_id, id);
        }
    }
}

#[tokio::test]
async fn timeout_missing_reply_and_sync_uncertainty_cover_every_member() {
    for mode in [Mode::Hang, Mode::Short, Mode::Uncertain] {
        let worker = spawn_save_worker(
            Writer {
                order: Arc::default(),
                mode,
            },
            SaveWorkerConfig {
                operation_timeout: Duration::from_millis(30),
                ..Default::default()
            },
        )
        .unwrap();
        let since = Instant::now() - Duration::from_secs(8);
        let tickets: Vec<_> = (1..=8)
            .map(|id| worker.handle.try_owned_batch(&batch(id), since).unwrap())
            .collect();
        worker.handle.close();
        let summary = worker.task.await.unwrap();
        assert_eq!((summary.routine_completed, summary.failed), (0, 8));
        for ticket in tickets {
            let report = ticket.await.unwrap();
            assert_eq!(report.dirty_since, Some(since));
            assert!(matches!(
                report.result,
                Err(SaveFailure::Storage {
                    uncertain: true,
                    ..
                } | SaveFailure::Timeout)
            ));
        }
    }
}

#[tokio::test]
async fn reserved_cp05_worker_drains_default_wave_in_one_replayable_frame() {
    use bace_db_journal::{Limits, game::GameDatabase};
    use bace_db_sqlite::SqliteStore;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("metadata.db");
    let db = SqliteStore::connect(&format!("sqlite://{}", path.display()), 1)
        .await
        .unwrap()
        .with_player_journal()
        .await
        .unwrap();
    let mut requests = Vec::new();
    for id in 1..=8 {
        let mut b = batch(id);
        let lease = db
            .create_owned_character(&SaveSnapshot {
                object_id: id,
                mutation_revision: 1,
                expected_version: 0,
                bytes: vec![0],
            })
            .await
            .unwrap();
        b.leases.push(lease);
        b.snapshots[0].expected_version = if id == 3 { 2 } else { 1 };
        requests.push(b);
    }
    let reserved = db.reserved_writer(Duration::from_secs(5)).await.unwrap();
    let worker = spawn_save_worker(reserved, SaveWorkerConfig::default()).unwrap();
    let age = Instant::now() - Duration::from_secs(6);
    let tickets: Vec<_> = requests
        .iter()
        .map(|b| worker.handle.try_owned_batch(b, age).unwrap())
        .collect();
    worker.handle.close();
    let summary = worker.task.await.unwrap();
    assert_eq!((summary.routine_completed, summary.failed), (7, 1));
    for (b, ticket) in requests.iter().zip(tickets) {
        let report = ticket.await.unwrap();
        assert_eq!(report.dirty_since, Some(age));
        if b.participants[0] == 3 {
            assert!(matches!(
                report.result,
                Err(SaveFailure::Storage {
                    uncertain: false,
                    ..
                })
            ));
        } else {
            let WriteOutcome::Routine(acks) = report.result.unwrap() else {
                panic!("wrong receipt")
            };
            assert_eq!(db.resolve_owned_batch(b).await.unwrap(), Some(acks));
        }
    }
    db.drain_player_journal().await.unwrap();
    db.close().await;
    let mut reopened =
        GameDatabase::open(&dir.path().join("metadata.db.players"), Limits::default()).unwrap();
    // Eight independent creations and one frame for all seven valid updates.
    assert_eq!(reopened.stats().replayed, 9);
    for id in 1..=8 {
        let record = reopened.transaction(|tx| tx.load(id)).unwrap().unwrap();
        assert_eq!(record.persisted_version, if id == 3 { 1 } else { 2 });
        assert_eq!(record.bytes, [u8::from(id != 3)]);
    }
}
