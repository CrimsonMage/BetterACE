//! SQLite-only fixtures which inject rows, exhaustion or commit races via SQL.
use super::account_bans::account;
use super::npc_stage::{NPC, checkpoint};
use super::projectile_aliases::GRACE;
use super::{Cluster, SqliteStore, StoreError, snapshot};
use bace_auth::*;
use bace_persistence::*;
use bace_types::{EntityId, ObjectGuid};
use std::time::Duration;
#[tokio::test]
async fn account_creation_retains_explicit_unknown_history_and_dates_new_accounts() {
    let cluster = Cluster::start();
    let store = SqliteStore::connect(&cluster.url(), 2).await.unwrap();
    store.migrate().await.unwrap();
    let raw = sqlx::SqlitePool::connect(&cluster.url()).await.unwrap();
    let hash = PasswordService::new(1).unwrap().hash(b"secret").unwrap();
    let old: i64 = sqlx::query_scalar(
        "INSERT INTO accounts(canonical_name,password_phc,created_unix) VALUES('historical',?1,NULL) RETURNING id",
    )
    .bind(hash.as_phc())
    .fetch_one(&raw)
    .await
    .unwrap();
    assert_eq!(
        store
            .account_creation_time(bace_types::AccountId(old as u64))
            .await
            .unwrap(),
        None
    );
    let before: i64 = sqlx::query_scalar("SELECT unixepoch()")
        .fetch_one(&raw)
        .await
        .unwrap();
    let created = store
        .create(NewAccount {
            name: AccountName::parse("newplayer").unwrap(),
            password_hash: hash,
        })
        .await
        .unwrap();
    let bace_auth::CreateAccountOutcome::Created(created) = created else {
        panic!("fresh account unexpectedly exists")
    };
    let stamp = store
        .account_creation_time(created.id)
        .await
        .unwrap()
        .unwrap();
    let after: i64 = sqlx::query_scalar("SELECT unixepoch()")
        .fetch_one(&raw)
        .await
        .unwrap();
    assert!((before..=after).contains(&stamp));
    assert!(
        store
            .account_creation_time(bace_types::AccountId(0))
            .await
            .is_err()
    );
    assert!(
        store
            .account_creation_time(bace_types::AccountId(u64::MAX))
            .await
            .is_err()
    );
    assert!(
        store
            .account_creation_time(bace_types::AccountId(9999))
            .await
            .is_err()
    );
    raw.close().await;
    store.close().await;
}

#[tokio::test]
async fn reban_reason_staff_revision_and_failed_mutations_are_atomic() {
    let cluster = Cluster::start();
    let store = SqliteStore::connect(&cluster.url(), 4).await.unwrap();
    store.migrate().await.unwrap();
    let password = PasswordService::new(1).unwrap().hash(b"secret").unwrap();
    let target = account(&store, "alpha", &password).await;
    let second = account(&store, "beta", &password).await;
    let first = AccountBanOperation {
        operation_id: [10; 16],
        account_id: target,
        expected_revision: 1,
        issuer_account_id: None,
        change: AccountBanChange::Ban {
            started_unix_millis: 100,
            expires_unix_millis: 200,
            reason: Some("retained".into()),
        },
    };
    store.apply_account_ban(&first).await.unwrap();
    let reban = AccountBanOperation {
        operation_id: [11; 16],
        expected_revision: 2,
        change: AccountBanChange::Ban {
            started_unix_millis: 150,
            expires_unix_millis: 250,
            reason: None,
        },
        ..first.clone()
    };
    let rebanned = store.apply_account_ban(&reban).await.unwrap();
    assert_eq!(
        rebanned.ban.as_ref().unwrap().reason.as_deref(),
        Some("retained")
    );
    let stale = AccountBanOperation {
        operation_id: [12; 16],
        expected_revision: 2,
        change: AccountBanChange::Unban,
        ..first.clone()
    };
    assert!(matches!(
        store.apply_account_ban(&stale).await,
        Err(StoreError::OwnershipConflict)
    ));
    assert_eq!(
        store
            .account_for_admin(&AccountName::parse("alpha").unwrap())
            .await
            .unwrap()
            .unwrap()
            .revision,
        3
    );
    let admin = AccountAdminOperation {
        operation_id: [13; 16],
        issuer: None,
        change: AccountAdminChange::Update {
            account: bace_types::AccountId(target),
            expected_revision: 3,
            access: Some(AccessLevel::Sentinel),
            password_hash: None,
        },
    };
    store.apply_account_admin(&admin).await.unwrap();
    let unban = AccountBanOperation {
        operation_id: [14; 16],
        expected_revision: 4,
        ..stale
    };
    let unbanned = store.apply_account_ban(&unban).await.unwrap();
    assert_eq!(unbanned.account_revision, 5);
    assert!(unbanned.ban.is_none());
    assert_eq!(store.apply_account_ban(&unban).await.unwrap(), unbanned);
    let cannot_unban = AccountBanOperation {
        operation_id: [15; 16],
        expected_revision: 5,
        ..unban
    };
    assert!(matches!(
        store.apply_account_ban(&cannot_unban).await,
        Err(StoreError::OwnershipConflict)
    ));
    let second_ban = AccountBanOperation {
        operation_id: [16; 16],
        account_id: second,
        expected_revision: 1,
        issuer_account_id: None,
        change: AccountBanChange::Ban {
            started_unix_millis: 100,
            expires_unix_millis: 300,
            reason: None,
        },
    };
    store.apply_account_ban(&second_ban).await.unwrap();
    let first_page = store.list_active_account_bans(200, None, 1).await.unwrap();
    assert_eq!(first_page.len(), 1);
    assert_eq!(first_page[0].canonical_name, "beta");
    assert!(
        store
            .list_active_account_bans(200, Some("beta"), 1)
            .await
            .unwrap()
            .is_empty()
    );
    let raw = sqlx::SqlitePool::connect(&cluster.url()).await.unwrap();
    sqlx::query("UPDATE accounts SET disabled=true WHERE id=?1")
        .bind(second as i64)
        .execute(&raw)
        .await
        .unwrap();
    assert_eq!(
        store.account_ban_verdict(second, 200).await.unwrap(),
        AccountBanVerdict::Disabled
    );
    assert!(store.list_active_account_bans(200, None, 0).await.is_err());
    let overlong = AccountBanOperation {
        operation_id: [17; 16],
        account_id: target,
        expected_revision: 5,
        issuer_account_id: None,
        change: AccountBanChange::Ban {
            started_unix_millis: 100,
            expires_unix_millis: 300,
            reason: Some("x".repeat(2049)),
        },
    };
    assert!(matches!(
        store.apply_account_ban(&overlong).await,
        Err(StoreError::Invalid(_))
    ));
    raw.close().await;
    store.close().await;
}

#[tokio::test]
async fn ambiguous_legacy_source_histories_are_not_recovered_in_invocation_order() {
    let cluster = Cluster::start();
    let store = SqliteStore::connect(&cluster.url(), 4).await.unwrap();
    store.migrate().await.unwrap();
    store.bind_random_key(1, [44; 32]).await.unwrap();
    let pool = sqlx::SqlitePool::connect(&cluster.url()).await.unwrap();
    for invocation in [[7; 16], [8; 16]] {
        let mut value = checkpoint(0x50000001);
        value.invocation = invocation;
        sqlx::query("INSERT INTO npc_workflows(invocation,source_id,version,stage,program_hash,content_generation,key_version,completed,checkpoint) VALUES(?1,?2,1,0,?3,?4,1,false,?5)").bind(invocation.as_slice()).bind(i64::from(NPC)).bind(value.program_hash.as_slice()).bind(value.content_generation.as_slice()).bind(value.encode().unwrap()).execute(&pool).await.unwrap();
    }
    assert_eq!(
        store.pending_npc_source_ids(None, 16).await.unwrap(),
        vec![NPC]
    );
    assert!(store.npc_source_head(NPC).await.is_err());
    assert!(store.pending_npc_workflows(NPC, None, 16).await.is_err());
    assert!(store.pending_npc_source_ids(None, 257).await.is_err());
    pool.close().await;
    store.close().await;
}

#[tokio::test]
async fn counter_exhaustion_cannot_partially_transition_online() {
    let cluster = Cluster::start();
    let store = SqliteStore::connect(&cluster.url(), 2).await.unwrap();
    store.migrate().await.unwrap();
    let offline = store
        .create_owned_character(&snapshot(9002, 0, b"counter-limit"))
        .await
        .unwrap();
    let connection = sqlx::SqlitePool::connect(&cluster.url()).await.unwrap();
    sqlx::query("UPDATE character_ownership SET total_logins=2147483647 WHERE character_id=9002")
        .execute(&connection)
        .await
        .unwrap();
    let loading = store.begin_login(offline).await.unwrap().lease;
    assert!(matches!(
        store.finish_login_receipt(loading).await,
        Err(StoreError::Invalid("character login counter exhausted"))
    ));
    assert_eq!(store.character_lease(9002).await.unwrap(), Some(loading));
    assert_eq!(loading.state, OwnershipState::Loading);
    store.abort_loading(loading).await.unwrap();
}

#[tokio::test]
async fn routine_resolution_waits_for_original_writer_before_deciding_commit() {
    let cluster = Cluster::start();
    let store = SqliteStore::connect(&cluster.url(), 4).await.unwrap();
    store.migrate().await.unwrap();
    let lease = store
        .create_owned_character(&snapshot(400, 0, b"before"))
        .await
        .unwrap();
    let batch = OwnedSaveBatch {
        actor_identity: None,
        item_identities: vec![],
        snapshots: vec![snapshot(400, 1, b"after")],
        participants: vec![400],
        leases: vec![lease],
    };
    let pool = sqlx::SqlitePool::connect(&cluster.url()).await.unwrap();
    let mut original = pool.begin_with("BEGIN IMMEDIATE").await.unwrap();
    sqlx::query("UPDATE entity_snapshots SET version=2,payload=?1 WHERE object_id=400")
        .bind(b"after".as_slice())
        .execute(&mut *original)
        .await
        .unwrap();
    let resolver = store.clone();
    let request = batch.clone();
    let mut pending = tokio::spawn(async move { resolver.resolve_owned_batch(&request).await });
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(30), &mut pending)
            .await
            .is_err(),
        "uncommitted old row cannot resolve uncertain CAS"
    );
    original.commit().await.unwrap();
    let resolved = pending.await.unwrap().unwrap().unwrap();
    assert_eq!(resolved[0].persisted_version, 2);
    assert_eq!(
        resolved[0].mutation_revision,
        batch.snapshots[0].mutation_revision
    );
    assert!(
        store
            .resolve_owned_batch(&OwnedSaveBatch {
                actor_identity: None,
                item_identities: vec![],
                leases: vec![bace_persistence::CharacterLease {
                    epoch: lease.epoch + 1,
                    ..lease
                }],
                ..batch
            })
            .await
            .is_err()
    );
    pool.close().await;
    store.close().await;
}

#[tokio::test]
async fn projectile_renewal_at_exhaustion_is_atomic_and_rejects_stale_instance() {
    let cluster = Cluster::start();
    let store = SqliteStore::connect(&cluster.url(), 3).await.unwrap();
    store.migrate().await.unwrap();
    let owner = store.acquire_world_owner().await.unwrap();
    let epoch = owner.epoch();
    let raw = sqlx::SqlitePool::connect(&cluster.url()).await.unwrap();
    sqlx::query("UPDATE object_ids SET next_id=4294967292 WHERE kind='dynamic'")
        .execute(&raw)
        .await
        .unwrap();
    let leases = store
        .claim_projectile_aliases(epoch, Duration::ZERO, 64, vec![])
        .await
        .unwrap();
    assert_eq!(leases[2].alias(), EntityId(0xffff_fffe));
    assert!(store.allocate_dynamic_ids(1).await.is_err());
    assert!(
        store
            .claim_projectile_aliases(epoch, GRACE, 1, vec![])
            .await
            .is_err()
    );
    let mut retired = leases
        .into_iter()
        .enumerate()
        .map(|(i, lease)| {
            lease
                .retire(ObjectGuid(0x8000_0001_0000_0001 + i as u64), Duration::ZERO)
                .unwrap()
        })
        .collect::<Vec<_>>();
    let last = retired.pop().unwrap();
    // Simulate a competing renewal of just the second lease.
    sqlx::query("UPDATE projectile_aliases SET instance=1 WHERE alias=4294967293")
        .execute(&raw)
        .await
        .unwrap();
    assert!(matches!(
        store
            .claim_projectile_aliases(epoch, GRACE, 2, retired)
            .await,
        Err(StoreError::OwnershipConflict)
    ));
    let instances: Vec<i64> =
        sqlx::query_scalar("SELECT instance FROM projectile_aliases ORDER BY alias")
            .fetch_all(&raw)
            .await
            .unwrap();
    assert_eq!(instances, [0, 1, 0]);
    let reused = store
        .claim_projectile_aliases(epoch, GRACE, 64, vec![last])
        .await
        .unwrap();
    assert_eq!(reused[0].alias(), EntityId(0xffff_fffe));
    assert_eq!(reused[0].instance(), 1);
    for sql in [
        "UPDATE projectile_aliases SET instance=0 WHERE alias=4294967294",
        "DELETE FROM projectile_aliases",
        "INSERT OR REPLACE INTO projectile_aliases VALUES (4294967294,1,0)",
        "UPDATE projectile_aliases SET alias=42",
    ] {
        assert!(sqlx::query(sql).execute(&raw).await.is_err(), "{sql}");
    }
}
