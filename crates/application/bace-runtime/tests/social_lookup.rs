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
use bace_db_sqlite::SqliteStore;
use bace_gameplay_api::{ActionContext, SessionId, social::SocialRequest};
use bace_runtime::social_lookup::{PendingSocialAction, SocialLookupService};
use bace_types::{AccountId, EntityId};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
fn action(sequence: u32) -> PendingSocialAction {
    PendingSocialAction {
        context: ActionContext {
            actor: EntityId(0x50000001),
            account: AccountId(1),
            session: SessionId(7),
            sequence,
        },
        request: SocialRequest::AddFriend("Missing".into()),
    }
}
#[tokio::test]
async fn identity_reads_yield_to_save_pressure_and_shutdown_recovers_unadmitted_action() {
    let cluster = Cluster::start();
    let store = SqliteStore::connect(&cluster.url(), 1).await.unwrap();
    store.migrate().await.unwrap();
    let pressure = Arc::new(AtomicBool::new(true));
    let mut lookup =
        SocialLookupService::start_with_pressure(store.clone(), 2, pressure.clone()).unwrap();
    lookup.begin(action(3)).unwrap();
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert_eq!(lookup.poll(2).unwrap(), 0);
    pressure.store(false, Ordering::Release);
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        if lookup.poll(2).unwrap() > 0 {
            break;
        }
        assert!(Instant::now() < deadline, "identity read did not resume");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let mut received = false;
    assert_eq!(lookup.flush(2,|command|{
        assert!(matches!(command,bace_simulation::Command::SocialResolved{context,identity:None,..} if context.sequence==3));received=true;Ok(())
    }),1);
    assert!(received);
    pressure.store(true, Ordering::Release);
    lookup.begin(action(4)).unwrap();
    let started = Instant::now();
    let (pending, result) = tokio::task::spawn_blocking(move || lookup.stop())
        .await
        .unwrap();
    result.unwrap();
    assert!(started.elapsed() < Duration::from_secs(1));
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].context.sequence, 4);
    store.close().await;
}
