//! Storage-only, ready-to-write waves. The same snapshots are exported for
//! the optional service adapters. No runtime queue or password cost here.
use super::super::{grouped, portable::write_row};
use super::*;
use bace_persistence::OwnedSaveBatch;
use std::{
    fs::File,
    io::{BufRead, BufWriter, Read, Write},
    time::Duration,
};

const WIDTHS: [usize; 4] = [1, 4, 8, 16];
const ROUNDS: usize = 4;

fn export(path: &Path) {
    let mut out = BufWriter::new(File::create_new(path).unwrap());
    out.write_all(b"BACEGRP1").unwrap();
    let mut alias = 0x8000_0000;
    for i in 0..CHARACTERS {
        write_row(&mut out, FIRST + i, 2, &snapshot(i, 2).bytes);
        for _ in 0..item_count(i) {
            write_row(&mut out, alias, 1, &entity(alias, 1).encode_item().unwrap());
            alias += 1;
        }
    }
    let ids = selection();
    for wave in 0..ROUNDS * WIDTHS.len() {
        for &i in &ids {
            write_row(
                &mut out,
                FIRST + i,
                wave as i64 + 2,
                &snapshot(i, wave as u32 + 3).bytes,
            );
        }
    }
    out.flush().unwrap();
}

async fn verify(db: &SqliteStore, ids: &[u32], version: u32) {
    for &i in ids {
        let stored = db.load(FIRST + i).await.unwrap().unwrap();
        assert_eq!(stored.persisted_version, i64::from(version));
        assert_eq!(stored.bytes, snapshot(i, version).bytes);
    }
}

async fn wave(writer: &SqliteStore, batches: &[OwnedSaveBatch], width: usize, round: usize) {
    let native = writer.supports_routine_groups();
    let before = if let Some(game) = &writer.game {
        Some(game.stats().await.unwrap())
    } else {
        None
    };
    let mut samples = Vec::with_capacity(SAMPLE.div_ceil(width));
    let start = Instant::now();
    for chunk in batches.chunks(width) {
        let begin = Instant::now();
        let results = if chunk.len() == 1 {
            vec![writer.save_owned_batch(&chunk[0]).await]
        } else if native {
            writer.save_routine_group(chunk.to_vec()).await.unwrap()
        } else {
            grouped(writer, chunk).await.unwrap()
        };
        samples.push(begin.elapsed().as_nanos());
        assert_eq!(results.len(), chunk.len());
        for (result, b) in results.into_iter().zip(chunk) {
            let acks = result.unwrap();
            let s = &b.snapshots[0];
            assert_eq!(acks.len(), 1);
            assert_eq!(acks[0].object_id, s.object_id);
            assert_eq!(acks[0].persisted_version, s.expected_version + 1);
            assert_eq!(acks[0].mutation_revision, s.mutation_revision);
        }
    }
    let elapsed = start.elapsed().as_nanos();
    if let (Some(before), Some(game)) = (before, &writer.game) {
        let after = game.stats().await.unwrap();
        assert_eq!(after.tail_syncs - before.tail_syncs, samples.len() as u64);
        let write = (after.tail_write_time - before.tail_write_time).as_nanos();
        let sync = (after.tail_sync_time - before.tail_sync_time).as_nanos();
        let publish = (after.tail_publish_time - before.tail_publish_time).as_nanos();
        let bytes = after.tail_bytes - before.tail_bytes;
        let checkpoints = after.checkpoints - before.checkpoints;
        println!("tail,{round},{width},{bytes},{write},{sync},{publish},{checkpoints}");
    }
    samples.sort_unstable();
    let p = |q: usize| samples[(q * samples.len()).div_ceil(100) - 1];
    let engine = if native { "cp05" } else { "sqlite" };
    println!(
        "groups,{engine},{round},{width},{SAMPLE},{},{elapsed},{},{},{}",
        samples.len(),
        p(50),
        p(99),
        p(100)
    );
}

// The SQL service driver runs one wave while Rust is parked outside
// its timing window. The handshake checks both order and group size.
fn service_turn(round: usize, width: usize) {
    let token = format!("turn,{round},{width}");
    println!("{token}");
    std::io::stdout().flush().unwrap();
    let mut reply = String::new();
    std::io::stdin()
        .lock()
        .take(64)
        .read_line(&mut reply)
        .unwrap();
    assert_eq!(reply.trim(), token);
}

#[tokio::test]
#[ignore = "release grouped shard comparison or synthetic export"]
async fn grouped_shard() {
    let root = std::env::var_os("BACE_JOURNAL_DISK").unwrap();
    if std::env::var_os("BACE_GROUP_EXPORT").is_some() {
        export(&Path::new(&root).join("groups.bin"));
        return;
    }
    let dir = tempfile::tempdir_in(root).unwrap();
    let path = |native| dir.path().join(if native { "journal" } else { "sqlite" });
    let ids = selection();
    let paired = std::env::var_os("BACE_GROUP_SERVICE").is_some();
    let mut stores = Vec::new();
    for native in [true, false] {
        if paired && !native {
            break;
        }
        populate(&path(native), native).await;
        let db = open(&path(native), native).await;
        db.migrate().await.unwrap();
        let mut owner = db.acquire_world_owner().await.unwrap();
        assert_eq!(
            owner.recover_characters().await.unwrap(),
            u64::from(CHARACTERS)
        );
        let mut batches = Vec::new();
        for &i in &ids {
            let id = FIRST + i;
            let lease = db.character_lease(id).await.unwrap().unwrap();
            let load = db.begin_login(lease).await.unwrap();
            let receipt = db.finish_login_receipt(load.lease).await.unwrap();
            batches.push(OwnedSaveBatch {
                participants: vec![id],
                leases: vec![receipt.lease],
                actor_identity: Some(load.identity),
                item_identities: vec![],
                snapshots: vec![snapshot(i, 3)],
            });
        }
        verify(&db, &ids, 2).await;
        let writer = db.reserved_writer(Duration::from_secs(30)).await.unwrap();
        stores.push((native, db, owner, writer, batches));
    }
    if paired {
        service_turn(0, 0);
    }
    let mut version = 2;
    for round in 0..ROUNDS {
        for step in 0..WIDTHS.len() {
            version += 1;
            let width = WIDTHS[(round + step) % WIDTHS.len()];
            if paired && round % 2 == 1 {
                service_turn(round, width);
            }
            for (_, db, _, writer, batches) in &mut stores {
                for (&i, b) in ids.iter().zip(&mut *batches) {
                    b.snapshots[0] = snapshot(i, version);
                }
                wave(writer, batches, width, round).await;
                verify(db, &ids, version).await;
            }
            if paired && round % 2 == 0 {
                service_turn(round, width);
            }
        }
        stores.reverse();
    }
    for (native, db, owner, writer, _) in stores {
        writer.close().await;
        owner.close().await.unwrap();
        db.close().await;
        let recovered = open(&path(native), native).await;
        verify(&recovered, &ids, version).await;
        recovered.close().await;
    }
}
