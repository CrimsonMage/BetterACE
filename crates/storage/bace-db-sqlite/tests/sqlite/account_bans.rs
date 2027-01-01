use super::*;
use bace_auth::{AccountName, AccountRepository, NewAccount, PasswordService};
use bace_persistence::{AccountBanChange, AccountBanOperation, AccountBanVerdict};

pub(super) async fn account(
    store: &SqliteStore,
    name: &str,
    password: &bace_auth::PasswordHashRecord,
) -> u64 {
    let bace_auth::CreateAccountOutcome::Created(created) = store
        .create(NewAccount {
            name: AccountName::parse(name).unwrap(),
            password_hash: password.clone(),
        })
        .await
        .unwrap()
    else {
        panic!("new account already exists")
    };
    created.id.0
}

#[tokio::test]
async fn bans_commit_replay_cas_and_expire_before_login() {
    let cluster = Cluster::start();
    let store = cluster.connect(4).await.unwrap();
    store.migrate().await.unwrap();
    let password = PasswordService::new(1).unwrap().hash(b"secret").unwrap();
    let issuer = account(&store, "issuer", &password).await;
    let target = account(&store, "target", &password).await;
    assert_eq!(
        store.account_ban_verdict(target, 1000).await.unwrap(),
        AccountBanVerdict::Allowed
    );
    assert_eq!(
        store.account_ban_verdict(99999, 1000).await.unwrap(),
        AccountBanVerdict::Missing
    );
    let ban = AccountBanOperation {
        operation_id: [1; 16],
        account_id: target,
        expected_revision: 1,
        issuer_account_id: Some(issuer),
        change: AccountBanChange::Ban {
            started_unix_millis: 1000,
            expires_unix_millis: 2000,
            reason: Some("reason one".into()),
        },
    };
    let committed = store.apply_account_ban(&ban).await.unwrap();
    assert_eq!(committed.account_revision, 2);
    let record = committed.ban.as_ref().unwrap();
    assert_eq!(record.started_unix_millis, 1000);
    assert_eq!(record.expires_unix_millis, 2000);
    assert_eq!(record.issuer_account_id, Some(issuer));
    assert_eq!(record.reason.as_deref(), Some("reason one"));
    assert_eq!(store.apply_account_ban(&ban).await.unwrap(), committed);
    assert!(matches!(
        store.account_ban_verdict(target, 1999).await.unwrap(),
        AccountBanVerdict::Banned(_)
    ));
    assert_eq!(
        store.list_active_account_bans(1999, None, 1).await.unwrap()[0]
            .issuer_canonical_name
            .as_deref(),
        Some("issuer")
    );
    assert!(
        store
            .list_active_account_bans(2000, None, 100)
            .await
            .unwrap()
            .is_empty()
    );
    let AccountBanVerdict::Expired(expired) =
        store.account_ban_verdict(target, 2000).await.unwrap()
    else {
        panic!("expiry boundary must remain explicit")
    };
    assert_eq!(expired.account_revision, 2);
    let too_early = AccountBanOperation {
        operation_id: [2; 16],
        account_id: target,
        expected_revision: 2,
        issuer_account_id: None,
        change: AccountBanChange::Expire {
            now_unix_millis: 1999,
        },
    };
    assert!(matches!(
        store.apply_account_ban(&too_early).await,
        Err(StoreError::OwnershipConflict)
    ));
    assert!(matches!(
        store.account_ban_verdict(target, 1999).await.unwrap(),
        AccountBanVerdict::Banned(_)
    ));
    let expire = AccountBanOperation {
        operation_id: [3; 16],
        change: AccountBanChange::Expire {
            now_unix_millis: 2000,
        },
        ..too_early
    };
    let cleared = store.apply_account_ban(&expire).await.unwrap();
    assert_eq!(cleared.account_revision, 3);
    assert!(cleared.ban.is_none());
    assert_eq!(store.apply_account_ban(&expire).await.unwrap(), cleared);
    assert_eq!(
        store.account_ban_verdict(target, 2000).await.unwrap(),
        AccountBanVerdict::Allowed
    );
    assert_eq!(store.apply_account_ban(&ban).await.unwrap(), committed);
    let mut mismatch = expire.clone();
    mismatch.change = AccountBanChange::Unban;
    assert!(matches!(
        store.apply_account_ban(&mismatch).await,
        Err(StoreError::OperationMismatch)
    ));
    store.close().await;
}
