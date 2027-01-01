use super::*;

#[tokio::test]
async fn account_recall_needs_current_ownership_and_cannot_move_items() {
    let c = Cluster::start();
    let store = SqliteStore::connect(&c.url(), 4).await.unwrap();
    store.migrate().await.unwrap();
    let (mut alice, lease) = player(&store, 1).await;
    let (mut bob, other) = player(&store, 2).await;
    let owner = alice.entity.object_id;
    let house = 0x70000001;
    let old = HouseSaveV1 {
        entity: entity(house),
        house_id: 42,
        owner_id: owner,
        purchased_at: 1,
        rent_period_start: 1,
        rent_due_at: 2,
        access: vec![],
    };
    store
        .save_house("house-create", lease, &old, 0)
        .await
        .unwrap();
    assert_eq!(store.monarch_house(owner).await.unwrap(), Some(house));
    assert_eq!(
        store.monarch_house(bob.entity.object_id).await.unwrap(),
        None
    );
    let recall = |player: &PlayerSaveV1, lease, generation| {
        let actor = player.entity.object_id;
        PlacementOperation {
            operation_id: "dwelling-recall".into(),
            snapshots: vec![snapshot(
                &player.entity,
                1,
                PlayerSaveV6::migrate_v1(player.clone())
                    .unwrap()
                    .encode()
                    .unwrap(),
            )],
            participants: vec![actor],
            leases: vec![lease],
            changes: vec![],
            storage_views: vec![StorageViewFence {
                purpose: StorageViewPurpose::HouseRecall,
                actor,
                house,
                generation,
            }],
        }
    };
    alice.entity.mutation_revision += 1;
    bob.entity.mutation_revision += 1;
    for invalid in [recall(&alice, lease, 2), recall(&bob, other, 1)] {
        let result = store.placement_operation(&invalid).await;
        assert!(
            matches!(result, Err(StoreError::OwnershipConflict)),
            "{result:?}"
        );
    }
    let mut attempt = recall(&alice, lease, 1);
    let item = ItemSaveV2::migrate_v1(entity(0x80000001), contained(house)).unwrap();
    attempt.participants.extend([house, item.entity.object_id]);
    attempt
        .snapshots
        .push(snapshot(&item.entity, 0, item.encode().unwrap()));
    attempt.changes.push(PlacementChange {
        item: item.entity.object_id,
        expected: None,
        destination: place(house),
    });
    assert!(store.placement_operation(&attempt).await.is_err());
    assert!(
        store
            .resolve_operation("dwelling-recall")
            .await
            .unwrap()
            .is_none()
    );
    let valid = recall(&alice, lease, 1);
    store.placement_operation(&valid).await.unwrap();
    let mut changed = valid.clone();
    changed.storage_views[0].purpose = StorageViewPurpose::Storage;
    assert!(store.placement_operation(&changed).await.is_err());
    store.close().await;
}

#[tokio::test]
async fn mansion_recall_checks_the_current_monarch_and_membership_without_the_owners_lease() {
    let c = Cluster::start();
    let store = SqliteStore::connect(&c.url(), 4).await.unwrap();
    store.migrate().await.unwrap();
    let (alice, lease) = player(&store, 1).await;
    let (mut bob, other) = player(&store, 2).await;
    let monarch = alice.entity.object_id;
    let actor = bob.entity.object_id;
    let house = 0x70000001;
    let mut villa = entity(house);
    villa
        .state
        .properties
        .ints
        .push(bace_content::Property { id: 155, value: 2 });
    villa
        .state
        .properties
        .instance_ids
        .push(bace_content::Property {
            id: 26,
            value: monarch,
        });
    let old = HouseSaveV1 {
        entity: villa,
        house_id: 42,
        owner_id: monarch,
        purchased_at: 1,
        rent_period_start: 1,
        rent_due_at: 2,
        access: vec![HouseAccessV1 {
            player_id: monarch,
            permissions: 1,
        }],
    };
    store
        .save_house("house-create", lease, &old, 0)
        .await
        .unwrap();
    bob.entity.mutation_revision += 1;
    let recall = PlacementOperation {
        operation_id: "mansion-recall".into(),
        snapshots: vec![snapshot(
            &bob.entity,
            1,
            PlayerSaveV6::migrate_v1(bob.clone())
                .unwrap()
                .encode()
                .unwrap(),
        )],
        participants: vec![actor],
        leases: vec![other],
        changes: vec![],
        storage_views: vec![StorageViewFence {
            purpose: StorageViewPurpose::AllegianceRecall { monarch },
            actor,
            house,
            generation: 1,
        }],
    };
    assert!(matches!(
        store.placement_operation(&recall).await,
        Err(StoreError::OwnershipConflict)
    ));
    let nodes = [alice, bob]
        .into_iter()
        .map(|p| {
            let character = p.entity.object_id;
            let node = AllegianceNodeV1 {
                character,
                account: p.account_id,
                name: p.name,
                gender: 1,
                heritage: 1,
                followers: u32::from(character == monarch),
                patron: (character == actor).then_some(monarch),
                monarch,
                vassals: if character == monarch {
                    vec![actor]
                } else {
                    vec![]
                },
                rank: 1,
                level: 100,
                leadership: 291,
                loyalty: 291,
                sworn_at: 0,
                online_seconds: 1,
                may_pass_up: true,
                received_total: 0,
                tithed_total: 0,
                unclaimed: 0,
            };
            AllegianceWrite {
                character,
                expected_version: 0,
                mutation_revision: 1,
                bytes: Some(node.encode().unwrap()),
            }
        })
        .collect();
    store
        .allegiance_operation(&AllegianceOperation {
            operation_id: "new-membership".into(),
            nodes,
            metadata: vec![],
            players: vec![],
            leases: vec![lease, other],
        })
        .await
        .unwrap();
    store.placement_operation(&recall).await.unwrap();
    store.close().await;
}
