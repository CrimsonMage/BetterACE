//! Common read-only subset. Skip login transitions and repairs on both sides.
//! SQLite gets a single indexed recursive statement and a consistent snapshot.
use super::*;
use sqlx::Row;
use std::{
    sync::mpsc::{self, Receiver, SyncSender},
    thread,
    time::Instant,
};

pub(super) async fn probe(
    journal: Option<&mut Journal>,
    db: Option<&SqliteStore>,
    batch: &OwnedSaveBatch,
) -> u128 {
    let lease = batch.leases[0];
    let start = Instant::now();
    let rows = if let Some(j) = journal {
        j.load_owner(lease).unwrap()
    } else {
        sql_owner(db.unwrap(), lease).await
    };
    let elapsed = start.elapsed().as_micros();
    assert_eq!(rows.len(), 3);
    for (i, row) in rows.iter().enumerate() {
        assert_eq!(row.object_id, lease.character_id + i as u32);
        if let Some(s) = batch
            .snapshots
            .iter()
            .find(|s| s.object_id == row.object_id)
        {
            assert_eq!(row.persisted_version, s.expected_version + 1);
            assert_eq!(row.bytes, s.bytes);
        } else {
            assert_eq!(row.persisted_version, 1);
        }
    }
    elapsed
}

#[tokio::test]
async fn rolling_inventory_read_can_span_three_files() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("journal");
    let seeds = workload::fixture(2);
    let db = workload::initialize(temp.path(), &seeds).await;
    let limits = Limits {
        checkpoint_bytes: 1,
        ..Limits::default()
    };
    let mut journal = Journal::create_rolling(&path, seeds.clone(), limits).unwrap();
    let batch = workload::wave(2, 0).remove(0);
    let mut actor = batch.clone();
    actor.snapshots.pop();
    let mut item = batch.clone();
    item.snapshots.remove(0);
    for b in [&actor, &item] {
        let group = std::slice::from_ref(b);
        let result = journal.commit_group(group).unwrap().remove(0).unwrap();
        assert_eq!(
            result,
            grouped(&db, group).await.unwrap().remove(0).unwrap()
        );
    }
    let mut stale = batch.leases[0];
    stale.epoch += 1;
    assert!(journal.load_owner(stale).is_err());
    for _ in 0..2 {
        probe(Some(&mut journal), None, &batch).await;
        probe(None, Some(&db), &batch).await;
        let rows = journal.load_owner(batch.leases[0]).unwrap();
        assert_eq!(rows[1], seeds[1].aggregate);
        let mut reader = journal.entry_reader().unwrap();
        assert!(reader.load_owner(stale).is_err());
        assert_eq!(reader.load_owner(batch.leases[0]).unwrap(), rows);
        for row in rows {
            assert_eq!(db.load(row.object_id).await.unwrap(), Some(row));
        }
        journal.finish_checkpoint().unwrap();
        drop(journal);
        journal = Journal::open(&path, limits).unwrap();
    }
    db.close().await;
}

async fn sql_owner(db: &SqliteStore, lease: CharacterLease) -> Vec<StoredAggregate> {
    let found = sqlx::query(
        "WITH RECURSIVE tree(id,depth) AS (
               SELECT character_id,0 FROM character_ownership
               WHERE character_id=?1 AND state='online' AND epoch=?2
               UNION ALL
               SELECT item_id,tree.depth+1 FROM tree
               JOIN item_ownership ON container_id=tree.id WHERE tree.depth<63 LIMIT 1025
             )
             SELECT id,version,payload FROM tree JOIN entity_snapshots ON object_id=id
             ORDER BY depth,id",
    )
    .bind(i64::from(lease.character_id))
    .bind(lease.epoch)
    .fetch_all(&db.pool)
    .await
    .unwrap();
    found
        .into_iter()
        .map(|r| {
            let bytes: Vec<u8> = r.get("payload");
            bace_storage_codec::inspect(
                &bytes,
                bace_storage_codec::CodecLimits {
                    max_payload_bytes: 2 << 20,
                },
            )
            .unwrap();
            StoredAggregate {
                object_id: r.get("id"),
                persisted_version: r.get("version"),
                bytes,
            }
        })
        .collect()
}

/// One outstanding request. A separate SQLite connection has the same
/// opportunity as a journal reader to overlap the writer's durable sync.
pub(super) struct Concurrent {
    send: SyncSender<(Instant, CharacterLease, i64)>,
    recv: Receiver<(u128, u128)>,
    worker: thread::JoinHandle<()>,
}
impl Concurrent {
    pub fn start(path: &Path, journal: &mut Option<Journal>) -> Self {
        let path = path.to_owned();
        let mut reader = journal.as_mut().map(|j| j.entry_reader().unwrap());
        let (send, jobs) = mpsc::sync_channel::<(Instant, CharacterLease, i64)>(1);
        let (results, recv) = mpsc::sync_channel(1);
        let (ready, wait) = mpsc::sync_channel(0);
        let worker = thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let db = reader.is_none().then(|| runtime.block_on(sqlite(&path)));
            ready.send(()).unwrap();
            for (queued, lease, version) in jobs {
                let begin = Instant::now();
                let rows = if let Some(reader) = &mut reader {
                    reader.load_owner(lease).unwrap()
                } else {
                    runtime.block_on(sql_owner(db.as_ref().unwrap(), lease))
                };
                let done = Instant::now();
                assert_eq!(rows.len(), 3);
                for (i, row) in rows.iter().enumerate() {
                    assert_eq!(row.object_id, lease.character_id + i as u32);
                }
                // Every fourth owner changes the inner item too. A read must
                // see the same generation of every row in that transaction.
                assert!((version..=version + 1).contains(&rows[0].persisted_version));
                assert_eq!(rows[1].persisted_version, 1);
                let owner = (lease.character_id - 0x50000001) / 3;
                let inner = if owner.is_multiple_of(4) {
                    rows[0].persisted_version
                } else {
                    1
                };
                assert_eq!(rows[2].persisted_version, inner);
                results
                    .send(((done - begin).as_micros(), (done - queued).as_micros()))
                    .unwrap();
            }
            if let Some(db) = db {
                runtime.block_on(db.close());
            }
        });
        wait.recv().unwrap();
        Self { send, recv, worker }
    }
    pub fn submit(&self, begin: Instant, batch: &OwnedSaveBatch) {
        self.send
            .send((begin, batch.leases[0], batch.snapshots[0].expected_version))
            .unwrap();
    }
    pub fn complete(&self) -> (u128, u128) {
        self.recv.recv().unwrap()
    }
    pub fn stop(self) {
        drop(self.send);
        self.worker.join().unwrap();
    }
}

#[test]
fn oversized_owner_fails_as_a_unit_before_loading_payloads() {
    use bace_db_journal::Error;
    use bace_storage_codec::{ItemPlacementV2, ItemSaveV5};
    let temp = tempfile::tempdir().unwrap();
    let seeds = workload::fixture(1);
    let lease = seeds[0].lease.unwrap();
    let children = (1..=1024).map(|slot| {
        let mut s = seeds[1].clone();
        let mut item = ItemSaveV5::decode(&s.aggregate.bytes).unwrap();
        item.entity.object_id = lease.character_id + slot;
        item.placement = ItemPlacementV2::Contained {
            container: lease.character_id,
            slot,
            pack_slot: false,
            equipped: 0,
        };
        s.aggregate.object_id = item.entity.object_id;
        s.aggregate.bytes = item.encode().unwrap();
        s.guid = ObjectGuid(seeds[0].guid.0 + u64::from(slot));
        s
    });
    let mut j = Journal::create_rolling(
        &temp.path().join("limit"),
        std::iter::once(seeds[0].clone()).chain(children),
        Limits::default(),
    )
    .unwrap();
    let mut reader = j.entry_reader().unwrap();
    assert!(matches!(reader.load_owner(lease), Err(Error::Invalid(_))));
    assert!(matches!(j.load_owner(lease), Err(Error::Invalid(_))));
    assert_eq!(
        j.load(lease.character_id).unwrap().unwrap(),
        seeds[0].aggregate
    );
}
