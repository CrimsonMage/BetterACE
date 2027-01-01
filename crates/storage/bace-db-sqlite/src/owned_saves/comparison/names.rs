//! Compare the same name-to-alias projection. Neither side loads a password,
//! authenticates an account, decodes the player or changes its lease.
use super::{Limits, portable, workload};
use std::time::Instant;

const LOOKUP: &str = "SELECT object_id FROM players
    WHERE canonical_name=?1 AND retired=0 AND delete_at IS NULL";

#[tokio::test]
#[ignore = "manual release benchmark with synthetic player names"]
async fn compare_character_name_index() {
    let root = std::env::var_os("BACE_JOURNAL_DISK").expect("explicit scratch directory");
    let dir = tempfile::tempdir_in(root).unwrap();
    let owners = 250;
    let seeds = workload::fixture(owners);
    let db = workload::initialize(dir.path(), &seeds).await;
    let journal = portable::players(&dir.path().join("players"), &seeds, Limits::default());
    // Assert that the comparison actually exercises the active-name index.
    let version: String = sqlx::query_scalar::<_, String>("SELECT sqlite_version()")
        .fetch_one(&db.pool)
        .await
        .unwrap();
    let indexed =
        sqlx::query_as::<_, (i64, i64, i64, String)>(&format!("EXPLAIN QUERY PLAN {LOOKUP}"))
            .bind("player 1")
            .fetch_all(&db.pool)
            .await
            .unwrap();
    assert!(
        indexed
            .iter()
            .any(|(_, _, _, detail)| detail.contains("SEARCH")
                && detail.contains("player_active_name")),
        "{indexed:?}"
    );
    println!("SQLite {version} plan={indexed:?}");
    let names: Vec<_> = (0..owners)
        .map(|i| {
            let id = seeds[3 * i].aggregate.object_id;
            (format!("PLAYER {}", id - 0x5000_0000), id)
        })
        .collect();
    for run in 0..=5 {
        for use_sql in [run % 2 == 0, run % 2 != 0] {
            let mut hits = Vec::with_capacity(owners * 8);
            let mut misses = Vec::with_capacity(owners);
            for i in 0..owners * 9 {
                let (name, id) = &names[(i * 73 + run) % owners];
                let hit = i % 9 != 0;
                let key = if hit {
                    name.as_str()
                } else {
                    "Absent Character"
                };
                let start = Instant::now();
                let actual = if use_sql {
                    sqlx::query_scalar::<_, u32>(LOOKUP)
                        .bind(key.to_lowercase())
                        .fetch_optional(&db.pool)
                        .await
                        .unwrap()
                } else {
                    journal.character_by_name(key).unwrap()
                };
                let ns = start.elapsed().as_nanos();
                assert_eq!(actual, hit.then_some(*id));
                if hit {
                    hits.push(ns);
                } else {
                    misses.push(ns);
                }
            }
            if run > 0 {
                let backend = if use_sql { "sqlite" } else { "journal-v3" };
                for (kind, mut values) in [("hit", hits), ("miss", misses)] {
                    values.sort_unstable();
                    let n = values.len();
                    println!(
                        "names run={run} backend={backend} kind={kind} n={n} p50_ns={} p99_ns={}",
                        values[n.div_ceil(2) - 1],
                        values[(n * 99).div_ceil(100) - 1]
                    );
                }
            }
        }
    }
    db.close().await;
}
