//! Exercise the same staff deposit and revocation contract as the SQLite
//! placements/housing/staff fixture using real CP05 transactions and replay.
use super::*;
use bace_auth::{
    AccessLevel, AccountAdminChange, AccountAdminOperation, AccountName, CreateAccountOutcome,
    NewAccount, PasswordService,
};
use bace_persistence::{
    CharacterLease, DurableItemPlace, PlacementChange, PlacementOperation, StorageViewFence,
    StorageViewPurpose,
};
use bace_storage_codec::{EntitySaveV1, HouseSaveV1, ItemPlacementV2, ItemSaveV2, PlayerSaveV1};
fn entity(id: u32) -> EntitySaveV1 {
    EntitySaveV1 {
        object_id: id,
        template_revision: 1,
        mutation_revision: 1,
        state: bace_content::WeenieV1 {
            schema_version: 1,
            weenie_id: 1,
            class_name: "placement_fixture".into(),
            weenie_type: 1,
            last_modified: None,
            properties: Default::default(),
        },
    }
}
pub(super) fn player(store: &mut Transaction<'_>, n: u32) -> (PlayerSaveV1, CharacterLease) {
    let CreateAccountOutcome::Created(a) = store
        .create(NewAccount {
            name: AccountName::parse(&format!("placement{n}")).unwrap(),
            password_hash: PasswordService::new(1)
                .unwrap()
                .hash(b"synthetic-password")
                .unwrap(),
        })
        .unwrap()
    else {
        panic!()
    };
    let p = PlayerSaveV1 {
        entity: entity(store.allocate_player_id().unwrap()),
        account_id: a.id.0,
        name: format!("Player {n}"),
        metadata: Default::default(),
        quests: vec![],
    };
    let lease = store.create_player(&p, Some(0), 11, &[]).unwrap();
    (p, lease)
}
fn snapshot(e: &EntitySaveV1, version: i64, bytes: Vec<u8>) -> SaveSnapshot {
    SaveSnapshot {
        object_id: e.object_id,
        mutation_revision: e.mutation_revision,
        expected_version: version,
        bytes,
    }
}
fn contained(id: u32) -> ItemPlacementV2 {
    ItemPlacementV2::Contained {
        container: id,
        slot: 0,
        pack_slot: false,
        equipped: 0,
    }
}
fn place(id: u32) -> DurableItemPlace {
    DurableItemPlace::Contained {
        container: id,
        slot: 0,
        pack_slot: false,
        equipped: 0,
    }
}

fn rank(db: &mut GameDatabase, access: AccessLevel, operation: u8) {
    db.transaction(|tx| {
        let record = tx
            .account_for_admin(&AccountName::parse("placement2").unwrap())?
            .unwrap();
        tx.apply_account_admin(&AccountAdminOperation {
            operation_id: [operation; 16],
            issuer: None,
            change: AccountAdminChange::Update {
                account: record.account.id,
                expected_revision: record.revision,
                access: Some(access),
                password_hash: None,
            },
        })?;
        Ok(())
    })
    .unwrap()
}

#[test]
fn staff_storage_rechecks_current_rank_and_preserves_exact_receipts() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("db");
    let mut db = GameDatabase::create(&path, Limits::default()).unwrap();
    let house = 0x70000001;
    let (visitor, visiting, initial) = db
        .transaction(|tx| {
            let (owner, lease) = player(tx, 1);
            let (visitor, visiting) = player(tx, 2);
            let home = HouseSaveV1 {
                entity: entity(house),
                house_id: 42,
                owner_id: owner.entity.object_id,
                purchased_at: 1,
                rent_period_start: 1,
                rent_due_at: 2,
                access: vec![],
            };
            tx.save_house("staff-house", lease, &home, 0)?;
            Ok((visitor, visiting, tx.load(house)?.unwrap().bytes))
        })
        .unwrap();
    let actor = visitor.entity.object_id;
    let id = 0x80000001;
    let mut item = ItemSaveV2::migrate_v1(entity(id), contained(house)).unwrap();
    let mut op = PlacementOperation {
        operation_id: "staff-deposit".into(),
        participants: vec![actor, house, id],
        leases: vec![visiting],
        snapshots: vec![snapshot(&item.entity, 0, item.encode().unwrap())],
        changes: vec![PlacementChange {
            item: id,
            expected: None,
            destination: place(house),
        }],
        storage_views: vec![StorageViewFence {
            purpose: StorageViewPurpose::StaffStorage {
                account: visitor.account_id,
            },
            actor,
            house,
            generation: 1,
        }],
    };
    let apply = |db: &mut GameDatabase, op: &PlacementOperation| {
        db.transaction(|tx| tx.placement_operation(op))
    };
    assert!(matches!(apply(&mut db, &op), Err(Error::OwnershipConflict)));
    rank(&mut db, AccessLevel::Sentinel, 31);
    let mut wrong = op.clone();
    wrong.storage_views[0].purpose = StorageViewPurpose::StaffStorage {
        account: visitor.account_id + 1,
    };
    assert!(matches!(
        apply(&mut db, &wrong),
        Err(Error::OwnershipConflict)
    ));
    let mut stale = op.clone();
    stale.storage_views[0].generation += 1;
    assert!(matches!(
        apply(&mut db, &stale),
        Err(Error::OwnershipConflict)
    ));
    let mut ordinary = op.clone();
    ordinary.storage_views[0].purpose = StorageViewPurpose::Storage;
    assert!(matches!(
        apply(&mut db, &ordinary),
        Err(Error::OwnershipConflict)
    ));
    assert!(matches!(
        apply(&mut db, &op).unwrap(),
        OperationOutcome::Committed(_)
    ));
    rank(&mut db, AccessLevel::Player, 32);
    drop(db);
    let mut db = GameDatabase::open(&path, Limits::default()).unwrap();
    assert_eq!(
        apply(&mut db, &op).unwrap(),
        OperationOutcome::AlreadyCommitted
    );
    assert!(matches!(
        apply(&mut db, &ordinary),
        Err(Error::OperationMismatch)
    ));
    assert!(matches!(
        apply(&mut db, &wrong),
        Err(Error::OperationMismatch)
    ));
    op.operation_id = "staff-take".into();
    item.entity.mutation_revision = 2;
    item.placement = contained(actor);
    op.snapshots[0] = snapshot(&item.entity, 1, item.encode().unwrap());
    op.changes[0] = PlacementChange {
        item: id,
        expected: Some(place(house)),
        destination: place(actor),
    };
    assert!(matches!(apply(&mut db, &op), Err(Error::OwnershipConflict)));
    assert_eq!(
        db.transaction(|tx| tx.item_place(id)).unwrap(),
        Some(place(house))
    );
    rank(&mut db, AccessLevel::Sentinel, 33);
    apply(&mut db, &op).unwrap();
    db.transaction(|tx| {
        assert_eq!(tx.item_place(id)?, Some(place(actor)));
        assert_eq!(tx.load(house)?.unwrap().bytes, initial);
        Ok(())
    })
    .unwrap();
}
