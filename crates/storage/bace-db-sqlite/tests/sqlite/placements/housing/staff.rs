use super::*;
use bace_auth::{AccessLevel, AccountAdminChange, AccountAdminOperation, AccountAdminRepository};

async fn set_access(store: &SqliteStore, access: AccessLevel, operation: u8) {
    let record = store
        .account_for_admin(&AccountName::parse("placement2").unwrap())
        .await
        .unwrap()
        .unwrap();
    store
        .apply_account_admin(&AccountAdminOperation {
            operation_id: [operation; 16],
            issuer: None,
            change: AccountAdminChange::Update {
                account: record.account.id,
                expected_revision: record.revision,
                access: Some(access),
                password_hash: None,
            },
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn mrt_storage_rechecks_rank_actor_house_generation_and_receipt_without_granting_permission()
{
    let cluster = Cluster::start();
    let store = SqliteStore::connect(&cluster.url(), 4).await.unwrap();
    store.migrate().await.unwrap();
    let (owner, lease) = player(&store, 1).await;
    let (visitor, visiting) = player(&store, 2).await;
    let actor = visitor.entity.object_id;
    let house = 0x70000001;
    let home = HouseSaveV1 {
        entity: entity(house),
        house_id: 42,
        owner_id: owner.entity.object_id,
        purchased_at: 1,
        rent_period_start: 1,
        rent_due_at: 2,
        access: vec![],
    };
    store
        .save_house("staff-house", lease, &home, 0)
        .await
        .unwrap();
    let initial = store.load(house).await.unwrap().unwrap().bytes;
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
    // A stale staff view is powerless with an ordinary account.
    assert!(matches!(
        store.placement_operation(&op).await,
        Err(StoreError::OwnershipConflict)
    ));
    set_access(&store, AccessLevel::Sentinel, 31).await;
    let mut wrong = op.clone();
    wrong.storage_views[0].purpose = StorageViewPurpose::StaffStorage {
        account: owner.account_id,
    };
    assert!(matches!(
        store.placement_operation(&wrong).await,
        Err(StoreError::OwnershipConflict)
    ));
    wrong.storage_views[0] = op.storage_views[0];
    wrong.storage_views[0].generation = 2;
    assert!(matches!(
        store.placement_operation(&wrong).await,
        Err(StoreError::OwnershipConflict)
    ));
    // Rank alone never upgrades an ordinary operation.
    let mut ordinary = op.clone();
    ordinary.storage_views[0].purpose = StorageViewPurpose::Storage;
    assert!(matches!(
        store.placement_operation(&ordinary).await,
        Err(StoreError::OwnershipConflict)
    ));
    assert!(
        store
            .resolve_operation(&op.operation_id)
            .await
            .unwrap()
            .is_none()
    );
    assert!(matches!(
        store.placement_operation(&op).await.unwrap(),
        OperationOutcome::Committed(_)
    ));
    assert_eq!(store.item_place(id).await.unwrap(), Some(place(house)));
    assert!(store.placement_operation(&ordinary).await.is_err());
    set_access(&store, AccessLevel::Player, 32).await;
    assert_eq!(
        store.placement_operation(&op).await.unwrap(),
        OperationOutcome::AlreadyCommitted
    );
    op.operation_id = "staff-take".into();
    item.entity.mutation_revision = 2;
    item.placement = contained(actor);
    op.snapshots[0] = snapshot(&item.entity, 1, item.encode().unwrap());
    op.changes[0] = PlacementChange {
        item: id,
        expected: Some(place(house)),
        destination: place(actor),
    };
    assert!(matches!(
        store.placement_operation(&op).await,
        Err(StoreError::OwnershipConflict)
    ));
    assert_eq!(store.item_place(id).await.unwrap(), Some(place(house)));
    set_access(&store, AccessLevel::Sentinel, 33).await;
    store.placement_operation(&op).await.unwrap();
    assert_eq!(store.item_place(id).await.unwrap(), Some(place(actor)));
    assert_eq!(store.load(house).await.unwrap().unwrap().bytes, initial);
    store.close().await;
}
