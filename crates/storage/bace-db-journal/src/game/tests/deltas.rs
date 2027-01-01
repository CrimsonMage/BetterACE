use super::*;

fn records(version: i64, tail: u8) -> Changes {
    (1..=3)
        .map(|id| {
            let mut bytes = version.to_le_bytes().to_vec();
            bytes.extend(vec![id as u8; (version * 5) as usize]);
            bytes.extend(vec![tail; 4096]);
            (Key::Row(id), Some(Arc::from(bytes)))
        })
        .collect()
}

fn base(tail: u8) -> Tables {
    let mut state = Tables::default();
    let full = state.encode(&records(1, tail)).unwrap();
    assert!(full.starts_with(b"TX05"));
    state.apply(&full).unwrap();
    state
}

#[test]
fn truncated_damaged_duplicate_or_wrong_base_delta_never_partially_publishes() {
    let mut state = base(0);
    let new = records(2, 0);
    let compact = state.encode(&new).unwrap();
    assert!(compact.starts_with(b"DX05"));
    assert!(compact.len() < 1024);
    let original = records(1, 0);
    for i in 0..compact.len() {
        assert!(state.apply(&compact[..i]).is_err());
        let mut corrupt = compact.clone();
        corrupt[i] ^= 0x80;
        assert!(state.apply(&corrupt).is_err());
    }
    for range in [40..44, 44..48] {
        let mut corrupt = compact.clone();
        corrupt[range].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(state.apply(&corrupt).is_err());
    }
    let mut duplicate = compact.clone();
    duplicate.extend(&compact[36..]);
    assert!(state.apply(&duplicate).is_err());
    for (key, value) in original {
        assert_eq!(state.get(&key), value.as_deref());
    }
    assert!(base(7).apply(&compact).is_err());
    state.apply(&compact).unwrap();
    assert!(state.apply(&compact).is_err());
    for (key, value) in new {
        assert_eq!(state.get(&key), value.as_deref());
    }
    let changed = state.encode(&records(3, 7)).unwrap();
    assert!(changed.starts_with(b"TX05"));
    state.apply(&changed).unwrap();
    for (key, value) in records(3, 7) {
        assert_eq!(state.get(&key), value.as_deref());
    }
}

#[test]
fn compact_commits_survive_rotation_interruption_and_lost_ack() {
    for fault in [Fault::NoSpace, Fault::Sync, Fault::LostAck] {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("db");
        let limits = Limits {
            checkpoint_bytes: 1 << 20,
            ..Default::default()
        };
        let mut db = GameDatabase::create(&path, limits).unwrap();
        let saves = |v: i64| -> Vec<_> {
            (1..=16)
                .map(|id| {
                    let mut bytes = vec![id as u8; 4096];
                    bytes[1] = v as u8;
                    SaveSnapshot {
                        bytes,
                        ..row(id, v)
                    }
                })
                .collect()
        };
        db.transaction(|tx| tx.save_batch(&saves(0))).unwrap();
        db.checkpoint().unwrap();
        let before = db.stats().tail_bytes;
        db.transaction(|tx| tx.save_batch(&saves(1))).unwrap();
        assert!(db.stats().tail_bytes - before < 4096);
        db.0.fault = Some(fault);
        assert!(matches!(
            db.transaction(|tx| tx.save_batch(&saves(2))),
            Err(Error::Uncertain(_))
        ));
        drop(db);
        let mut db = GameDatabase::open(&path, limits).unwrap();
        let version = db.transaction(|tx| tx.version(1)).unwrap();
        match fault {
            Fault::NoSpace => assert_eq!(version, 2),
            Fault::LostAck => assert_eq!(version, 3),
            _ => assert!([2, 3].contains(&version)),
        }
        for _ in 0..2 {
            for s in saves(version - 1) {
                let stored = db.transaction(|tx| tx.load(s.object_id)).unwrap().unwrap();
                assert_eq!(stored.persisted_version, version);
                assert_eq!(stored.bytes, s.bytes);
            }
            db.checkpoint().unwrap();
            drop(db);
            db = GameDatabase::open(&path, limits).unwrap();
        }
    }
}
