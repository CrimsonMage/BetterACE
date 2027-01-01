use crate::*;
use bace_persistence::{
    CharacterLease, OwnedSaveBatch, OwnershipState, SaveSnapshot, StoredAggregate,
};
use bace_storage_codec::{EntitySaveV1, PlayerSaveV1, PlayerSaveV6};
use bace_types::{EntityId, ObjectGuid, ObjectIdentity};
use std::{
    fs::{self, File},
    io::{self, Write},
    path::PathBuf,
};

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Fault {
    NoSpace,
    Sync,
    LostAck,
    BeforeHead,
    AfterHead,
}

pub(crate) fn before_write(f: Option<Fault>, file: &mut &File, bytes: &[u8]) -> Result<(), Error> {
    if f == Some(Fault::NoSpace) {
        file.write_all(&bytes[..bytes.len() / 2])?;
        return Err(Error::Uncertain(io::ErrorKind::StorageFull.into()));
    }
    Ok(())
}
pub(crate) fn sync_failure(f: Option<Fault>) -> Result<(), Error> {
    if f == Some(Fault::Sync) {
        return Err(Error::Uncertain(io::Error::other("sync failed")));
    }
    Ok(())
}
pub(crate) fn lost_ack(f: Option<Fault>) -> Result<(), Error> {
    if f == Some(Fault::LostAck) {
        return Err(Error::Uncertain(io::Error::other("lost reply")));
    }
    Ok(())
}
pub(crate) fn checkpoint_fault(f: Option<Fault>, published: bool) -> Result<(), Error> {
    if f == Some(if published {
        Fault::AfterHead
    } else {
        Fault::BeforeHead
    }) {
        if std::env::var_os("BACE_CHECKPOINT_CRASH_FIXTURE").is_some() {
            std::process::exit(75);
        }
        return Err(Error::Io(io::Error::other("checkpoint interruption")));
    }
    Ok(())
}

const FIRST: u32 = 0x5000_0001;
const SECOND: u32 = FIRST + 1;
const THIRD: u32 = FIRST + 2;
const FOURTH: u32 = FIRST + 3;

fn identity(id: u32) -> ObjectIdentity {
    ObjectIdentity {
        alias: EntityId(id),
        guid: ObjectGuid((1 << 32) + u64::from(id)),
    }
}
fn lease(id: u32) -> CharacterLease {
    CharacterLease {
        character_id: id,
        epoch: 3,
        state: OwnershipState::Online,
    }
}
fn bytes(id: u32, mutation_revision: u64) -> Vec<u8> {
    PlayerSaveV6::migrate_v1(PlayerSaveV1 {
        entity: EntitySaveV1 {
            object_id: id,
            template_revision: 1,
            mutation_revision,
            state: bace_content::WeenieV1 {
                schema_version: 1,
                weenie_id: 1,
                class_name: "journal_fixture".into(),
                weenie_type: 10,
                last_modified: None,
                properties: Default::default(),
            },
        },
        account_id: id.into(),
        name: format!("Player {id}"),
        metadata: Default::default(),
        quests: vec![],
    })
    .unwrap()
    .encode()
    .unwrap()
}
fn seed(id: u32) -> Seed {
    Seed {
        aggregate: StoredAggregate {
            object_id: id,
            persisted_version: 1,
            bytes: bytes(id, 1),
        },
        guid: identity(id).guid,
        lease: Some(lease(id)),
    }
}
fn change(id: u32, expected_version: i64) -> OwnedSaveBatch {
    let mutation_revision = expected_version as u64 * 2 + 1;
    OwnedSaveBatch {
        actor_identity: Some(identity(id)),
        leases: vec![lease(id)],
        item_identities: vec![],
        participants: vec![id],
        snapshots: vec![SaveSnapshot {
            object_id: id,
            expected_version,
            mutation_revision,
            bytes: bytes(id, mutation_revision),
        }],
    }
}
fn setup() -> (tempfile::TempDir, PathBuf, Journal) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test");
    let store = Journal::create(&path, (FIRST..=FOURTH).map(seed), Limits::default()).unwrap();
    (dir, path, store)
}
fn generation(j: &Journal) -> PathBuf {
    j.directory.join("current.journal")
}
#[test]
fn exclusive_ownership_and_exact_resolution() {
    let (_dir, path, mut j) = setup();
    assert!(Journal::open(&path, Limits::default()).is_err());
    assert!(Journal::create(&path, [seed(FIRST)], Limits::default()).is_err());
    let mut group = [
        change(FIRST, 1),
        change(SECOND, 2),
        change(THIRD, 1),
        change(FOURTH, 1),
    ];
    group[2].leases[0].epoch -= 1;
    group[3].snapshots[0].bytes = bytes(SECOND, 3);
    assert_eq!(j.resolve_owned_batch(&group[0]).unwrap(), None);
    let results = j.commit_group(&group).unwrap();
    assert!(results[1..].iter().all(Result::is_err));
    assert_eq!(j.stats().syncs, 1);
    assert_eq!(
        j.resolve_owned_batch(&group[0]).unwrap().as_ref(),
        results[0].as_ref().ok()
    );
    group[0].snapshots[0].mutation_revision += 1;
    assert!(j.resolve_owned_batch(&group[0]).is_err());
    group[0].snapshots[0].bytes = bytes(FIRST, 5);
    assert!(j.resolve_owned_batch(&group[0]).is_err());
    assert!(j.commit_group(&group).unwrap().iter().all(Result::is_err));
    assert_eq!(j.stats().syncs, 1);
    for id in SECOND..=FOURTH {
        assert_eq!(j.load(id).unwrap(), Some(seed(id).aggregate))
    }
}
#[test]
fn every_interrupted_group_prefix_recovers_only_prior_commits() {
    let (_dir, path, mut j) = setup();
    j.commit_group(&[change(FIRST, 1)]).unwrap()[0]
        .as_ref()
        .unwrap();
    let prior = j.end as usize;
    let file = generation(&j);
    let group = [change(FIRST, 2), change(SECOND, 1)];
    assert!(j.commit_group(&group).unwrap().iter().all(Result::is_ok));
    drop(j);
    let image = fs::read(&file).unwrap();
    for end in prior..=image.len() {
        fs::write(&file, &image[..end]).unwrap();
        let mut reopened = Journal::open(&path, Limits::default()).unwrap();
        let complete = end == image.len();
        for b in &group {
            assert_eq!(reopened.resolve_owned_batch(b).unwrap().is_some(), complete)
        }
        if !complete {
            assert_eq!(reopened.stats().recovered_tail_bytes, (end - prior) as u64);
            assert_eq!(fs::metadata(&file).unwrap().len(), prior as u64);
        }
    }
}
#[test]
fn corrupted_lengths_commits_and_interior_data_are_never_trimmed() {
    let (_dir, path, mut j) = setup();
    let file = generation(&j);
    let base = j.base as usize;
    j.commit_group(&[change(FIRST, 1)]).unwrap();
    let second = j.end as usize;
    j.commit_group(&[change(FIRST, 2)]).unwrap();
    drop(j);
    let image = fs::read(&file).unwrap();
    for at in [
        0,
        base - 1,
        base,
        base + 8,
        base + 20,
        base + 23,
        base + 24,
        base + 56,
        second - 1,
        second + 20,
        image.len() - 1,
    ] {
        let mut bad = image.clone();
        bad[at] ^= 0x80;
        fs::write(&file, &bad).unwrap();
        assert!(Journal::open(&path, Limits::default()).is_err(), "{at}");
        assert_eq!(fs::read(&file).unwrap(), bad);
    }
    fs::write(&file, &image).unwrap();
    let mut head = fs::read(path.join("current.journal")).unwrap();
    head[8] ^= 1;
    fs::write(path.join("current.journal"), head).unwrap();
    assert!(Journal::open(&path, Limits::default()).is_err());
}
#[test]
fn failed_attempts_block_writes_until_reopen_and_reconciliation() {
    for fault in [Fault::NoSpace, Fault::Sync, Fault::LostAck] {
        let (_dir, path, mut j) = setup();
        j.fault = Some(fault);
        let group = [change(FIRST, 1), change(SECOND, 1)];
        assert!(matches!(j.commit_group(&group), Err(Error::Uncertain(_))));
        assert!(matches!(j.commit_group(&group), Err(Error::Poisoned)));
        assert!(matches!(
            j.resolve_owned_batch(&group[0]),
            Err(Error::Poisoned)
        ));
        assert!(j.checkpoint().is_err());
        drop(j);
        let mut j = Journal::open(&path, Limits::default()).unwrap();
        for b in &group {
            assert_eq!(
                j.resolve_owned_batch(b).unwrap().is_some(),
                fault != Fault::NoSpace
            )
        }
        if fault == Fault::NoSpace {
            assert!(j.commit_group(&group).unwrap().iter().all(Result::is_ok))
        }
        assert_eq!(j.load(FIRST).unwrap().unwrap().persisted_version, 2);
    }
}
#[test]
fn checkpoint_interruptions_keep_one_complete_generation() {
    for fault in [Fault::BeforeHead, Fault::AfterHead] {
        let (_dir, path, mut j) = setup();
        j.commit_group(&[change(FIRST, 1)]).unwrap();
        j.fault = Some(fault);
        assert!(j.checkpoint().is_err());
        drop(j);
        let mut j = Journal::open(&path, Limits::default()).unwrap();
        assert_eq!(j.generation, if fault == Fault::BeforeHead { 1 } else { 2 });
        assert_eq!(j.load(FIRST).unwrap().unwrap().bytes, bytes(FIRST, 3));
        for version in 2..6 {
            j.commit_group(&[change(FIRST, version)]).unwrap()[0]
                .as_ref()
                .unwrap();
            j.checkpoint().unwrap();
            assert_eq!(fs::read_dir(&path).unwrap().count(), 2);
        }
        drop(j);
        let mut reopened = Journal::open(&path, Limits::default()).unwrap();
        assert_eq!(reopened.load(FIRST).unwrap().unwrap().persisted_version, 6);
        assert_eq!(reopened.stats().replayed, 0);
    }
}
#[test]
fn bounded_prefix_never_skips_a_conflict_and_checkpoint_pressure_retains_work() {
    let (_dir, _path, mut j) = setup();
    j.limits.checkpoint_bytes = 1;
    let queue = [
        change(FIRST, 1),
        change(SECOND, 1),
        change(FIRST, 2),
        change(THIRD, 1),
    ];
    assert_eq!(group_prefix(&queue, 1).unwrap(), 1);
    assert_eq!(group_prefix(&queue, 16).unwrap(), 2);
    assert!(j.commit_group(&queue).is_err());
    j.commit_group(&queue[..2]).unwrap();
    assert!(matches!(j.commit_group(&queue[2..]), Err(Error::Full)));
    j.checkpoint().unwrap();
    assert!(
        j.commit_group(&queue[2..])
            .unwrap()
            .iter()
            .all(Result::is_ok)
    );
    let mut invalid = change(THIRD, 2);
    invalid.snapshots[0].expected_version = i64::MAX;
    assert!(j.resolve_owned_batch(&invalid).is_err());
    invalid.participants.resize(1025, 0);
    assert!(group_prefix(&[invalid], 16).is_err());
}

#[test]
fn bounded_dirty_queue_preserves_deadlines_and_newer_revisions_under_pressure() {
    use bace_persistence::DirtySaves;
    use std::time::Duration;

    let (_dir, _path, mut journal) = setup();
    let mut dirty = DirtySaves::new(4);
    let snapshot = |id, revision, expected_version| SaveSnapshot {
        object_id: id,
        expected_version,
        mutation_revision: revision,
        bytes: bytes(id, revision),
    };
    for id in (FIRST..=FOURTH).rev() {
        dirty.mark_at(snapshot(id, 2, 1), Duration::ZERO).unwrap();
    }
    assert!(dirty.mark(snapshot(FOURTH + 1, 2, 1)).is_err());
    let mut versions = [1; 4];
    let mut serviced = vec![];
    for turn in 0..4 {
        let now = Duration::from_secs(5 + turn * 5);
        dirty
            .mark_at(snapshot(FIRST, 3 + turn, versions[0]), now)
            .unwrap();
        let selected = dirty.due(now);
        let queue: Vec<_> = selected
            .into_iter()
            .map(|s| {
                let mut batch = change(s.object_id, s.expected_version);
                batch.snapshots = vec![s];
                batch
            })
            .collect();
        let n = group_prefix(&queue, 1).unwrap();
        for batch in &queue[n..] {
            dirty.failed(&batch.snapshots[0]).unwrap();
            let id = batch.leases[0].character_id;
            if !serviced.contains(&id) {
                assert_eq!(dirty.dirty_since(id), Some(Duration::ZERO));
            }
        }
        let ack = journal
            .commit_group(&queue[..n])
            .unwrap()
            .pop()
            .unwrap()
            .unwrap()
            .pop()
            .unwrap();
        let id = ack.object_id;
        serviced.push(id);
        // A mutation arrives while the older completion is still in transit.
        dirty
            .mark_at(
                snapshot(id, 20 + turn, versions[(id - FIRST) as usize]),
                now,
            )
            .unwrap();
        dirty.acknowledge(&ack).unwrap();
        assert!(!dirty.is_object_clean(id));
        versions[(id - FIRST) as usize] = ack.persisted_version;
    }
    assert_eq!(serviced, [FOURTH, THIRD, SECOND, FIRST]);
    for s in dirty.drain_ready() {
        let mut batch = change(s.object_id, s.expected_version);
        batch.snapshots = vec![s];
        let result = journal.commit_group(&[batch]).unwrap();
        dirty.acknowledge(&result[0].as_ref().unwrap()[0]).unwrap();
    }
    assert!(dirty.is_clean());
}

#[test]
fn seed_and_index_integrity_are_checked_before_publication() {
    let dir = tempfile::tempdir().unwrap();
    let bad = dir.path().join("duplicate");
    let mut other = seed(SECOND);
    other.guid = seed(FIRST).guid;
    assert!(Journal::create(&bad, [seed(FIRST), other], Limits::default()).is_err());
    assert!(!bad.join("current.journal").exists());
    let (_dir, path, mut j) = setup();
    let file = generation(&j);
    let mut raw = fs::read(&file).unwrap();
    raw[j.index.read().unwrap()[&FIRST].offset as usize + 53] ^= 1;
    fs::write(&file, raw).unwrap();
    assert!(j.load(FIRST).is_err());
    assert!(j.commit_group(&[change(FIRST, 1)]).is_err());
    assert!(j.checkpoint().is_err());
    drop(j);
    assert!(Journal::open(&path, Limits::default()).is_err());
}

#[test]
fn process_exit_during_checkpoint_releases_lock_and_keeps_committed_data() {
    const CHILD_PATH: &str = "BACE_CHECKPOINT_CRASH_FIXTURE";
    if let Some(dir) = std::env::var_os(CHILD_PATH) {
        let path = PathBuf::from(dir);
        let mut j = Journal::create(&path, [seed(FIRST)], Limits::default()).unwrap();
        j.commit_group(&[change(FIRST, 1)]).unwrap()[0]
            .as_ref()
            .unwrap();
        j.fault = Some(if std::env::var_os("BACE_AFTER_RENAME").is_some() {
            Fault::AfterHead
        } else {
            Fault::BeforeHead
        });
        j.checkpoint().unwrap();
        panic!("checkpoint crash was not injected");
    }

    for after in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("crash");
        let mut child = std::process::Command::new(std::env::current_exe().unwrap());
        child
            .args([
                "--exact",
                "tests::process_exit_during_checkpoint_releases_lock_and_keeps_committed_data",
            ])
            .env(CHILD_PATH, &path)
            .env_remove("BACE_AFTER_RENAME");
        if after {
            child.env("BACE_AFTER_RENAME", "1");
        }
        let result = child.output().unwrap();
        assert_eq!(
            result.status.code(),
            Some(75),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let mut j = Journal::open(&path, Limits::default()).unwrap();
        assert_eq!(j.generation, if after { 2 } else { 1 });
        assert_eq!(j.load(FIRST).unwrap().unwrap().bytes, bytes(FIRST, 3));
        assert_eq!(fs::read_dir(&path).unwrap().count(), 2);
    }
}

#[test]
fn stalled_checkpoint_keeps_new_writes_visible_and_applies_bounded_backpressure() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rolling");
    let limits = Limits {
        checkpoint_bytes: 1,
        ..Limits::default()
    };
    let mut journal = Journal::create_rolling(&path, (FIRST..=FOURTH).map(seed), limits).unwrap();
    let (release, gate) = std::sync::mpsc::channel();
    journal.gate = Some(gate);
    let initial = [change(FIRST, 1), change(SECOND, 1)];
    assert!(
        journal
            .commit_group(&initial)
            .unwrap()
            .iter()
            .all(Result::is_ok)
    );
    let newer = [change(FIRST, 2)];
    assert!(journal.commit_group(&newer).unwrap()[0].is_ok());
    assert!(journal.poll_checkpoint().unwrap());
    for (id, revision) in [(FIRST, 5), (SECOND, 3), (THIRD, 1)] {
        assert_eq!(
            journal.load_owner(lease(id)).unwrap()[0].bytes,
            bytes(id, revision)
        );
    }
    let blocked = [change(SECOND, 2)];
    assert!(matches!(journal.commit_group(&blocked), Err(Error::Full)));
    assert!(journal.resolve_owned_batch(&blocked[0]).unwrap().is_none());
    release.send(()).unwrap();
    journal.finish_checkpoint().unwrap();
    assert!(journal.resolve_owned_batch(&newer[0]).unwrap().is_some());
    assert!(journal.commit_group(&blocked).unwrap()[0].is_ok());
    journal.checkpoint().unwrap();
    assert_eq!(journal.stats().checkpoints, 3);
    drop(journal);
    let mut reopened = Journal::open(&path, limits).unwrap();
    assert_eq!(reopened.stats().replayed, 0);
    assert!(reopened.resolve_owned_batch(&newer[0]).unwrap().is_some());
    assert!(reopened.resolve_owned_batch(&blocked[0]).unwrap().is_some());
    assert_eq!(fs::read_dir(path).unwrap().count(), 4);
}

#[test]
fn rolling_crash_during_publication_recovers_concurrent_commits() {
    const CHILD: &str = "BACE_CHECKPOINT_CRASH_FIXTURE";
    let limits = Limits {
        checkpoint_bytes: 1,
        ..Limits::default()
    };
    if let Some(dir) = std::env::var_os(CHILD) {
        let mut j = Journal::create_rolling(&PathBuf::from(dir), [seed(FIRST)], limits).unwrap();
        let (release, gate) = std::sync::mpsc::channel();
        j.gate = Some(gate);
        j.fault = Some(if std::env::var_os("BACE_AFTER_RENAME").is_some() {
            Fault::AfterHead
        } else {
            Fault::BeforeHead
        });
        for version in 1..=2 {
            assert!(j.commit_group(&[change(FIRST, version)]).unwrap()[0].is_ok());
        }
        release.send(()).unwrap();
        j.finish_checkpoint().unwrap();
        panic!("crash was not injected");
    }
    for after in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("crash");
        let mut child = std::process::Command::new(std::env::current_exe().unwrap());
        child
            .args([
                "--exact",
                "tests::rolling_crash_during_publication_recovers_concurrent_commits",
            ])
            .env(CHILD, &path)
            .env_remove("BACE_AFTER_RENAME");
        if after {
            child.env("BACE_AFTER_RENAME", "1");
        }
        let result = child.output().unwrap();
        assert_eq!(
            result.status.code(),
            Some(75),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let mut j = Journal::open(&path, limits).unwrap();
        assert_eq!(j.stats().replayed, if after { 1 } else { 2 });
        assert!(j.resolve_owned_batch(&change(FIRST, 2)).unwrap().is_some());
        j.finish_checkpoint().unwrap();
        assert!(j.commit_group(&[change(FIRST, 3)]).unwrap()[0].is_ok());
        j.finish_checkpoint().unwrap();
        drop(j);
        let mut j = Journal::open(&path, limits).unwrap();
        assert!(j.resolve_owned_batch(&change(FIRST, 3)).unwrap().is_some());
    }
}

#[test]
fn rolling_failure_poison_and_torn_active_recovery() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("failure");
    let mut j = Journal::create_rolling(&path, [seed(FIRST)], Limits::default()).unwrap();
    j.commit_group(&[change(FIRST, 1)]).unwrap();
    j.fault = Some(Fault::BeforeHead);
    assert!(j.checkpoint().is_err());
    assert!(matches!(j.load(FIRST), Err(Error::Poisoned)));
    drop(j);
    let mut j = Journal::open(&path, Limits::default()).unwrap();
    j.fault = Some(Fault::NoSpace);
    assert!(matches!(
        j.commit_group(&[change(FIRST, 2)]),
        Err(Error::Uncertain(_))
    ));
    drop(j);
    let mut j = Journal::open(&path, Limits::default()).unwrap();
    assert!(j.stats().recovered_tail_bytes > 0);
    assert!(j.resolve_owned_batch(&change(FIRST, 1)).unwrap().is_some());
    drop(j);
    fs::remove_file(path.join("tail-1.journal")).unwrap();
    assert!(Journal::open(&path, Limits::default()).is_err());
}

#[test]
fn worker_retires_frozen_layers_before_writer_poll_and_keeps_pinned_reads_valid() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("swap");
    let mut j = Journal::create_rolling(
        &path,
        [seed(FIRST), seed(SECOND)],
        Limits {
            checkpoint_bytes: 1,
            ..Limits::default()
        },
    )
    .unwrap();
    let mut reader = j.entry_reader().unwrap();
    let (release, gate) = std::sync::mpsc::channel();
    j.gate = Some(gate);
    assert!(j.commit_group(&[change(FIRST, 1)]).unwrap()[0].is_ok());
    assert!(j.commit_group(&[change(FIRST, 2)]).unwrap()[0].is_ok());
    let (file, row) = {
        let index = j.index.read().unwrap();
        let sealed = index.sealed.as_ref().unwrap();
        (sealed.file.clone(), sealed.rows[&FIRST])
    };
    release.send(()).unwrap();
    let Some(crate::rolling::Maintenance::Running(worker)) = &j.rolling else {
        panic!("worker missing");
    };
    let start = std::time::Instant::now();
    while !worker.is_finished() {
        assert!(start.elapsed() < std::time::Duration::from_secs(10));
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(j.index.read().unwrap().sealed.is_none());
    assert_eq!(
        crate::store::read_row(&file, FIRST, row).unwrap().bytes,
        bytes(FIRST, 3)
    );
    assert_eq!(
        reader.load_owner(lease(FIRST)).unwrap()[0].bytes,
        bytes(FIRST, 5)
    );
    assert_eq!(j.load(SECOND).unwrap().unwrap(), seed(SECOND).aggregate);
    j.finish_checkpoint().unwrap();
}

#[test]
fn reader_does_not_block_on_sync_or_leak_unacknowledged_bytes() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("read");
    let mut j = Journal::create_rolling(&path, [seed(FIRST)], Limits::default()).unwrap();
    let mut reader = j.entry_reader().unwrap();
    assert!(j.entry_reader().is_err());
    let (ready, staged) = std::sync::mpsc::channel();
    let (release, gate) = std::sync::mpsc::channel();
    j.sync_gate = Some((ready, gate));
    let worker = std::thread::spawn(move || {
        assert!(j.commit_group(&[change(FIRST, 1)]).unwrap()[0].is_ok());
        j
    });
    staged.recv().unwrap();
    assert_eq!(
        reader.load_owner(lease(FIRST)).unwrap(),
        [seed(FIRST).aggregate]
    );
    release.send(()).unwrap();
    let mut j = worker.join().unwrap();
    assert_eq!(
        reader.load_owner(lease(FIRST)).unwrap()[0].bytes,
        bytes(FIRST, 3)
    );
    j.checkpoint().unwrap();
    assert_eq!(
        reader.load_owner(lease(FIRST)).unwrap()[0].bytes,
        bytes(FIRST, 3)
    );
    j.fault = Some(Fault::Sync);
    assert!(j.commit_group(&[change(FIRST, 2)]).is_err());
    assert!(matches!(
        reader.load_owner(lease(FIRST)),
        Err(Error::Poisoned)
    ));
    drop(j);
    assert!(matches!(
        reader.load_owner(lease(FIRST)),
        Err(Error::Poisoned)
    ));
}

#[test]
fn recovery_never_trims_a_sealed_segment_or_skips_a_bad_successor() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("segments");
    let limits = Limits {
        checkpoint_bytes: 1,
        ..Limits::default()
    };
    let mut j = Journal::create_rolling(&path, [seed(FIRST)], limits).unwrap();
    j.fault = Some(Fault::BeforeHead);
    for version in 1..=2 {
        assert!(j.commit_group(&[change(FIRST, version)]).unwrap()[0].is_ok());
    }
    assert!(j.finish_checkpoint().is_err());
    drop(j);
    let head = path.join("current.journal");
    let old = fs::read(&head).unwrap();
    let first = path.join("tail-1.journal");
    let second = path.join("tail-2.journal");
    let sealed = fs::read(&first).unwrap();
    let active = fs::read(&second).unwrap();

    let short = &sealed[..sealed.len() - 1];
    fs::write(&first, short).unwrap();
    assert!(matches!(
        Journal::open(&path, limits),
        Err(Error::Corrupt(_))
    ));
    assert_eq!(fs::read(&first).unwrap(), short);
    fs::write(&first, &sealed).unwrap();

    let mut damaged = active.clone();
    *damaged.last_mut().unwrap() ^= 1;
    for wrong in [sealed, damaged] {
        fs::write(&second, &wrong).unwrap();
        assert!(matches!(
            Journal::open(&path, limits),
            Err(Error::Corrupt(_))
        ));
        assert_eq!(fs::read(&second).unwrap(), wrong);
        assert_eq!(fs::read(&head).unwrap(), old);
    }
    fs::write(&second, &active[..active.len() - 1]).unwrap();
    let mut j = Journal::open(&path, limits).unwrap();
    assert!(j.resolve_owned_batch(&change(FIRST, 1)).unwrap().is_some());
    assert!(j.resolve_owned_batch(&change(FIRST, 2)).unwrap().is_none());
    assert_eq!(j.stats().recovered_tail_bytes as usize, active.len() - 1);
    j.finish_checkpoint().unwrap();
}
mod database;
mod sessions;
