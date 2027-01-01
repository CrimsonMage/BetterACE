use super::Cluster;
use bace_auth::{
    AccountName, AccountRepository, CreateAccountOutcome, NewAccount, PasswordService,
};
use bace_db_sqlite::{PlayerCreationConflict, SqliteStore, StoreError};
use bace_storage_codec::{EntitySaveV1, PlayerSaveV1};
#[tokio::test]
async fn creation_name_and_slot_conflicts_are_definite_and_leave_no_partial_rows() {
    let cluster = Cluster::start();
    let store = SqliteStore::connect(&cluster.url(), 4).await.unwrap();
    store.migrate().await.unwrap();
    let CreateAccountOutcome::Created(account) = store
        .create(NewAccount {
            name: AccountName::parse("creation-conflict").unwrap(),
            password_hash: PasswordService::new(1)
                .unwrap()
                .hash(b"synthetic-password")
                .unwrap(),
        })
        .await
        .unwrap()
    else {
        panic!("fresh account")
    };
    let mut player = PlayerSaveV1 {
        entity: EntitySaveV1 {
            object_id: store.allocate_player_id().await.unwrap(),
            template_revision: 1,
            mutation_revision: 1,
            state: bace_content::WeenieV1 {
                schema_version: 1,
                weenie_id: 1,
                class_name: "creation_fixture".into(),
                weenie_type: 10,
                last_modified: None,
                properties: Default::default(),
            },
        },
        account_id: account.id.0,
        name: "Creation Probe".into(),
        metadata: Default::default(),
        quests: vec![],
    };
    store.create_player(&player, 0, 11, &[]).await.unwrap();
    player.entity.object_id = store.allocate_player_id().await.unwrap();
    let name = store.create_player(&player, 1, 11, &[]).await.unwrap_err();
    assert_eq!(
        name.player_creation_conflict(),
        Some(PlayerCreationConflict::Name)
    );
    assert!(store.load(player.entity.object_id).await.unwrap().is_none());
    player.name = "Different Probe".into();
    let slot = store.create_player(&player, 0, 11, &[]).await.unwrap_err();
    assert_eq!(
        slot.player_creation_conflict(),
        Some(PlayerCreationConflict::Slot)
    );
    assert!(store.load(player.entity.object_id).await.unwrap().is_none());
    // An uncertain acknowledgment never becomes a definite user rejection.
    let uncertain = StoreError::CommitUncertain(sqlx::Error::Io(std::io::Error::other(
        "lost commit acknowledgment",
    )));
    assert_eq!(uncertain.player_creation_conflict(), None);
    store.create_player(&player, 1, 11, &[]).await.unwrap();

    let mut left = player.clone();
    left.entity.object_id = store.allocate_player_id().await.unwrap();
    left.name = "Automatic Left".into();
    let mut right = left.clone();
    right.entity.object_id = store.allocate_player_id().await.unwrap();
    right.name = "Automatic Right".into();
    let (left_result, right_result) = tokio::join!(
        store.create_player(&left, None, 4, &[]),
        store.create_player(&right, None, 4, &[]),
    );
    let left_receipt = left_result.unwrap();
    right_result.unwrap();
    let roster = store.players_for_account(account.id.0).await.unwrap();
    assert_eq!(
        roster.iter().map(|row| row.slot).collect::<Vec<_>>(),
        [0, 1, 2, 3]
    );
    assert_eq!(
        store.create_player(&left, None, 4, &[]).await.unwrap(),
        left_receipt,
        "an exact retry still succeeds after all slots fill",
    );
    let mut overflow = right;
    overflow.entity.object_id = store.allocate_player_id().await.unwrap();
    overflow.name = "Automatic Full".into();
    let full = store
        .create_player(&overflow, None, 4, &[])
        .await
        .unwrap_err();
    assert_eq!(
        full.player_creation_conflict(),
        Some(PlayerCreationConflict::Slot)
    );
    assert!(
        store
            .load(overflow.entity.object_id)
            .await
            .unwrap()
            .is_none()
    );
    store.close().await;
}

#[tokio::test]
async fn starter_ids_rollback_replay_and_survive_restart() {
    let cluster = Cluster::start();
    let store = SqliteStore::connect(&cluster.url(), 4).await.unwrap();
    store.migrate().await.unwrap();
    let CreateAccountOutcome::Created(account) = store
        .create(NewAccount {
            name: AccountName::parse("starter-churn").unwrap(),
            password_hash: PasswordService::new(1)
                .unwrap()
                .hash(b"synthetic-password")
                .unwrap(),
        })
        .await
        .unwrap()
    else {
        panic!("fresh account")
    };
    let player = PlayerSaveV1 {
        entity: EntitySaveV1 {
            object_id: store.allocate_player_id().await.unwrap(),
            template_revision: 1,
            mutation_revision: 1,
            state: bace_content::WeenieV1 {
                schema_version: 1,
                weenie_id: 1,
                class_name: "creation_fixture".into(),
                weenie_type: 10,
                last_modified: None,
                properties: Default::default(),
            },
        },
        account_id: account.id.0,
        name: "Creation Probe".into(),
        metadata: Default::default(),
        quests: vec![],
    };

    let make_items = |owner: u32, count: u32| {
        (1..=count)
            .map(|ordinal| {
                let mut item = player.entity.clone();
                item.object_id = ordinal;
                item.state
                    .properties
                    .instance_ids
                    .push(bace_content::Property {
                        id: 2,
                        value: owner,
                    });
                (item, ordinal - 1)
            })
            .collect::<Vec<_>>()
    };
    let mut second = player.clone();
    second.name = "Another Player".into();
    second.entity.object_id = store.allocate_player_id().await.unwrap();
    let left = make_items(player.entity.object_id, 2);
    let right = make_items(second.entity.object_id, 3);
    let (one, two) = tokio::join!(
        store.create_player_with_starters(&player, Some(0), 11, &left),
        store.create_player_with_starters(&second, Some(1), 11, &right),
    );
    let receipt = one.unwrap();
    two.unwrap();
    let mut owners = vec![];
    for id in 0x8000_0000..0x8000_0005 {
        let snapshot = store.load(id).await.unwrap().unwrap();
        let item = EntitySaveV1::decode_item(&snapshot.bytes).unwrap();
        assert_eq!(item.object_id, id);
        owners.push(item.state.properties.instance_ids[0].value);
    }
    owners.sort_unstable();
    assert_eq!(
        owners,
        [
            player.entity.object_id,
            player.entity.object_id,
            second.entity.object_id,
            second.entity.object_id,
            second.entity.object_id
        ]
    );
    assert!(store.load(1).await.unwrap().is_none());

    // Slot conflict occurs after snapshots and the high-water update, forcing
    // rollback of both. An exact retry after restart must not reallocate either.
    let mut conflict = player.clone();
    conflict.name = "Busy Slot".into();
    conflict.entity.object_id = store.allocate_player_id().await.unwrap();
    let rejected = make_items(conflict.entity.object_id, 5);
    for _ in 0..32 {
        let error = store
            .create_player_with_starters(&conflict, Some(1), 11, &rejected)
            .await
            .unwrap_err();
        assert_eq!(
            error.player_creation_conflict(),
            Some(PlayerCreationConflict::Slot)
        );
    }
    store.close().await;
    let store = SqliteStore::connect(&cluster.url(), 2).await.unwrap();
    assert_eq!(
        store
            .create_player_with_starters(&player, Some(0), 11, &left)
            .await
            .unwrap(),
        receipt
    );
    assert!(matches!(
        store
            .create_player_with_starters(&player, Some(0), 11, &left[..1])
            .await,
        Err(StoreError::OperationMismatch)
    ));
    assert!(
        store
            .create_player_with_starters(&conflict, Some(2), 11, &rejected[1..])
            .await
            .is_err()
    );
    assert!(store.load(0x8000_0005).await.unwrap().is_none());
    assert_eq!(store.allocate_dynamic_ids(1).await.unwrap(), [0x8000_0005]);

    // A previously imported row remains intact. The last legal identifier
    // may be claimed once, and exhaustion cannot wrap or backfill old gaps.
    let raw = sqlx::SqlitePool::connect(&cluster.url()).await.unwrap();
    sqlx::query("UPDATE object_ids SET next_id=4294967293 WHERE kind='dynamic'")
        .execute(&raw)
        .await
        .unwrap();
    raw.close().await;
    store
        .save_batch(&[super::snapshot(0xffff_fffd, 0, b"imported")])
        .await
        .unwrap();
    assert!(
        store
            .create_player_with_starters(&conflict, Some(2), 11, &rejected[..2])
            .await
            .is_err()
    );
    store
        .create_player_with_starters(&conflict, Some(2), 11, &rejected[..1])
        .await
        .unwrap();
    assert_eq!(
        store.load(0xffff_fffd).await.unwrap().unwrap().bytes,
        b"imported"
    );
    assert_eq!(
        store
            .item_location(0xffff_fffe)
            .await
            .unwrap()
            .unwrap()
            .container,
        conflict.entity.object_id
    );
    assert!(store.allocate_dynamic_ids(1).await.is_err());
    assert_eq!(
        store
            .create_player_with_starters(&player, Some(0), 11, &left)
            .await
            .unwrap(),
        receipt
    );
    store.close().await;
}
