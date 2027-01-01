//! CP04 and SQLite execute equivalent durable player operations. The clocks
//! exclude setup and final validation, and include one durability barrier per commit.
use super::*;
use bace_auth::{AccountName, AccountRepository, NewAccount, PasswordHashRecord, PasswordService};
use bace_db_journal::PlayerDatabase;
use bace_persistence::{InventoryOperation, ItemLocation, ItemTransfer, OperationOutcome};
use bace_storage_codec::{ItemPlacementV2, ItemSaveV5, PlayerSaveV6};
use std::time::Instant;

fn new_account(id: u32, hash: &PasswordHashRecord) -> NewAccount {
    NewAccount {
        name: AccountName::parse(&format!("account{id}")).unwrap(),
        password_hash: hash.clone(),
    }
}
fn register(j: &mut PlayerDatabase, seeds: &[Seed], hash: &PasswordHashRecord) {
    for (n, s) in seeds.iter().enumerate() {
        j.create_account(new_account(n as u32 + 1, hash)).unwrap();
        assert_eq!(j.allocate_player_id().unwrap(), s.aggregate.object_id);
    }
    for tree in seeds.chunks_exact(3) {
        let rows: Vec<_> = tree
            .iter()
            .map(|s| {
                (
                    ObjectIdentity {
                        alias: EntityId(s.aggregate.object_id),
                        guid: s.guid,
                    },
                    s.aggregate.bytes.clone(),
                )
            })
            .collect();
        let lease = j.register(&rows, None, 10).unwrap();
        assert_eq!(j.register(&rows, None, 10).unwrap(), lease);
        assert_eq!(
            j.roster(u64::from(lease.character_id - 0x50000000))
                .unwrap()[0]
                .object_id,
            lease.character_id
        );
    }
}
fn placement(op: &InventoryOperation) -> bace_persistence::PlacementOperation {
    use bace_persistence::{DurableItemPlace, PlacementChange, PlacementOperation};
    let place = |l: ItemLocation| DurableItemPlace::Contained {
        container: l.container,
        slot: l.slot,
        pack_slot: false,
        equipped: 0,
    };
    PlacementOperation {
        operation_id: op.operation_id.clone(),
        snapshots: op.snapshots.clone(),
        participants: op.snapshots.iter().map(|s| s.object_id).collect(),
        leases: op.leases.clone(),
        storage_views: vec![],
        changes: op
            .transfers
            .iter()
            .map(|t| PlacementChange {
                item: t.item,
                expected: t.expected.map(place),
                destination: place(t.destination.unwrap()),
            })
            .collect(),
    }
}

fn trade(rows: &[Seed], batches: &[OwnedSaveBatch]) -> InventoryOperation {
    let mut snapshots = Vec::new();
    let mut leases = Vec::new();
    let a = rows[0].aggregate.object_id;
    for (tree, b) in rows.chunks_exact(3).zip(batches) {
        leases.push(b.leases[0]);
        let mut actor = b.snapshots[0].clone();
        let mut p = PlayerSaveV6::decode(&actor.bytes).unwrap();
        p.player.entity.mutation_revision += 1;
        actor.mutation_revision += 1;
        actor.expected_version += 1;
        actor.bytes = p.encode().unwrap();
        snapshots.push(actor);
        for s in &tree[1..] {
            let id = s.aggregate.object_id;
            if id == a + 5 {
                continue;
            }
            let previous = b.snapshots.iter().find(|p| p.object_id == id);
            let mut item =
                ItemSaveV5::decode(previous.map_or(&s.aggregate.bytes, |p| &p.bytes)).unwrap();
            item.entity.mutation_revision += 1;
            if id == a + 2 {
                item.placement = ItemPlacementV2::Contained {
                    container: a + 4,
                    slot: 2,
                    pack_slot: false,
                    equipped: 0,
                };
            }
            snapshots.push(SaveSnapshot {
                object_id: id,
                expected_version: 1 + i64::from(previous.is_some()),
                mutation_revision: item.entity.mutation_revision,
                bytes: item.encode().unwrap(),
            });
        }
    }
    InventoryOperation {
        operation_id: format!("trade-{a}"),
        leases,
        snapshots,
        transfers: vec![ItemTransfer {
            item: a + 2,
            expected: Some(ItemLocation {
                container: a + 1,
                slot: 1,
            }),
            destination: Some(ItemLocation {
                container: a + 4,
                slot: 2,
            }),
        }],
    }
}

async fn exercise(root: &Path, n: usize, native: bool, hash: &PasswordHashRecord, run: usize) {
    let seeds = workload::fixture(n);
    let path = root.join("players");
    let limits = Limits {
        owners: 16,
        checkpoint_bytes: 256 << 10,
    };
    let mut journal = None;
    let mut sql = None;
    if native {
        let mut j = PlayerDatabase::create(&path, limits).unwrap();
        register(&mut j, &seeds, hash);
        j.checkpoint().unwrap();
        journal = Some(j);
    } else {
        let s = workload::initialize(root, &seeds).await;
        // Match CP04's two idle accounts per active player as well.
        sqlx::query("INSERT INTO accounts(id,canonical_name,password_phc)
        SELECT object_id-?1,'account'||(object_id-?1),?2 FROM entity_snapshots WHERE (object_id-?1)%3<>1")
        .bind(0x50000000_i64).bind(hash.as_phc()).execute(&s.pool).await.unwrap();
        sqlx::query("UPDATE accounts SET password_phc=?1")
            .bind(hash.as_phc())
            .execute(&s.pool)
            .await
            .unwrap();
        sqlx::query("UPDATE character_ownership SET state='offline',epoch=0")
            .execute(&s.pool)
            .await
            .unwrap();
        let reader = s.summary_reader().await.unwrap();
        assert_eq!(
            reader.summary(seeds[0].guid).await.unwrap(),
            Some(("Player 1".to_owned(), 1))
        );
        assert!(reader.summary(seeds[1].guid).await.unwrap().is_none());
        sql = Some(s);
    }
    macro_rules! call {
        ($j:ident,$left:expr,$s:ident,$right:expr) => {
            if let Some($j) = journal.as_mut() {
                $left.unwrap()
            } else {
                let $s = sql.as_ref().unwrap();
                $right.await.unwrap()
            }
        };
    }
    let mut times: [Vec<u128>; 5] = Default::default();
    let batches = workload::wave(n, 0);
    for (tree, b) in seeds.chunks_exact(3).zip(&batches) {
        let id = tree[0].aggregate.object_id;
        let account = id - 0x50000000;
        let name = new_account(account, hash).name;
        let t = Instant::now();
        let found = call!(j, j.find_account(&name), s, s.find_by_name(&name)).unwrap();
        times[0].push(t.elapsed().as_nanos());
        assert_eq!(found.id.0, u64::from(account));
        let t = Instant::now();
        let old = call!(j, j.character_lease(id), s, s.character_lease(id)).unwrap();
        let loaded = call!(j, j.begin_login(found.id.0, old), s, s.begin_login(old));
        let inv = call!(
            j,
            j.inventory(loaded.lease, Default::default()),
            s,
            s.load_character_inventory(loaded.lease, Default::default())
        );
        let receipt = call!(
            j,
            j.finish_login(loaded.lease),
            s,
            s.finish_login_receipt(loaded.lease)
        );
        times[1].push(t.elapsed().as_nanos());
        assert_eq!(receipt.lease, b.leases[0]);
        assert_eq!(loaded.snapshot, tree[0].aggregate);
        assert_eq!(inv.items.len(), 2);
        for (i, item) in inv.items.iter().enumerate() {
            assert_eq!(item.aggregate, tree[i + 1].aggregate)
        }
        let t = Instant::now();
        let acks = call!(
            j,
            j.commit_group(std::slice::from_ref(b))
                .and_then(|mut r| r.remove(0)),
            s,
            s.save_owned_batch(b)
        );
        times[2].push(t.elapsed().as_nanos());
        assert_eq!(acks.len(), b.snapshots.len());
    }
    let mut operations = Vec::new();
    let mut finals = Vec::new();
    for (rows, pair) in seeds.chunks_exact(6).zip(batches.chunks_exact(2)) {
        let op = trade(rows, pair);
        let mut bad = op.clone();
        bad.snapshots.last_mut().unwrap().expected_version += 1;
        if let Some(j) = journal.as_mut() {
            assert!(j.inventory_operation(&bad).is_err());
            assert_eq!(j.receipt(&op.operation_id).unwrap(), None)
        } else {
            assert!(
                sql.as_ref()
                    .unwrap()
                    .placement_operation(&placement(&bad))
                    .await
                    .is_err()
            )
        }
        let sql_op = placement(&op);
        let t = Instant::now();
        let result = call!(
            j,
            j.inventory_operation(&op),
            s,
            s.placement_operation(&sql_op)
        );
        times[3].push(t.elapsed().as_nanos());
        assert!(matches!(result, OperationOutcome::Committed(_)));
        for &lease in &op.leases {
            let mut final_save = op
                .snapshots
                .iter()
                .find(|p| p.object_id == lease.character_id)
                .unwrap()
                .clone();
            let mut p = PlayerSaveV6::decode(&final_save.bytes).unwrap();
            p.player.entity.mutation_revision += 1;
            final_save.mutation_revision += 1;
            final_save.expected_version += 1;
            final_save.bytes = p.encode().unwrap();
            let copy = final_save.clone();
            let t = Instant::now();
            let leaving = call!(j, j.begin_logout(lease), s, s.begin_logout(lease));
            let (offline, ack) = call!(
                j,
                j.finish_logout(leaving, copy),
                s,
                s.finish_logout(leaving, &final_save)
            );
            times[4].push(t.elapsed().as_nanos());
            assert_eq!(ack.persisted_version, 4);
            assert_eq!(offline.state, OwnershipState::Offline);
            finals.push(final_save);
        }
        operations.push(op);
    }
    if let Some(mut j) = journal.take() {
        j.drain().unwrap();
        let stats = j.stats();
        println!(
            "cp04 run={run} checkpoints={} syncs={} written={} longest_checkpoint_us={}",
            stats.checkpoints,
            stats.syncs,
            stats.bytes_written,
            stats.longest_checkpoint.as_micros()
        );
    }
    if let Some(s) = sql.take() {
        s.close().await;
    }
    let t = Instant::now();
    if native {
        journal = Some(PlayerDatabase::open(&path, limits).unwrap())
    } else {
        sql = Some(sqlite(root).await)
    }
    let first = call!(
        j,
        j.load(finals[0].object_id),
        s,
        s.load(finals[0].object_id)
    );
    let reopen = t.elapsed().as_nanos();
    assert_eq!(first.unwrap().bytes, finals[0].bytes);
    for op in operations {
        let sql_op = placement(&op);
        let again = call!(
            j,
            j.inventory_operation(&op),
            s,
            s.placement_operation(&sql_op)
        );
        assert!(matches!(again, OperationOutcome::AlreadyCommitted));
        let mut wrong = op.clone();
        wrong.transfers.clear();
        if let Some(j) = journal.as_mut() {
            assert!(j.inventory_operation(&wrong).is_err())
        } else {
            assert!(
                sql.as_ref()
                    .unwrap()
                    .placement_operation(&placement(&wrong))
                    .await
                    .is_err()
            )
        }
        for item in op
            .snapshots
            .iter()
            .filter(|p| !op.leases.iter().any(|l| l.character_id == p.object_id))
        {
            let row = call!(j, j.load(item.object_id), s, s.load(item.object_id)).unwrap();
            assert_eq!(row.bytes, item.bytes);
            assert_eq!(row.persisted_version, item.expected_version + 1);
        }
        let key = op.transfers[0].item;
        if let Some(j) = journal.as_mut() {
            let l = j
                .character_lease(op.leases[1].character_id)
                .unwrap()
                .unwrap();
            assert!(j.load_owner(l).unwrap().iter().any(|r| r.object_id == key));
        } else {
            assert_eq!(
                sql.as_ref().unwrap().item_location(key).await.unwrap(),
                op.transfers[0].destination
            )
        }
    }
    for p in finals {
        let row = call!(j, j.load(p.object_id), s, s.load(p.object_id)).unwrap();
        assert_eq!(row.bytes, p.bytes);
        assert_eq!(row.persisted_version, 4);
    }
    if let Some(s) = sql {
        s.close().await;
    }
    let backend = if native { "journal-v4" } else { "sqlite" };
    let mut report = format!("v4 run={run} backend={backend} owners={n} reopen_ns={reopen}");
    for (field, mut values) in ["account", "login", "save", "transfer", "logout"]
        .into_iter()
        .zip(times)
    {
        values.sort_unstable();
        for pct in [50, 99] {
            let ns = values[(values.len() * pct).div_ceil(100) - 1];
            report.push_str(&format!(" {field}{pct}_ns={ns}"));
        }
    }
    println!("{report}");
}
#[tokio::test]
async fn independent_player_transactions_match_sqlite() {
    let hash = PasswordService::new(1)
        .unwrap()
        .hash(b"synthetic fixture only")
        .unwrap();
    for native in [true, false] {
        let temp = tempfile::tempdir().unwrap();
        exercise(temp.path(), 4, native, &hash, 0).await;
    }
}
#[tokio::test]
#[ignore = "manual CP04 full player lifecycle storage timings"]
async fn compare_player_database() {
    let root = std::env::var_os("BACE_JOURNAL_DISK").expect("scratch directory");
    let hash = PasswordService::new(1)
        .unwrap()
        .hash(b"synthetic fixture only")
        .unwrap();
    for run in 1..=4 {
        for native in [run % 2 == 1, run % 2 == 0] {
            let temp = tempfile::tempdir_in(&root).unwrap();
            exercise(temp.path(), 64, native, &hash, run).await;
        }
    }
}

#[test]
fn interrupted_native_transfer_recovers_all_participants_and_receipt_together() {
    let hash = PasswordService::new(1)
        .unwrap()
        .hash(b"synthetic fixture only")
        .unwrap();
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("native");
    let seeds = workload::fixture(2);
    let batches = workload::wave(2, 0);
    let limits = Limits {
        owners: 2,
        checkpoint_bytes: 128 << 10,
    };
    let mut db = PlayerDatabase::create(&path, limits).unwrap();
    register(&mut db, &seeds, &hash);
    for (i, batch) in batches.iter().enumerate() {
        let offline = db
            .character_lease(batch.leases[0].character_id)
            .unwrap()
            .unwrap();
        let load = db.begin_login(1 + i as u64 * 3, offline).unwrap();
        assert_eq!(db.finish_login(load.lease).unwrap().lease, batch.leases[0]);
    }
    for result in db.commit_group(&batches).unwrap() {
        result.unwrap();
    }
    let op = trade(&seeds, &batches);
    let tail = path.join("tail-1.journal");
    let old = std::fs::read(&tail).unwrap();
    db.inventory_operation(&op).unwrap();
    let new = std::fs::read(&tail).unwrap();
    drop(db);
    assert_eq!(old.len(), new.len());
    let first = old.iter().zip(&new).position(|(a, b)| a != b).unwrap();
    let end = old.iter().zip(&new).rposition(|(a, b)| a != b).unwrap() + 1;
    // Cut the outer header, payload, and checksum. Also simulate losing
    // the client response after every byte reached the durable file.
    for cut in [first + 5, (first + end) / 2, end - 24, end] {
        let mut torn = old.clone();
        torn[first..cut].copy_from_slice(&new[first..cut]);
        std::fs::write(&tail, torn).unwrap();
        let mut reopened = PlayerDatabase::open(&path, limits).unwrap();
        let complete = cut == end;
        assert_eq!(
            reopened.receipt(&op.operation_id).unwrap().is_some(),
            complete
        );
        for s in &op.snapshots {
            let row = reopened.load(s.object_id).unwrap().unwrap();
            assert_eq!(
                row.persisted_version,
                s.expected_version + i64::from(complete)
            );
            assert_eq!(row.bytes == s.bytes, complete);
        }
        let moved = op.transfers[0].item;
        for (i, l) in op.leases.iter().enumerate() {
            let current = reopened.character_lease(l.character_id).unwrap().unwrap();
            assert_eq!(current.state, OwnershipState::Offline);
            let tree = reopened.load_owner(current).unwrap();
            assert_eq!(
                tree.iter().any(|s| s.object_id == moved),
                i == usize::from(complete)
            );
        }
        if complete {
            assert!(matches!(
                reopened.inventory_operation(&op).unwrap(),
                OperationOutcome::AlreadyCommitted
            ));
        }
    }
}
