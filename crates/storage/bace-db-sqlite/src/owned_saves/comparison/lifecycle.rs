//! Storage-only session workload. Both sides start with the same interrupted
//! online owners. All timed transitions include their durable commit.
use super::*;
use std::{env, time::Instant};

#[derive(Default)]
struct Times {
    recovery: u128,
    login: Vec<u128>,
    logout: Vec<u128>,
}

fn quantile(times: &[u128], percent: usize) -> u128 {
    times[(times.len() * percent).div_ceil(100) - 1]
}

#[tokio::test]
#[ignore = "manual, disposable storage-only session timings"]
async fn compare_player_sessions() {
    let root = env::var_os("BACE_JOURNAL_DISK").expect("explicit scratch directory");
    let owners = 64;
    let seeds = workload::fixture(owners);
    for run in 1..=4 {
        for journal in [run % 2 == 1, run % 2 == 0] {
            let dir = tempfile::tempdir_in(&root).unwrap();
            let mut times = sessions(dir.path(), &seeds, journal).await;
            times.login.sort_unstable();
            times.logout.sort_unstable();
            let backend = if journal { "journal-v3" } else { "sqlite" };
            println!(
                "sessions run={run} backend={backend} owners={owners} recovery_us={} login50_us={} login99_us={} logout50_us={} logout99_us={}",
                times.recovery,
                quantile(&times.login, 50),
                quantile(&times.login, 99),
                quantile(&times.logout, 50),
                quantile(&times.logout, 99)
            );
        }
    }
}

async fn sessions(root: &Path, seeds: &[Seed], journal: bool) -> Times {
    let path = root.join("players");
    let owners = seeds.len() / 3;
    let mut times = Times::default();
    let mut store = None;
    let mut database = None;
    let mut owner = None;
    if journal {
        drop(portable::players(&path, seeds, Limits::default()));
        let begin = Instant::now();
        store = Some(Journal::open_fenced(&path, Limits::default()).unwrap());
        times.recovery = begin.elapsed().as_micros();
    } else {
        let setup = workload::initialize(root, seeds).await;
        // Mirror the initial successful login performed by portable::players.
        sqlx::query("UPDATE character_ownership SET total_logins=1")
            .execute(&setup.pool)
            .await
            .unwrap();
        setup.close().await;
        let begin = Instant::now();
        let db = sqlite(root).await;
        let mut world = db.acquire_world_owner().await.unwrap();
        let count = world.recover_characters().await.unwrap();
        times.recovery = begin.elapsed().as_micros();
        assert_eq!(count, owners as u64);
        owner = Some(world);
        database = Some(db);
    }
    let updates = workload::wave(owners, 0);
    for (tree, update) in seeds.chunks_exact(3).zip(&updates) {
        let actor = &tree[0].aggregate;
        let id = actor.object_id;
        let offline = CharacterLease {
            character_id: id,
            epoch: 2,
            state: OwnershipState::Offline,
        };
        let snapshot = update.snapshots[0].clone();
        let begin = Instant::now();
        let (loaded, receipt) = if let Some(j) = &mut store {
            let previous = j.character_lease(id).unwrap().unwrap();
            let lease = j.begin_login(previous).unwrap();
            let row = j.load(id).unwrap().unwrap();
            (row, j.finish_login_receipt(lease).unwrap())
        } else {
            let db = database.as_ref().unwrap();
            let previous = db.character_lease(id).await.unwrap().unwrap();
            let load = db.begin_login(previous).await.unwrap();
            (
                load.snapshot,
                db.finish_login_receipt(load.lease).await.unwrap(),
            )
        };
        times.login.push(begin.elapsed().as_micros());
        assert_eq!(&loaded, actor);
        assert_eq!(receipt.total_logins, 2);
        assert_eq!(
            receipt.lease,
            CharacterLease {
                state: OwnershipState::Online,
                epoch: 3,
                ..offline
            }
        );
        let begin = Instant::now();
        let (released, ack) = if let Some(j) = &mut store {
            let leaving = j.begin_logout(receipt.lease).unwrap();
            j.finish_logout(leaving, snapshot).unwrap()
        } else {
            let db = database.as_ref().unwrap();
            let leaving = db.begin_logout(receipt.lease).await.unwrap();
            db.finish_logout(leaving, &snapshot).await.unwrap()
        };
        times.logout.push(begin.elapsed().as_micros());
        assert_eq!(
            released,
            CharacterLease {
                epoch: 4,
                ..offline
            }
        );
        assert_eq!(ack.persisted_version, 2);
    }
    if let Some(world) = owner {
        world.close().await.unwrap();
    }
    if let Some(db) = database {
        db.close().await;
    }
    drop(store);
    // No timing is published until all actors and untouched items survive reopen.
    let mut recovered = journal.then(|| Journal::open(&path, Limits::default()).unwrap());
    let db = if journal {
        None
    } else {
        Some(sqlite(root).await)
    };
    for (tree, update) in seeds.chunks_exact(3).zip(&updates) {
        let id = tree[0].aggregate.object_id;
        let lease = if let Some(j) = &recovered {
            j.character_lease(id).unwrap()
        } else {
            db.as_ref().unwrap().character_lease(id).await.unwrap()
        };
        assert_eq!(
            lease,
            Some(CharacterLease {
                character_id: id,
                epoch: 4,
                state: OwnershipState::Offline
            })
        );
        for (i, seed) in tree.iter().enumerate() {
            let alias = seed.aggregate.object_id;
            let row = if let Some(j) = &mut recovered {
                j.load(alias).unwrap()
            } else {
                db.as_ref().unwrap().load(alias).await.unwrap()
            }
            .unwrap();
            if i == 0 {
                assert_eq!(row.persisted_version, 2);
                assert_eq!(row.bytes, update.snapshots[0].bytes);
            } else {
                assert_eq!(row, seed.aggregate);
            }
        }
    }
    if let Some(db) = db {
        db.close().await;
    }
    times
}

/// Alternate cache presence on the same bytes. Directory changes are synced
/// before timing so the next open does not pay for the benchmark rename.
#[test]
#[ignore = "manual warm filesystem checkpoint open measurement"]
fn compare_checkpoint_reopen() {
    let root = env::var_os("BACE_JOURNAL_DISK").expect("explicit scratch directory");
    let dir = tempfile::tempdir_in(root).unwrap();
    for owners in [250, 1000] {
        let seeds = workload::fixture(owners);
        let path = dir.path().join(owners.to_string());
        let limits = Limits::default();
        drop(portable::players(&path, &seeds, limits));
        let cache = path.join("lookup.cache");
        let held = path.join("held.cache");
        let cache_bytes = std::fs::metadata(&cache).unwrap().len();
        for run in 0..=8 {
            for cached in [run % 2 == 1, run % 2 == 0] {
                if !cache.exists() && cached {
                    std::fs::rename(&held, &cache).unwrap();
                } else if cache.exists() && !cached {
                    std::fs::rename(&cache, &held).unwrap();
                }
                #[cfg(unix)]
                std::fs::File::open(&path).unwrap().sync_all().unwrap();
                let start = Instant::now();
                let mut j = Journal::open(&path, limits).unwrap();
                let row = j.load(seeds[0].aggregate.object_id).unwrap().unwrap();
                let elapsed = start.elapsed().as_micros();
                assert_eq!(j.stats().used_projection, cached);
                assert_eq!(row, seeds[0].aggregate);
                for tree in seeds.chunks_exact(3) {
                    let id = tree[0].aggregate.object_id;
                    assert_eq!(
                        j.character_by_name(&format!("PLAYER {}", id - 0x5000_0000))
                            .unwrap(),
                        Some(id)
                    );
                    let rows = j.load_owner(tree[0].lease.unwrap()).unwrap();
                    assert_eq!(rows.len(), 3);
                    for (actual, expected) in rows.iter().zip(tree) {
                        assert_eq!(actual, &expected.aggregate);
                    }
                }
                if run > 0 {
                    println!(
                        "open run={run} owners={owners} cached={cached} cache_bytes={cache_bytes} elapsed_us={elapsed}"
                    );
                }
            }
        }
    }
}
