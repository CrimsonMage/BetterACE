use super::*;

#[tokio::test]
async fn eviction_keeps_contents_denies_old_views_and_new_owner_inherits() {
    let c = Cluster::start();
    let store = SqliteStore::connect(&c.url(), 4).await.unwrap();
    store.migrate().await.unwrap();
    let (alice, a) = player(&store, 1).await;
    let (bob, b) = player(&store, 2).await;
    let old = HouseSaveV1 {
        entity: entity(0x70000001),
        house_id: 42,
        owner_id: alice.entity.object_id,
        purchased_at: 1,
        rent_period_start: 1,
        rent_due_at: 2,
        access: vec![],
    };
    store.save_house("house-create", a, &old, 0).await.unwrap();
    assert_eq!(
        store.occupied_house_ids().await.unwrap(),
        [old.entity.object_id]
    );
    let mut house = HouseSaveV2::migrate_v1(old).unwrap();
    let item =
        ItemSaveV2::migrate_v1(entity(0x80000001), contained(house.entity.object_id)).unwrap();
    let stash = PlacementOperation {
        operation_id: "stash".into(),
        snapshots: vec![snapshot(&item.entity, 0, item.encode().unwrap())],
        participants: vec![
            alice.entity.object_id,
            house.entity.object_id,
            item.entity.object_id,
        ],
        leases: vec![a],
        changes: vec![PlacementChange {
            item: item.entity.object_id,
            expected: None,
            destination: place(house.entity.object_id),
        }],
        storage_views: vec![StorageViewFence {
            purpose: bace_persistence::StorageViewPurpose::Storage,
            actor: alice.entity.object_id,
            house: house.entity.object_id,
            generation: 1,
        }],
    };
    store.placement_operation(&stash).await.unwrap();
    house.entity.mutation_revision = 2;
    house.owner_id = None;
    house.access_generation = 2;
    let evict = HousingOperation {
        inventory: PlacementOperation {
            operation_id: "evict".into(),
            snapshots: vec![snapshot(&house.entity, 1, house.encode().unwrap())],
            participants: vec![alice.entity.object_id, house.entity.object_id],
            leases: vec![a],
            changes: vec![],
            storage_views: vec![],
        },
        ownership: HouseOwnershipChange {
            house: house.entity.object_id,
            house_id: 42,
            expected_owner: Some(alice.entity.object_id),
            expected_generation: 1,
            owner: None,
            generation: 2,
        },
    };
    store.housing_operation(&evict).await.unwrap();
    assert!(store.occupied_house_ids().await.unwrap().is_empty());
    assert_eq!(
        store.item_place(item.entity.object_id).await.unwrap(),
        Some(place(house.entity.object_id))
    );
    let mut take = item.clone();
    take.entity.mutation_revision = 2;
    take.placement = contained(alice.entity.object_id);
    let stale = PlacementOperation {
        operation_id: "stale-view".into(),
        snapshots: vec![snapshot(&take.entity, 1, take.encode().unwrap())],
        participants: vec![
            alice.entity.object_id,
            house.entity.object_id,
            item.entity.object_id,
        ],
        leases: vec![a],
        changes: vec![PlacementChange {
            item: item.entity.object_id,
            expected: Some(place(house.entity.object_id)),
            destination: place(alice.entity.object_id),
        }],
        storage_views: vec![StorageViewFence {
            purpose: bace_persistence::StorageViewPurpose::Storage,
            actor: alice.entity.object_id,
            house: house.entity.object_id,
            generation: 1,
        }],
    };
    assert!(store.placement_operation(&stale).await.is_err());
    assert!(
        store
            .resolve_operation("stale-view")
            .await
            .unwrap()
            .is_none()
    );
    house.entity.mutation_revision = 3;
    house.owner_id = Some(bob.entity.object_id);
    house.access_generation = 3;
    let purchase = HousingOperation {
        inventory: PlacementOperation {
            operation_id: "new-owner".into(),
            snapshots: vec![snapshot(&house.entity, 2, house.encode().unwrap())],
            participants: vec![bob.entity.object_id, house.entity.object_id],
            leases: vec![b],
            changes: vec![],
            storage_views: vec![],
        },
        ownership: HouseOwnershipChange {
            house: house.entity.object_id,
            house_id: 42,
            expected_owner: None,
            expected_generation: 2,
            owner: Some(bob.entity.object_id),
            generation: 3,
        },
    };
    // Retained belongings do not carry guest/storage permission into the
    // next tenancy. Reject even a correctly fenced purchase bearing a grant.
    let mut forged = purchase.clone();
    let mut inherited = house.clone();
    inherited.access.push(HouseAccessV1 {
        player_id: alice.entity.object_id,
        permissions: 3,
    });
    forged.inventory.snapshots[0].bytes = inherited.encode().unwrap();
    assert!(matches!(
        store.housing_operation(&forged).await,
        Err(StoreError::OwnershipConflict)
    ));
    assert!(
        store
            .resolve_operation("new-owner")
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(store.account_house(bob.account_id).await.unwrap(), None);
    store.housing_operation(&purchase).await.unwrap();

    let mut guest = stale.clone();
    guest.operation_id = "guest-take".into();
    guest.storage_views[0].generation = 3;
    assert!(matches!(
        store.placement_operation(&guest).await,
        Err(StoreError::OwnershipConflict)
    ));

    // A same-generation rewrite must not grant access to a previously
    // fenced storage view. A new generation makes the grant durable.
    let mut grant = purchase.clone();
    grant.inventory.operation_id = "guest-storage".into();
    grant.ownership.expected_owner = Some(bob.entity.object_id);
    grant.ownership.expected_generation = 3;
    inherited.entity.mutation_revision = 4;
    grant.inventory.snapshots[0] = snapshot(&inherited.entity, 3, inherited.encode().unwrap());
    assert!(matches!(
        store.housing_operation(&grant).await,
        Err(StoreError::OwnershipConflict)
    ));
    grant.ownership.generation = 4;
    inherited.access_generation = 4;
    grant.inventory.snapshots[0].bytes = inherited.encode().unwrap();
    store.housing_operation(&grant).await.unwrap();
    store.close().await;
    let store = SqliteStore::connect(&c.url(), 4).await.unwrap();
    let bytes = store
        .load(house.entity.object_id)
        .await
        .unwrap()
        .unwrap()
        .bytes;
    assert_eq!(HouseSaveV2::decode(&bytes).unwrap(), inherited);
    // Alice has a current grant. The placement must not require Bob's
    // character lease, even though his house is an ancestor of the item.
    assert!(store.placement_operation(&guest).await.is_err());
    guest.storage_views[0].generation = 4;
    let mut overwrite = guest.clone();
    overwrite
        .snapshots
        .push(snapshot(&inherited.entity, 4, inherited.encode().unwrap()));
    assert!(matches!(
        store.placement_operation(&overwrite).await,
        Err(StoreError::Invalid("unreserved housing owner"))
    ));
    store.placement_operation(&guest).await.unwrap();
    assert_eq!(
        store.item_place(item.entity.object_id).await.unwrap(),
        Some(place(alice.entity.object_id))
    );

    let mut put = guest;
    put.operation_id = "guest-restore".into();
    put.changes[0].expected = Some(place(alice.entity.object_id));
    put.changes[0].destination = place(house.entity.object_id);
    take.entity.mutation_revision = 3;
    take.placement = contained(house.entity.object_id);
    put.snapshots[0] = snapshot(&take.entity, 2, take.encode().unwrap());
    store.placement_operation(&put).await.unwrap();

    // Revocation preserves guest entry and contents, invalidating both
    // the old view and any new storage view attempted without the bit.
    grant.inventory.operation_id = "downgrade".into();
    grant.ownership.expected_generation = 4;
    grant.ownership.generation = 5;
    inherited.entity.mutation_revision = 5;
    inherited.access_generation = 5;
    inherited.access[0].permissions = 1;
    grant.inventory.snapshots[0] = snapshot(&inherited.entity, 4, inherited.encode().unwrap());
    store.housing_operation(&grant).await.unwrap();
    let mut inherit = stale;
    inherit.operation_id = "revoked-take".into();
    take.placement = contained(alice.entity.object_id);
    take.entity.mutation_revision = 4;
    inherit.snapshots[0] = snapshot(&take.entity, 3, take.encode().unwrap());
    for generation in [4, 5] {
        inherit.storage_views[0].generation = generation;
        assert!(matches!(
            store.placement_operation(&inherit).await,
            Err(StoreError::OwnershipConflict)
        ));
    }
    inherit.operation_id = "inherit".into();
    inherit.participants[0] = bob.entity.object_id;
    inherit.leases = vec![b];
    inherit.storage_views[0].generation = 5;
    inherit.storage_views[0].actor = bob.entity.object_id;
    inherit.changes[0].destination = place(bob.entity.object_id);
    take.placement = contained(bob.entity.object_id);
    inherit.snapshots[0] = snapshot(&take.entity, 3, take.encode().unwrap());
    store.placement_operation(&inherit).await.unwrap();
    assert_eq!(
        store.item_place(item.entity.object_id).await.unwrap(),
        Some(place(bob.entity.object_id))
    );
    store.close().await;
}

#[path = "housing/staff.rs"]
mod staff;
