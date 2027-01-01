use super::*;
use bace_auth::{AccountName, CreateAccountOutcome, NewAccount, PasswordService};
use std::io::{Seek, SeekFrom};
fn limits() -> Limits {
    Limits {
        checkpoint_bytes: 16 << 10,
        owners: 1,
    }
}
fn create() -> (tempfile::TempDir, PathBuf, PlayerDatabase) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("players");
    let db = PlayerDatabase::create(&path, limits()).unwrap();
    (dir, path, db)
}

#[test]
fn reserved_tail_distinguishes_incomplete_and_corrupt_frames() {
    let (_dir, path, mut db) = create();
    assert_eq!(db.allocate_player_id().unwrap(), FIRST);
    let end = db.0.end;
    db.0.fault = Some(Fault::NoSpace);
    assert!(matches!(db.allocate_player_id(), Err(Error::Uncertain(_))));
    drop(db);
    let mut db = PlayerDatabase::open(&path, limits()).unwrap();
    assert_eq!(db.0.end, end);
    assert!(db.stats().recovered_tail_bytes > 0);
    assert_eq!(db.allocate_player_id().unwrap(), SECOND);
    db.0.fault = Some(Fault::LostAck);
    assert!(matches!(db.allocate_player_id(), Err(Error::Uncertain(_))));
    drop(db);
    let mut db = PlayerDatabase::open(&path, limits()).unwrap();
    assert_eq!(db.allocate_player_id().unwrap(), FOURTH);
    drop(db);
    let tail = path.join("tail-1.journal");
    let mut log = fs::read(&tail).unwrap();
    log[end as usize - crate::reserve::MARK.len() - 1] ^= 1;
    fs::write(&tail, log).unwrap();
    assert!(matches!(
        PlayerDatabase::open(&path, limits()),
        Err(Error::Corrupt(_))
    ));
}

#[test]
fn unused_tail_never_hides_a_hole_and_does_not_require_same_limits() {
    let (_dir, path, mut db) = create();
    db.allocate_player_id().unwrap();
    let end = db.0.end;
    drop(db);
    let tail = path.join("tail-1.journal");
    let mut file = File::options().write(true).open(&tail).unwrap();
    file.seek(SeekFrom::Start(end - 5)).unwrap();
    file.write_all(&[0xa5; 5]).unwrap();
    let mut db = PlayerDatabase::open(&path, Limits::default()).unwrap();
    assert_eq!(db.allocate_player_id().unwrap(), SECOND);
    drop(db);
    file.seek(SeekFrom::Start(end + 1024)).unwrap();
    file.write_all(&[0; 512]).unwrap();
    assert!(matches!(
        PlayerDatabase::open(&path, limits()),
        Err(Error::Corrupt(_))
    ));
}

#[test]
fn credential_roster_and_scoped_summary_survive_rotation() {
    let (_dir, path, mut db) = create();
    let name = AccountName::parse("tester").unwrap();
    let hash = PasswordService::new(1)
        .unwrap()
        .hash(b"test fixture")
        .unwrap();
    for duplicate in [false, true] {
        let result = db
            .create_account(NewAccount {
                name: name.clone(),
                password_hash: hash.clone(),
            })
            .unwrap();
        assert_eq!(
            matches!(result, CreateAccountOutcome::AlreadyExists),
            duplicate
        );
    }
    let id = db.allocate_player_id().unwrap();
    let mut actor = PlayerSaveV6::decode(&bytes(id, 1)).unwrap();
    actor.player.account_id = 1;
    let rows = [(identity(id), actor.encode().unwrap())];
    let offline = db.register(&rows, None, 1).unwrap();
    assert!(db.begin_login(2, offline).is_err());
    let reader = db.summary_reader();
    let guid = identity(id).guid;
    assert_eq!(
        reader.summary(guid).unwrap(),
        Some((actor.player.name.clone(), 1))
    );
    let expected = db.roster(1).unwrap().pop().unwrap();
    db.change_deletion(&expected, 1, true).unwrap();
    assert!(db.change_deletion(&expected, 1, false).is_err());
    assert!(reader.summary(guid).unwrap().is_none());
    assert!(db.begin_login(1, offline).is_err());
    db.checkpoint().unwrap();
    db.drain().unwrap();
    drop(db);
    assert!(reader.summary(guid).is_err());
    let mut db = PlayerDatabase::open(&path, limits()).unwrap();
    assert_eq!(
        db.find_account(&name)
            .unwrap()
            .unwrap()
            .password_hash
            .as_phc(),
        hash.as_phc()
    );
    let expected = db.roster(1).unwrap().pop().unwrap();
    assert!(db.change_deletion(&expected, 3601, false).is_err());
    db.change_deletion(&expected, 3600, false).unwrap();
    assert_eq!(db.character_by_name(&actor.player.name).unwrap(), Some(id));
    let load = db.begin_login(1, offline).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    db.0.gate = Some(rx);
    crate::rolling::start(&mut db.0).unwrap();
    let online = db.finish_login(load.lease).unwrap();
    assert_eq!(
        db.load_owner(online.lease).unwrap(),
        vec![load.snapshot.clone()]
    );
    tx.send(()).unwrap();
    db.drain().unwrap();
    assert_eq!(db.load_owner(online.lease).unwrap(), vec![load.snapshot]);
    db.checkpoint().unwrap();
    drop(db);
    let db = PlayerDatabase::open(&path, limits()).unwrap();
    let fenced = db.character_lease(id).unwrap().unwrap();
    assert_eq!(fenced.state, OwnershipState::Offline);
    assert!(fenced.epoch > offline.epoch);
}

#[test]
fn post_rotation_allocations_do_not_change_the_sealed_catalog() {
    let (_dir, path, mut db) = create();
    assert_eq!(db.allocate_player_id().unwrap(), FIRST);
    let (tx, rx) = std::sync::mpsc::channel();
    db.0.gate = Some(rx);
    crate::rolling::start(&mut db.0).unwrap();
    assert_eq!(db.allocate_player_id().unwrap(), SECOND);
    tx.send(()).unwrap();
    db.drain().unwrap();
    drop(db);
    let mut db = PlayerDatabase::open(&path, limits()).unwrap();
    assert_eq!(db.allocate_player_id().unwrap(), THIRD);
}

#[test]
fn authentication_sees_only_published_records_while_sync_is_blocked() {
    let (_dir, _path, mut db) = create();
    let hash = PasswordService::new(1)
        .unwrap()
        .hash(b"test fixture")
        .unwrap();
    let known = AccountName::parse("known").unwrap();
    let next = AccountName::parse("next").unwrap();
    db.create_account(NewAccount {
        name: known.clone(),
        password_hash: hash.clone(),
    })
    .unwrap();
    let accounts = db.account_reader();
    let (ready, blocked) = std::sync::mpsc::channel();
    let (release, gate) = std::sync::mpsc::channel();
    db.0.sync_gate = Some((ready, gate));
    let payload = NewAccount {
        name: next.clone(),
        password_hash: hash,
    };
    let writer = std::thread::spawn(move || {
        db.create_account(payload).unwrap();
        db
    });
    blocked
        .recv_timeout(std::time::Duration::from_secs(10))
        .unwrap();
    assert_eq!(accounts.find(&known).unwrap().unwrap().id.0, 1);
    assert!(accounts.find(&next).unwrap().is_none());
    release.send(()).unwrap();
    let db = writer.join().unwrap();
    assert_eq!(accounts.find(&next).unwrap().unwrap().id.0, 2);
    drop(db);
    assert!(accounts.find(&known).is_err());
}
