use super::*;

fn empty() -> (tempfile::TempDir, PathBuf, Journal) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("characters");
    let store = Journal::create_players(&path, Limits::default()).unwrap();
    (dir, path, store)
}

fn add(j: &mut Journal, id: u32) -> CharacterLease {
    j.create_character(identity(id), bytes(id, 1)).unwrap()
}

#[test]
fn names_guids_and_aliases_survive_rotation_including_new_players() {
    let (_dir, path, mut j) = empty();
    let mut reader = j.entry_reader().unwrap();
    let first = add(&mut j, FIRST);
    assert_eq!(reader.load_owner(first).unwrap()[0].bytes, bytes(FIRST, 1));
    let (send, recv) = std::sync::mpsc::channel();
    j.gate = Some(recv);
    crate::rolling::start(&mut j).unwrap();
    let second = add(&mut j, SECOND);
    send.send(()).unwrap();
    j.finish_checkpoint().unwrap();
    j.checkpoint().unwrap();
    drop(j);
    let mut j = Journal::open_fenced(&path, Limits::default()).unwrap();
    assert_eq!(j.character_lease(SECOND).unwrap(), Some(second));
    assert_eq!(
        j.character_by_name(&format!("PLAYER {FIRST}")).unwrap(),
        Some(FIRST)
    );
    assert!(
        j.create_character(identity(FIRST), bytes(FIRST, 1))
            .is_err()
    );
    let duplicate = ObjectIdentity {
        guid: identity(SECOND).guid,
        ..identity(THIRD)
    };
    assert!(j.create_character(duplicate, bytes(THIRD, 1)).is_err());
    let mut third = PlayerSaveV6::decode(&bytes(THIRD, 1)).unwrap();
    third.player.name = format!("PLAYER {FIRST}");
    assert!(
        j.create_character(identity(THIRD), third.encode().unwrap())
            .is_err()
    );
    assert_eq!(j.character_lease(THIRD).unwrap(), None);
    assert_eq!(j.stats().commits, 0);
}

#[test]
fn restart_fences_loading_online_and_logging_out_but_keeps_offline_epochs() {
    let (_dir, path, mut j) = empty();
    let first = add(&mut j, FIRST);
    let second = add(&mut j, SECOND);
    let third = add(&mut j, THIRD);
    let fourth = add(&mut j, FOURTH);
    let first = j.begin_login(first).unwrap();
    let second = j.begin_login(second).unwrap();
    let second = j.finish_login(second).unwrap();
    let third = j.begin_login(third).unwrap();
    let third = j.finish_login(third).unwrap();
    let third = j.begin_logout(third).unwrap();
    j.checkpoint().unwrap();
    drop(j);
    let mut j = Journal::open_fenced(&path, Limits::default()).unwrap();
    assert_eq!(j.stats().syncs, 1, "three session fences share one sync");
    for stale in [first, second, third] {
        let offline = CharacterLease {
            epoch: stale.epoch + 1,
            state: OwnershipState::Offline,
            ..stale
        };
        assert_eq!(
            j.character_lease(stale.character_id).unwrap(),
            Some(offline)
        );
        assert!(j.load_owner(stale).is_err());
        let mut b = change(stale.character_id, 1);
        b.leases[0] = stale;
        assert!(j.commit_group(&[b]).unwrap()[0].is_err());
    }
    assert_eq!(j.character_lease(FOURTH).unwrap(), Some(fourth));
    drop(j);
    let mut j = Journal::open_fenced(&path, Limits::default()).unwrap();
    assert_eq!(j.stats().commits, 0);
    for (id, count) in [(FIRST, 1), (SECOND, 2), (THIRD, 2)] {
        let offline = j.character_lease(id).unwrap().unwrap();
        let loading = j.begin_login(offline).unwrap();
        assert_eq!(j.finish_login_receipt(loading).unwrap().total_logins, count);
    }
}

#[test]
fn lost_login_ack_and_interrupted_logout_have_unambiguous_results() {
    let (_dir, path, mut j) = empty();
    let offline = add(&mut j, FIRST);
    let loading = j.begin_login(offline).unwrap();
    let mut b = change(FIRST, 1);
    b.leases[0] = loading;
    assert!(j.commit_group(&[b]).unwrap()[0].is_err());
    j.fault = Some(Fault::LostAck);
    assert!(matches!(j.finish_login(loading), Err(Error::Uncertain(_))));
    assert!(j.character_lease(FIRST).is_err());
    drop(j);
    let mut j = Journal::open(&path, Limits::default()).unwrap();
    let online = CharacterLease {
        state: OwnershipState::Online,
        ..loading
    };
    assert_eq!(j.online_login_receipt(online).unwrap().total_logins, 1);
    assert!(j.finish_login(loading).is_err());
    let logging_out = j.begin_logout(online).unwrap();
    let final_row = change(FIRST, 1).snapshots.remove(0);
    j.fault = Some(Fault::NoSpace);
    assert!(matches!(
        j.finish_logout(logging_out, final_row.clone()),
        Err(Error::Uncertain(_))
    ));
    drop(j);
    let mut j = Journal::open(&path, Limits::default()).unwrap();
    assert_eq!(j.character_lease(FIRST).unwrap(), Some(logging_out));
    assert_eq!(j.load(FIRST).unwrap().unwrap().persisted_version, 1);
    j.fault = Some(Fault::LostAck);
    assert!(matches!(
        j.finish_logout(logging_out, final_row.clone()),
        Err(Error::Uncertain(_))
    ));
    drop(j);
    let mut j = Journal::open(&path, Limits::default()).unwrap();
    let offline = j.character_lease(FIRST).unwrap().unwrap();
    assert_eq!(offline.state, OwnershipState::Offline);
    assert_eq!(offline.epoch, logging_out.epoch);
    let row = j.load(FIRST).unwrap().unwrap();
    assert_eq!(row.persisted_version, 2);
    assert_eq!(row.bytes, final_row.bytes);
    assert!(j.finish_logout(logging_out, final_row).is_err());
}

#[test]
fn legacy_formats_cannot_take_a_session_and_bad_fresh_frames_fail_closed() {
    let (_dir, _, mut old) = setup();
    assert!(old.begin_logout(lease(FIRST)).is_err());
    let (_dir, path, mut fresh) = empty();
    add(&mut fresh, FIRST);
    drop(fresh);
    let tail = path.join("tail-1.journal");
    let mut data = fs::read(&tail).unwrap();
    data[56] ^= 1;
    fs::write(&tail, &data).unwrap();
    assert!(Journal::open_fenced(&path, Limits::default()).is_err());
    assert_eq!(fs::read(&tail).unwrap(), data);
}

#[test]
fn interrupted_restart_replays_complete_fence_groups_only() {
    let (_dir, path, mut journal) = empty();
    let limits = Limits {
        owners: 2,
        ..Limits::default()
    };
    for id in FIRST..=FOURTH {
        let offline = add(&mut journal, id);
        let loading = journal.begin_login(offline).unwrap();
        journal.finish_login(loading).unwrap();
    }
    journal.checkpoint().unwrap();
    drop(journal);
    let journal = Journal::open_fenced(&path, limits).unwrap();
    assert_eq!(journal.stats().commits, 2);
    assert_eq!(journal.stats().syncs, 1);
    let tail = path.join(format!("tail-{}.journal", journal.generation));
    drop(journal);
    // Simulate process loss in the last commit trailer on the scratch disk.
    let file = File::options().write(true).open(&tail).unwrap();
    file.set_len(file.metadata().unwrap().len() - 1).unwrap();
    drop(file);
    let journal = Journal::open(&path, limits).unwrap();
    assert_eq!(journal.stats().replayed, 1);
    assert_eq!(
        (FIRST..=FOURTH)
            .filter(
                |&id| journal.character_lease(id).unwrap().unwrap().state == OwnershipState::Online
            )
            .count(),
        2
    );
    drop(journal);
    let journal = Journal::open_fenced(&path, limits).unwrap();
    assert_eq!(journal.stats().syncs, 1);
    for id in FIRST..=FOURTH {
        assert_eq!(
            journal.character_lease(id).unwrap(),
            Some(CharacterLease {
                character_id: id,
                state: OwnershipState::Offline,
                epoch: 2
            })
        );
    }
}

#[test]
fn recovery_caps_shared_syncs_and_a_second_takeover_is_read_only() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("players");
    let seeds = (FIRST..FIRST + 257).map(|id| {
        let mut s = seed(id);
        s.lease.as_mut().unwrap().state = OwnershipState::Loading;
        s
    });
    let limits = Limits {
        owners: 16,
        ..Limits::default()
    };
    drop(
        Journal::create_segmented(&path, seeds, limits, crate::checkpoint::Format::Players)
            .unwrap(),
    );
    let j = Journal::open_fenced(&path, limits).unwrap();
    assert_eq!(j.stats().commits, 17);
    assert_eq!(j.stats().syncs, 2);
    drop(j);
    let mut j = Journal::open_fenced(&path, limits).unwrap();
    assert_eq!(j.stats().replayed, 17);
    assert_eq!(j.stats().commits, 0);
    assert_eq!(j.stats().syncs, 0);
    for id in FIRST..FIRST + 257 {
        assert_eq!(
            j.character_lease(id).unwrap(),
            Some(CharacterLease {
                character_id: id,
                epoch: 4,
                state: OwnershipState::Offline,
            })
        );
        assert_eq!(j.load(id).unwrap().unwrap(), seed(id).aggregate);
    }
}

#[test]
fn projection_is_disposable_bound_to_one_head_and_never_masks_checkpoint_corruption() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("players");
    let seeds = (FIRST..FIRST + 64).map(|id| {
        let mut s = seed(id);
        s.lease.as_mut().unwrap().state = OwnershipState::Offline;
        s
    });
    drop(
        Journal::create_segmented(
            &path,
            seeds,
            Limits::default(),
            crate::checkpoint::Format::Players,
        )
        .unwrap(),
    );
    let cache = path.join(crate::projection::CACHE);
    let old = fs::read(&cache).unwrap();
    let open = || Journal::open(&path, Limits::default()).unwrap();
    let mut j = open();
    assert!(j.stats().used_projection);
    let offline = j.character_lease(FIRST).unwrap().unwrap();
    j.begin_login(offline).unwrap();
    j.checkpoint().unwrap();
    drop(j);
    let valid = fs::read(&cache).unwrap();
    assert_ne!(valid, old);
    let mut damaged = valid.clone();
    damaged[50] ^= 1;
    // A well-framed, checksummed cache still has to match the alias
    // in each authoritative row. Fall back without publishing a partial map.
    use sha2::{Digest, Sha256};
    let mut mismatched = valid[..valid.len() - 32].to_vec();
    mismatched[40..44].copy_from_slice(&(FIRST + 500).to_le_bytes());
    mismatched.extend(Sha256::digest(&mismatched));
    for bad in [old, damaged, mismatched, valid[..16].to_vec()] {
        fs::write(&cache, bad).unwrap();
        let j = open();
        assert!(!j.stats().used_projection);
        assert_eq!(
            j.character_lease(FIRST).unwrap().unwrap().state,
            OwnershipState::Loading
        );
        assert_eq!(
            j.character_by_name(&format!("Player {SECOND}")).unwrap(),
            Some(SECOND)
        );
    }
    fs::remove_file(&cache).unwrap();
    assert!(!open().stats().used_projection);
    fs::write(&cache, valid).unwrap();
    assert!(open().stats().used_projection);
    let head = path.join(crate::checkpoint::ACTIVE);
    let mut checkpoint = fs::read(&head).unwrap();
    *checkpoint.last_mut().unwrap() ^= 1;
    fs::write(&head, &checkpoint).unwrap();
    assert!(Journal::open(&path, Limits::default()).is_err());
    assert_eq!(fs::read(&head).unwrap(), checkpoint);
}
