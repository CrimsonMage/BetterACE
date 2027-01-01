use super::*;
use crate::{
    authentication::PasswordExecutor,
    saves::{SaveWorkerConfig, WriteOutcome, spawn_save_worker},
};
use bace_auth::{PasswordCredentials, authenticate};
use bace_db_journal::Limits;
use bace_storage_codec::{EntitySaveV1, PlayerSaveV1, PlayerSaveV6};
use bace_types::{EntityId, ObjectGuid};

fn snapshot(id: u32, version: i64) -> SaveSnapshot {
    let revision = version as u64 + 1;
    let bytes = PlayerSaveV6::migrate_v1(PlayerSaveV1 {
        entity: EntitySaveV1 {
            object_id: id,
            template_revision: 1,
            mutation_revision: revision,
            state: bace_content::WeenieV1 {
                schema_version: 1,
                weenie_id: 1,
                class_name: "journal_player".into(),
                weenie_type: 1,
                last_modified: None,
                properties: Default::default(),
            },
        },
        account_id: 1,
        name: "Alice".into(),
        metadata: Default::default(),
        quests: vec![],
    })
    .unwrap()
    .encode()
    .unwrap();
    SaveSnapshot {
        object_id: id,
        expected_version: version,
        mutation_revision: revision,
        bytes,
    }
}

#[tokio::test]
async fn native_authentication_session_and_save_dispatcher_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("journal");
    let limits = Limits {
        owners: 4,
        checkpoint_bytes: 512,
    };
    let owner = PlayerWorker::start(PlayerDatabase::create(&path, limits).unwrap()).unwrap();
    let db = owner.handle.clone();
    let password = PasswordExecutor::new(1).unwrap();
    let credentials = || PasswordCredentials::new("tester", b"generated fixture").unwrap();
    let account = authenticate(&db, &password, credentials(), true)
        .await
        .unwrap();
    assert_eq!(account.id.0, 1);
    let id = db.allocate_player_id().await.unwrap();
    let guid = ObjectGuid(0x1_0000_0001);
    let identity = ObjectIdentity {
        alias: EntityId(id),
        guid,
    };
    let offline = db
        .register(vec![(identity, snapshot(id, 0).bytes)], None, 1)
        .await
        .unwrap();
    assert_eq!(db.roster(1).await.unwrap()[0].name, "Alice");
    let loading = db.begin_login(1, offline).await.unwrap();
    assert!(
        db.inventory_for_login(loading.lease, Default::default())
            .await
            .unwrap()
            .items
            .is_empty()
    );
    let online = db.finish_login(loading.lease).await.unwrap().lease;
    let saves = spawn_save_worker(db.clone(), SaveWorkerConfig::default()).unwrap();
    let ticket = saves
        .handle
        .try_owned_routine(online, &snapshot(id, 1), tokio::time::Instant::now())
        .unwrap();
    saves.handle.close();
    assert!(
        matches!(ticket.await.unwrap().result,Ok(WriteOutcome::Routine(acks)) if acks[0].persisted_version==2)
    );
    assert_eq!(saves.task.await.unwrap().failed, 0);
    let departing = db.begin_logout(online).await.unwrap();
    let (released, _) = db.finish_logout(departing, snapshot(id, 2)).await.unwrap();
    assert!(db.owned_routine(online, &snapshot(id, 3)).await.is_err());
    owner.shutdown().await.unwrap();
    assert!(db.summaries().summary(guid).is_err());
    let owner = PlayerWorker::start(PlayerDatabase::open(&path, limits).unwrap()).unwrap();
    let db = &owner.handle;
    assert_eq!(
        authenticate(db, &password, credentials(), false)
            .await
            .unwrap()
            .id,
        account.id
    );
    assert_eq!(db.character_lease(id).await.unwrap(), Some(released));
    assert_eq!(
        db.summaries().summary(guid).unwrap(),
        Some(("Alice".to_owned(), 3))
    );
    owner.shutdown().await.unwrap();
}
