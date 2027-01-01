//! Explicit opt-in disk comparison. Every measured writer runs alone in a
//! fresh process and exits with its handles open to leave a real recovery tail.
use super::*;
use std::{env, fs, process::Command, time::Instant};

const CHILD: &str = "owned_saves::comparison::measurements::run_writer";
const CHECKPOINT: u64 = 2 << 20;
fn limits(group: usize, waves: u32) -> Limits {
    Limits {
        owners: group,
        checkpoint_bytes: if waves == 1 { 64 << 20 } else { CHECKPOINT },
    }
}

#[tokio::test]
#[ignore = "manual disk benchmark, set BACE_JOURNAL_DISK to a local disk directory"]
async fn compare_journal() {
    let root = env::var_os("BACE_JOURNAL_DISK").expect("explicit disk directory required");
    let runs = env::var("BACE_JOURNAL_RUNS").map_or(5, |s| s.parse::<usize>().unwrap());
    assert!((1..=20).contains(&runs));
    let profile = env::var("BACE_JOURNAL_PROFILE").unwrap_or_else(|_| "primary".into());
    let mut selected = None;
    let cases = match profile.as_str() {
        "portable" | "portable-concurrent" | "portable-writes" => {
            let (engine, owners, waves, group) = portable::case();
            if engine == "export" {
                portable::export(Path::new(&root), owners, waves);
                return;
            }
            selected = Some(engine);
            vec![(owners, waves, group)]
        }
        "primary" | "rolling" | "entry" | "concurrent" => vec![(250, 8, 16)],
        "groups" => [1, 4, 8, 16, 32, 64].map(|g| (250, 1, g)).to_vec(),
        "scale" => [250, 500, 1000, 5000, 10000].map(|n| (n, 1, 16)).to_vec(),
        "large" => vec![(10000, 1, 16)],
        "hot" => vec![(16, 128, 16)],
        _ => panic!("unknown benchmark profile"),
    };
    for (owners, waves, group) in cases {
        for run in 0..runs {
            let mut backends = if let Some(engine) = selected.as_deref() {
                vec![engine]
            } else if profile == "concurrent" {
                vec!["rolling", "sqlite"]
            } else {
                vec!["journal", "sqlite"]
            };
            if matches!(profile.as_str(), "rolling" | "entry") {
                backends.push("rolling");
            }
            let n = backends.len();
            backends.rotate_left(run % n);
            for backend in backends {
                let journal = backend != "sqlite";
                let dir = tempfile::tempdir_in(&root).unwrap();
                let output = Command::new(env::current_exe().unwrap())
                    .args(["--exact", CHILD, "--ignored", "--nocapture"])
                    .env("BACE_BENCH_CHILD", dir.path())
                    .env(
                        "BACE_BENCH_CASE",
                        format!("{backend} {owners} {waves} {group}"),
                    )
                    .output()
                    .unwrap();
                assert!(
                    output.status.success(),
                    "{}",
                    String::from_utf8_lossy(&output.stderr)
                );
                let stdout = String::from_utf8(output.stdout).unwrap();
                let report = stdout
                    .lines()
                    .find(|s| s.starts_with("metrics "))
                    .expect("writer report");
                let path = dir.path().join("data");
                let now = Instant::now();
                let mut recovered = if journal {
                    Some(Journal::open(&path, limits(group, waves)).unwrap())
                } else {
                    None
                };
                let db = if journal {
                    None
                } else {
                    Some(sqlite(&path).await)
                };
                let first = if let Some(store) = &mut recovered {
                    store.load(0x50000001).unwrap()
                } else {
                    db.as_ref().unwrap().load(0x50000001).await.unwrap()
                };
                let reopen_us = now.elapsed().as_micros();
                assert_eq!(first.unwrap().persisted_version, i64::from(waves) + 1);
                let replay = recovered.as_ref().map_or(0, |j| j.stats().replayed);
                let expected = workload::wave(owners, waves - 1);
                for b in &expected {
                    for s in &b.snapshots {
                        let stored = if let Some(j) = &mut recovered {
                            j.load(s.object_id).unwrap()
                        } else {
                            db.as_ref().unwrap().load(s.object_id).await.unwrap()
                        }
                        .unwrap();
                        assert_eq!(stored.persisted_version, s.expected_version + 1);
                        assert_eq!(stored.bytes, s.bytes);
                    }
                }
                if selected.is_some() {
                    // Also compare every unchanged ancestor against the original seed.
                    let changed: std::collections::HashSet<_> = expected
                        .iter()
                        .flat_map(|batch| batch.snapshots.iter().map(|s| s.object_id))
                        .collect();
                    for seed in workload::fixture(owners) {
                        let id = seed.aggregate.object_id;
                        if !changed.contains(&id) {
                            let row = if let Some(j) = &mut recovered {
                                j.load(id).unwrap()
                            } else {
                                db.as_ref().unwrap().load(id).await.unwrap()
                            };
                            assert_eq!(row, Some(seed.aggregate));
                        }
                    }
                }
                if let Some(db) = db {
                    // The offline whole-file check can outlast a request deadline
                    // on a busy disk. Give only this untimed scan its own bound.
                    let mut connection = db.pool.acquire().await.unwrap();
                    let until = Instant::now() + std::time::Duration::from_secs(180);
                    connection
                        .lock_handle()
                        .await
                        .unwrap()
                        .set_progress_handler(1000, move || Instant::now() < until);
                    let check: String = sqlx::query_scalar("PRAGMA quick_check")
                        .fetch_one(&mut *connection)
                        .await
                        .unwrap();
                    assert_eq!(check, "ok");
                    drop(connection);
                    db.close().await;
                }
                println!(
                    "{report} profile={profile} run={run} backend={backend} owners={owners} waves={waves} group={group} reopen_us={reopen_us} replay={replay}"
                );
            }
        }
    }
}

fn counter(path: &str, name: &str) -> Option<u64> {
    fs::read_to_string(path)
        .ok()?
        .lines()
        .find(|s| s.starts_with(name))?
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()
}
fn cpu_ticks() -> Option<u64> {
    let text = fs::read_to_string("/proc/self/stat").ok()?;
    let mut fields = text.rsplit_once(')')?.1.split_whitespace().skip(11);
    Some(fields.next()?.parse::<u64>().ok()? + fields.next()?.parse::<u64>().ok()?)
}
fn delta(start: Option<u64>, end: Option<u64>) -> String {
    start
        .zip(end)
        .map_or_else(|| "na".into(), |(a, b)| b.saturating_sub(a).to_string())
}
fn pct(sorted: &[u128], p: usize) -> u128 {
    sorted[(p * sorted.len()).div_ceil(100) - 1]
}

#[tokio::test]
#[ignore = "invoked by compare_journal in a disposable subprocess"]
async fn run_writer() {
    let Some(root) = env::var_os("BACE_BENCH_CHILD") else {
        return;
    };
    let case = env::var("BACE_BENCH_CASE").unwrap();
    let mut fields = case.split_whitespace();
    let backend = fields.next().unwrap();
    let journal = backend != "sqlite";
    let rolling = matches!(backend, "rolling" | "players");
    let profile = env::var("BACE_JOURNAL_PROFILE").unwrap_or_default();
    let entry = matches!(
        profile.as_str(),
        "entry" | "portable" | "portable-concurrent" | "portable-writes"
    );
    let owners = fields.next().unwrap().parse::<usize>().unwrap();
    let waves = fields.next().unwrap().parse::<u32>().unwrap();
    let group = fields.next().unwrap().parse::<usize>().unwrap();
    assert!(
        (1..=10000).contains(&owners)
            && (1..=128).contains(&waves)
            && owners * waves as usize <= 10000
    );
    let path = Path::new(&root).join("data");
    let seeds = workload::fixture(owners);
    let mut store = None;
    let mut db = None;
    if backend == "players" {
        store = Some(portable::players(&path, &seeds, limits(group, waves)));
        drop(seeds);
    } else if journal {
        store = Some(
            if rolling {
                Journal::create_rolling(&path, seeds, limits(group, waves))
            } else {
                Journal::create(&path, seeds, limits(group, waves))
            }
            .unwrap(),
        );
    } else {
        fs::create_dir(&path).unwrap();
        db = Some(workload::initialize(&path, &seeds).await);
        drop(seeds);
    }
    // Simulate back-to-back overdue waves. Capture and codec construction are
    // measured separately. Mutation revisions skip coalesced intermediate states.
    let capture = Instant::now();
    let input: Vec<_> = (0..waves)
        .map(|round| workload::wave(owners, round))
        .collect();
    let capture_us = capture.elapsed().as_micros();
    let total = owners * waves as usize;
    let mut latency = Vec::with_capacity(total);
    let mut service = Vec::with_capacity(total);
    let mut wait = Vec::with_capacity(total);
    let mut mixed = Vec::new();
    let mut behind = Vec::new();
    let concurrent = matches!(profile.as_str(), "concurrent" | "portable-concurrent")
        .then(|| entry::Concurrent::start(&path, &mut store));
    let mut backpressure = 0;
    let mut commits = 0;
    let mut worst_checkpoint = 0;
    let start_cpu = cpu_ticks();
    let written = counter("/proc/self/io", "write_bytes:");
    let start = Instant::now();
    for wave in &input {
        let queued = Instant::now();
        for batches in wave.chunks(group) {
            let begin = Instant::now();
            if let Some(reader) = &concurrent {
                reader.submit(begin, &batches[0]);
            }
            if let Some(j) = &mut store {
                if !rolling && j.needs_checkpoint() {
                    j.checkpoint().unwrap();
                    worst_checkpoint = worst_checkpoint.max(begin.elapsed().as_micros());
                }
                let results = match j.commit_group(batches) {
                    Err(bace_db_journal::Error::Full) if rolling => {
                        backpressure += 1;
                        j.finish_checkpoint().unwrap();
                        j.commit_group(batches).unwrap()
                    }
                    other => other.unwrap(),
                };
                assert_eq!(results.len(), batches.len());
                for r in results {
                    r.unwrap();
                }
            } else {
                let results = grouped(db.as_ref().unwrap(), batches).await.unwrap();
                assert_eq!(results.len(), batches.len());
                for r in results {
                    r.unwrap();
                }
            }
            let done = Instant::now();
            if let Some(reader) = &concurrent {
                let (read, elapsed) = reader.complete();
                mixed.push(read);
                behind.push(elapsed);
            } else if entry && profile != "portable-writes" {
                mixed.push(entry::probe(store.as_mut(), db.as_ref(), &batches[0]).await);
                behind.push(begin.elapsed().as_micros());
            }
            commits += 1;
            for _ in batches {
                wait.push((begin - queued).as_micros());
                latency.push((done - queued).as_micros());
                service.push((done - begin).as_micros());
            }
        }
    }
    let drain = Instant::now();
    if let Some(j) = &mut store {
        j.finish_checkpoint().unwrap();
        worst_checkpoint = worst_checkpoint.max(j.stats().longest_checkpoint.as_micros());
    }
    let elapsed = start.elapsed();
    let drain_us = drain.elapsed().as_micros();
    if let Some(reader) = concurrent {
        reader.stop();
    }
    let cpu = delta(start_cpu, cpu_ticks());
    let io = delta(written, counter("/proc/self/io", "write_bytes:"));
    let rss = counter("/proc/self/status", "VmHWM:").map_or_else(|| "na".into(), |n| n.to_string());
    let disk: u64 = fs::read_dir(&path)
        .unwrap()
        .map(|e| e.unwrap().metadata().unwrap().len())
        .sum();
    let index = store.as_ref().map_or(0, |j| j.index_capacity_bytes());
    let syncs = store
        .as_ref()
        .map_or_else(|| "na".into(), |j| j.stats().syncs.to_string());
    let checkpoints = store.as_ref().map_or(0, |j| j.stats().checkpoints);
    let mut reads = Vec::new();
    if entry {
        let wave = input.last().unwrap();
        let stride = if owners.is_multiple_of(73) { 1 } else { 73 };
        for i in 0..owners {
            reads.push(entry::probe(store.as_mut(), db.as_ref(), &wave[i * stride % owners]).await);
        }
    }
    reads.sort_unstable();
    mixed.sort_unstable();
    behind.sort_unstable();
    let read_pct = |v: &[u128], p| if v.is_empty() { 0 } else { pct(v, p) };
    latency.sort_unstable();
    service.sort_unstable();
    wait.sort_unstable();
    println!(
        "metrics rate={:.2} p50_us={} p95_us={} p99_us={} wait99_us={} service99_us={} max_service_us={} capture_us={capture_us} commits={commits} syncs={syncs} checkpoints={checkpoints} max_checkpoint_us={worst_checkpoint} cpu_ticks={cpu} peak_kib={rss} written={io} disk={disk} index={index} overdue_5s={} drain_us={drain_us} backpressure={backpressure} mixed99_us={} behind99_us={} read50_us={} read95_us={} read99_us={}",
        total as f64 / elapsed.as_secs_f64(),
        pct(&latency, 50),
        pct(&latency, 95),
        pct(&latency, 99),
        pct(&wait, 99),
        pct(&service, 99),
        pct(&service, 100),
        wait.iter().filter(|w| **w > 5_000_000).count(),
        read_pct(&mixed, 99),
        read_pct(&behind, 99),
        read_pct(&reads, 50),
        read_pct(&reads, 95),
        read_pct(&reads, 99)
    );
    std::io::Write::flush(&mut std::io::stdout()).unwrap();
    std::process::exit(0);
}
