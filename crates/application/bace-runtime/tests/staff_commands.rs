struct Cluster {
    directory: tempfile::TempDir,
}
impl Cluster {
    fn start() -> Self {
        Self {
            directory: tempfile::tempdir().unwrap(),
        }
    }
    fn url(&self) -> String {
        format!(
            "sqlite://{}/betterace.sqlite3",
            self.directory.path().display()
        )
    }
}
use bace_auth::{
    AccessLevel, AccountAdminRepository, AccountName, CharacterPrivileges, StaffPrincipal,
};
use bace_db_sqlite::SqliteStore;
use bace_runtime::{authentication::PasswordExecutor, staff_commands::*};
#[tokio::test]
async fn account_commands_preserve_exact_pending_write_through_cancel_and_recheck_authority() {
    let cluster = Cluster::start();
    let store = SqliteStore::connect(&cluster.url(), 4).await.unwrap();
    store.migrate().await.unwrap();
    let service = StaffAccountService::new(
        store.clone(),
        PasswordExecutor::new(1).unwrap(),
        1,
        AccessLevel::Player,
    )
    .unwrap();
    let PreparedStaffAccount::Write(mut create) = service
        .prepare(
            &StaffCommandIdentity::Host,
            "accountcreate Rune old-secret Admin",
            [1; 16],
        )
        .await
        .unwrap()
    else {
        panic!("write required")
    };
    assert!(matches!(
        service
            .prepare(&StaffCommandIdentity::Host, "accountget Rune", [0; 16])
            .await,
        Err(StaffCommandError::Busy)
    ));
    let account = create.commit().await.unwrap();
    assert_eq!(account.access, AccessLevel::Admin);
    assert_eq!(create.commit().await.unwrap(), account);
    let identity = StaffCommandIdentity::Game {
        account: account.account,
        name: AccountName::parse("Rune").unwrap(),
        principal: StaffPrincipal {
            account_access: AccessLevel::Admin,
            character: CharacterPrivileges::from_account(AccessLevel::Admin),
            in_world: true,
        },
    };
    assert!(matches!(
        service
            .prepare(&identity, "passwd wrong new-secret", [2; 16])
            .await,
        Err(StaffCommandError::Credentials)
    ));
    let PreparedStaffAccount::Write(mut password) = service
        .prepare(&identity, "passwd old-secret new-secret", [2; 16])
        .await
        .unwrap()
    else {
        panic!("write required")
    };
    let pool = sqlx::SqlitePool::connect(&cluster.url()).await.unwrap();
    let lock = pool.begin_with("BEGIN IMMEDIATE").await.unwrap();
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(20), password.commit())
            .await
            .is_err()
    );
    assert!(password.uncertain());
    assert!(matches!(
        service.prepare(&identity, "accountget Rune", [0; 16]).await,
        Err(StaffCommandError::Busy)
    ));
    lock.rollback().await.unwrap();
    let changed = password.commit().await.unwrap();
    assert_eq!(changed.revision, 2);
    assert!(!password.uncertain());
    let PreparedStaffAccount::Write(mut reset) = service
        .prepare(&identity, "set-accountpassword Rune reset-secret", [5; 16])
        .await
        .unwrap()
    else {
        panic!("staff password write required")
    };
    let receipt = reset.commit().await.unwrap();
    assert_eq!(receipt.revision, 3);
    assert_eq!(reset.commit().await.unwrap(), receipt);
    assert!(matches!(
        service
            .prepare(&identity, "passwd new-secret next-secret", [6; 16])
            .await,
        Err(StaffCommandError::Credentials)
    ));
    let PreparedStaffAccount::Write(mut verified) = service
        .prepare(&identity, "passwd reset-secret next-secret", [6; 16])
        .await
        .unwrap()
    else {
        panic!("new credentials were not accepted")
    };
    assert_eq!(verified.commit().await.unwrap().revision, 4);
    let PreparedStaffAccount::Write(mut demote) = service
        .prepare(&identity, "set-accountaccess Rune Player", [3; 16])
        .await
        .unwrap()
    else {
        panic!("write required")
    };
    demote.commit().await.unwrap();
    assert!(matches!(
        service
            .prepare(&identity, "set-accountaccess Rune Admin", [4; 16])
            .await,
        Err(StaffCommandError::Forbidden)
    ));
    assert_eq!(
        store
            .account_for_admin(&AccountName::parse("Rune").unwrap())
            .await
            .unwrap()
            .unwrap()
            .account
            .access_level,
        AccessLevel::Player
    );
    pool.close().await;
    store.close().await;
}
