use super::*;
use std::io::{Seek, SeekFrom, Write};

fn limits(mib: u64) -> Limits {
    Limits {
        checkpoint_bytes: mib << 20,
        ..Default::default()
    }
}

#[test]
fn old_tail_rotates_into_extended_segments_and_reopens_with_small_limits() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("db");
    let mut db = GameDatabase::create(&path, limits(4)).unwrap();
    db.transaction(|tx| tx.save_batch(&[row(1, 0)])).unwrap();
    drop(db);
    let mut db = GameDatabase::open(&path, limits(6)).unwrap();
    assert_eq!(db.0.base, 0);
    db.checkpoint().unwrap();
    db.transaction(|tx| tx.save_batch(&[row(1, 1)])).unwrap();
    db.checkpoint().unwrap();
    assert_eq!(db.0.base, 16);
    assert_eq!(db.0.end, db.0.base);
    assert_eq!(db.0.file.metadata().unwrap().len(), (6 << 20) + 16);
    let large = SaveSnapshot {
        bytes: vec![12; (4 << 20) + 128],
        ..row(2, 0)
    };
    db.transaction(|tx| tx.save_batch(std::slice::from_ref(&large)))
        .unwrap();
    let end = db.0.end;
    assert!(end > 4 << 20);
    drop(db);
    let mut db = GameDatabase::open(&path, limits(1)).unwrap();
    assert_eq!(db.0.end, end);
    assert_eq!(
        db.transaction(|tx| tx.load(2)).unwrap().unwrap().bytes,
        large.bytes
    );
    db.transaction(|tx| tx.save_batch(&[row(1, 2)])).unwrap();
    drop(db);
    let mut db = GameDatabase::open(&path, limits(1)).unwrap();
    assert_eq!(db.transaction(|tx| tx.version(1)).unwrap(), 3);
}

#[test]
fn extended_segment_rejects_bad_tag_and_interior_damage_in_both_tails() {
    for (file, offset) in [
        (1, 1),
        (1, 16 + 56),
        (1, (4 << 20) + 32),
        (2, (4 << 20) + 32),
    ] {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("db");
        let mut db = GameDatabase::create(&path, limits(5)).unwrap();
        db.transaction(|tx| tx.save_batch(&[row(1, 0)])).unwrap();
        drop(db);
        let mut f = std::fs::File::options()
            .write(true)
            .open(path.join(format!("tail-{file}.journal")))
            .unwrap();
        f.seek(SeekFrom::Start(offset)).unwrap();
        f.write_all(&[0; 8]).unwrap();
        f.sync_all().unwrap();
        drop(f);
        assert!(matches!(
            GameDatabase::open(&path, limits(1)),
            Err(Error::Corrupt(_))
        ));
    }
}

#[test]
fn v6_fast_path_rejects_corruption_schema_downgrade_and_identity_change() {
    use bace_storage_codec::PlayerSaveV6;
    let d = tempfile::tempdir().unwrap();
    let mut db = GameDatabase::create(&d.path().join("db"), limits(1)).unwrap();
    let (v1, l) = db
        .transaction(|tx| Ok(super::staff_storage::player(tx, 1)))
        .unwrap();
    let id = l.character_id;
    let mut player = PlayerSaveV6::migrate_v1(v1.clone()).unwrap();
    player.player.entity.mutation_revision = 2;
    let change = SaveSnapshot {
        bytes: player.encode().unwrap(),
        ..row(id, 1)
    };
    db.transaction(|tx| tx.save_offline(l, &change)).unwrap();
    let mut damaged = change.bytes.clone();
    damaged[23] ^= 1;
    let mut forged = player.clone();
    forged.player.name = "changed".into();
    for bytes in [damaged, forged.encode().unwrap(), v1.encode().unwrap()] {
        assert!(
            db.transaction(|tx| tx.save_offline(
                l,
                &SaveSnapshot {
                    bytes,
                    ..row(id, 2)
                }
            ))
            .is_err()
        );
        assert_eq!(db.transaction(|tx| tx.version(id)).unwrap(), 2);
    }
    player.player.entity.mutation_revision = 3;
    let good = SaveSnapshot {
        bytes: player.encode().unwrap(),
        ..row(id, 2)
    };
    db.transaction(|tx| tx.save_offline(l, &good)).unwrap();
    assert_eq!(
        db.transaction(|tx| tx.load(id)).unwrap().unwrap().bytes,
        good.bytes
    );
}
