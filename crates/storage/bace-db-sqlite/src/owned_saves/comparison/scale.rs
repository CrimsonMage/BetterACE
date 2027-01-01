//! Populated shard comparison. Setup is deliberately outside the timed phases.
//! All timed reads and writes use the public store API (including blocking dispatch).
use super::{SaveSnapshot, SqliteStore, workload::entity};
use bace_auth::{
    AccountName, AccountRepository, CreateAccountOutcome, NewAccount, PasswordService,
};
use bace_storage_codec::{PlayerSaveV1, PlayerSaveV6};
use std::{path::Path, time::Instant};

const ACCOUNTS: u32 = 4000;
const CHARACTERS: u32 = 30000;
const SAMPLE: usize = 500;
const FIRST: u32 = 0x5000_0001;
fn selection() -> Vec<u32> {
    let mut ids: Vec<_> = (0..CHARACTERS).collect();
    let mut seed = 0x2a56_79bf_3e91_6811_u64;
    for i in 0..SAMPLE {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        let j = i + (seed % (ids.len() - i) as u64) as usize;
        ids.swap(i, j);
    }
    ids.truncate(SAMPLE);
    ids
}
fn player(i: u32) -> PlayerSaveV1 {
    let mut e = entity(FIRST + i, 1);
    e.state.weenie_type = 10;
    PlayerSaveV1 {
        entity: e,
        account_id: (1 + i % ACCOUNTS).into(),
        name: format!("Player {i}"),
        metadata: Default::default(),
        quests: vec![],
    }
}
fn snapshot(i: u32, version: u32) -> SaveSnapshot {
    let mut p = PlayerSaveV6::migrate_v1(player(i)).unwrap();
    p.player.entity.mutation_revision = version.into();
    // The grouped probe can also replace the entire options blob each wave
    // to measure the full-write path with low-redundancy payloads.
    p.ui.gameplay_options = if std::env::var_os("BACE_GROUP_REWRITE").is_some() {
        let mut seed = 0x99cf_5a1e_9c05_8851u64 ^ (u64::from(i) << 32) ^ u64::from(version);
        (0..3900)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                seed as u8
            })
            .collect()
    } else {
        (0..3900).map(|j| (j ^ i) as u8).collect()
    };
    SaveSnapshot {
        object_id: FIRST + i,
        mutation_revision: version.into(),
        expected_version: i64::from(version) - 1,
        bytes: p.encode().unwrap(),
    }
}
fn item_count(i: u32) -> u32 {
    i % 13
}
async fn open(path: &Path, native: bool) -> SqliteStore {
    let db = SqliteStore::connect(
        &format!("sqlite://{}", path.join("probe.sqlite3").display()),
        4,
    )
    .await
    .unwrap();
    if native {
        db.with_player_journal().await.unwrap()
    } else {
        db
    }
}
async fn populate(path: &Path, native: bool) {
    let db = open(path, native).await;
    db.migrate().await.unwrap();
    let hash = PasswordService::new(1)
        .unwrap()
        .hash(b"benchmark fixture")
        .unwrap();

    // Batch setup only. Both timed paths use normal single-operation durability.
    if let Some(game) = &db.game {
        for first in (1..=ACCOUNTS).step_by(250) {
            let hash = hash.clone();
            game.call(move |tx| {
                for i in first..first + 250 {
                    let CreateAccountOutcome::Created(a) = tx.create(NewAccount {
                        name: AccountName::parse(&format!("bench{i}")).unwrap(),
                        password_hash: hash.clone(),
                    })?
                    else {
                        panic!("duplicate")
                    };
                    assert_eq!(a.id.0, u64::from(i));
                }
                Ok(())
            })
            .await
            .unwrap();
        }
        for start in (0..CHARACTERS).step_by(100) {
            game.call(move |tx| {
                for i in start..start + 100 {
                    assert_eq!(tx.allocate_player_id()?, FIRST + i);
                    let items: Vec<_> = (0..item_count(i)).map(|j| (entity(j + 1, 1), j)).collect();
                    let lease = tx.create_player_with_starters(
                        &player(i),
                        Some((i / ACCOUNTS) as u16),
                        11,
                        &items,
                    )?;
                    tx.save_offline(lease, &snapshot(i, 2))?;
                }
                Ok(())
            })
            .await
            .unwrap();
        }
    } else {
        let mut tx = db.pool.begin().await.unwrap();
        let mut accounts =
            sqlx::QueryBuilder::new("INSERT INTO accounts(id,canonical_name,password_phc) ");
        accounts.push_values(1..=ACCOUNTS, |mut b, id| {
            b.push_bind(i64::from(id))
                .push_bind(format!("bench{id}"))
                .push_bind(hash.as_phc());
        });
        accounts.build().execute(&mut *tx).await.unwrap();
        let mut alias = 0x80000000_u32;
        for start in (0..CHARACTERS).step_by(100) {
            let mut data = Vec::new();
            let mut children = Vec::new();
            for i in start..start + 100 {
                data.push((FIRST + i, 2, snapshot(i, 2).bytes));
                for j in 0..item_count(i) {
                    data.push((alias, 1, entity(alias, 1).encode_item().unwrap()));
                    children.push((alias, FIRST + i, j));
                    alias += 1;
                }
            }
            let mut rows =
                sqlx::QueryBuilder::new("INSERT INTO entity_snapshots(object_id,version,payload) ");
            rows.push_values(&data, |mut b, (id, v, bytes)| {
                b.push_bind(i64::from(*id)).push_bind(*v).push_bind(bytes);
            });
            rows.build().execute(&mut *tx).await.unwrap();
            sqlx::query("INSERT INTO item_places(item_id,kind) SELECT object_id,0 FROM entity_snapshots WHERE object_id>=?1").bind(i64::from(children[0].0)).execute(&mut *tx).await.unwrap();
            let mut links =
                sqlx::QueryBuilder::new("INSERT INTO item_ownership(item_id,container_id,slot) ");
            links.push_values(children, |mut b, (id, parent, slot)| {
                b.push_bind(i64::from(id))
                    .push_bind(i64::from(parent))
                    .push_bind(i64::from(slot));
            });
            links.build().execute(&mut *tx).await.unwrap();
        }
        sqlx::query("INSERT INTO character_ownership(character_id) SELECT object_id FROM entity_snapshots WHERE object_id<2147483648").execute(&mut *tx).await.unwrap();
        sqlx::query("INSERT INTO players(object_id,account_id,name,canonical_name,slot) SELECT character_id,1+(character_id-?1)%?2,'Player '||(character_id-?1),'player '||(character_id-?1),(character_id-?1)/?2 FROM character_ownership").bind(i64::from(FIRST)).bind(i64::from(ACCOUNTS)).execute(&mut *tx).await.unwrap();
        tx.commit().await.unwrap();
    }

    let mut listed = Vec::new();
    for id in 1..=ACCOUNTS {
        let roster = db.players_for_account_time(id.into(), None).await.unwrap();
        assert_eq!(roster.len(), if id <= 2000 { 8 } else { 7 });
        for player in roster {
            assert_eq!(player.account_id, u64::from(id));
            assert_eq!((player.object_id - FIRST) % ACCOUNTS, id - 1);
            listed.push(player.object_id);
        }
    }
    listed.sort_unstable();
    assert!(listed.into_iter().eq(FIRST..FIRST + CHARACTERS));
    db.close().await;
}
fn report(name: &str, round: u32, phase: &str, mut samples: Vec<u128>) {
    samples.sort_unstable();
    let p = |q: usize| samples[(q * samples.len()).div_ceil(100) - 1];
    println!(
        "{name},{round},{phase},{},{},{},{},{},{}",
        samples.len(),
        samples.iter().sum::<u128>(),
        p(50),
        p(95),
        p(99),
        p(100)
    );
}
async fn measure(path: &Path, native: bool, round: u32, ids: &[u32]) {
    let name = if native { "journal" } else { "sqlite" };
    let started = Instant::now();
    let db = open(path, native).await;
    let opened = started.elapsed();
    db.migrate().await.unwrap();
    let mut owner = db.acquire_world_owner().await.unwrap();
    assert_eq!(
        owner.recover_characters().await.unwrap(),
        u64::from(CHARACTERS)
    );
    let ready = started.elapsed();
    report(name, round, "open", vec![opened.as_nanos()]);
    report(name, round, "ready_including_open", vec![ready.as_nanos()]);
    let mut sessions = Vec::with_capacity(SAMPLE);
    for phase in ["read", "reread", "account_roster", "enter"] {
        let mut samples = Vec::new();
        for &i in ids {
            let id = i + FIRST;
            if phase == "account_roster" {
                let account = 1 + i % ACCOUNTS;
                let key = AccountName::parse(&format!("bench{account}")).unwrap();
                let start = Instant::now();
                let found = db.find_by_name(&key).await.unwrap().unwrap();
                let roster = db.players_for_account(found.id.0).await.unwrap();
                samples.push(start.elapsed().as_nanos());
                assert_eq!(found.id.0, u64::from(account));
                assert!(roster.iter().any(|p| p.object_id == id));
                continue;
            }
            let start = Instant::now();
            let record = if phase == "enter" {
                let lease = db.character_lease(id).await.unwrap().unwrap();
                let load = db.begin_login(lease).await.unwrap();
                let inventory = db
                    .load_character_inventory(load.lease, Default::default())
                    .await
                    .unwrap();
                assert_eq!(inventory.items.len(), item_count(i) as usize);
                let receipt = db.finish_login_receipt(load.lease).await.unwrap();
                assert_eq!(receipt.total_logins, round + 1);
                sessions.push((i, receipt.lease, load.identity));
                load.snapshot
            } else {
                db.load(id).await.unwrap().unwrap()
            };
            samples.push(start.elapsed().as_nanos());
            assert_eq!(record.object_id, id);
            assert_eq!(record.persisted_version, i64::from(round + 2));
            assert_eq!(record.bytes, snapshot(i, round + 2).bytes);
        }
        report(name, round, phase, samples);
    }
    let writer = db
        .reserved_writer(std::time::Duration::from_secs(30))
        .await
        .unwrap();
    let mut samples = Vec::with_capacity(SAMPLE);
    for (i, lease, identity) in sessions {
        let change = bace_persistence::OwnedSaveBatch {
            participants: vec![lease.character_id],
            leases: vec![lease],
            actor_identity: Some(identity),
            item_identities: vec![],
            snapshots: vec![snapshot(i, round + 3)],
        };
        let started = Instant::now();
        let acks = writer.save_owned_batch(&change).await.unwrap();
        samples.push(started.elapsed().as_nanos());
        assert_eq!(acks.len(), 1);
        assert_eq!(acks[0].persisted_version, i64::from(round + 3));
    }
    report(name, round, "save", samples);
    writer.close().await;
    // One wall-time sample across all 500 requests. Verify every result
    // after timing, including the last round's writes.
    let started = Instant::now();
    let mut loaded = Vec::with_capacity(SAMPLE);
    for chunk in ids.chunks(16) {
        let mut jobs = tokio::task::JoinSet::new();
        for &i in chunk {
            let db = db.clone();
            jobs.spawn(async move { (i, db.load(FIRST + i).await.unwrap().unwrap()) });
        }
        while let Some(result) = jobs.join_next().await {
            loaded.push(result.unwrap());
        }
    }
    report(
        name,
        round,
        "read_500_concurrent_16",
        vec![started.elapsed().as_nanos()],
    );
    assert_eq!(loaded.len(), SAMPLE);
    for (i, r) in loaded {
        assert_eq!(r.object_id, FIRST + i);
        assert_eq!(r.bytes, snapshot(i, round + 3).bytes);
    }
    owner.close().await.unwrap();
    db.close().await;
}
#[test]
fn selection_is_distinct_and_covers_the_shard() {
    let ids = selection();
    assert_eq!(
        ids.iter().collect::<std::collections::BTreeSet<_>>().len(),
        SAMPLE
    );
    assert!(ids.iter().any(|&id| id < 1000) && ids.iter().any(|&id| id > 29000));
}
#[tokio::test]
#[ignore = "release disk benchmark, creates two disposable populated shards"]
async fn compare_populated() {
    let root = std::env::var_os("BACE_JOURNAL_DISK")
        .expect("set BACE_JOURNAL_DISK to an existing local scratch directory");
    let dir = tempfile::tempdir_in(root).unwrap();
    let path = |native| dir.path().join(if native { "journal" } else { "sqlite" });
    for native in [true, false] {
        populate(&path(native), native).await;
    }
    let ids = selection();
    println!("backend,round,phase,count,sum_ns,p50_ns,p95_ns,p99_ns,max_ns");
    for round in 0..4 {
        let first = round % 2 == 0;
        for native in [first, !first] {
            measure(&path(native), native, round, &ids).await;
        }
    }
}
mod groups;
