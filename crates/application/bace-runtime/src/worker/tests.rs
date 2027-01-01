use super::*;
use bace_content_tools::compile;
use bace_persistence::ContentCandidate;
struct Cluster(tempfile::TempDir);
impl Cluster {
    fn start() -> Self {
        Self(tempfile::tempdir().unwrap())
    }
    fn url(&self) -> String {
        format!("sqlite://{}/betterace.sqlite3", self.0.path().display())
    }
}
fn candidate(id: u32) -> ContentCandidate {
    let name = format!("native_{id}");
    let bytes = compile(&format!(
        "schema_version=1\nweenie_id={id}\nclass_name=\"{name}\"\nweenie_type=1\n"
    ))
    .unwrap();
    ContentCandidate {
        wcid: id,
        class_name: name,
        weenie_type: 1,
        bytes,
    }
}

#[tokio::test]
async fn shutdown_cancels_blocked_publication_then_restart_recovers_heads() {
    let cluster = Cluster::start();
    let store = SqliteStore::connect(&cluster.url(), 2).await.unwrap();
    store.migrate().await.unwrap();
    let initial = store.insert_candidates(&[candidate(1)]).await.unwrap();
    store.accept_validated(initial).await.unwrap();
    let raw = sqlx::SqlitePool::connect(&cluster.url()).await.unwrap();
    // WAL readers can load the accepted heads while a separate transaction
    // holds SQLite's writer lock. The pending publication must survive shutdown.
    store.insert_candidates(&[candidate(2)]).await.unwrap();
    {
        let lock = raw.begin_with("BEGIN IMMEDIATE").await.unwrap();
        let (stop, stopped) = tokio::sync::oneshot::channel();
        let url = cluster.url();
        let worker = tokio::spawn(async move {
            run_until(
                &url,
                2,
                Duration::from_secs(10),
                Duration::from_millis(250),
                async {
                    stopped.await.unwrap();
                    Ok(())
                },
            )
            .await
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!worker.is_finished());
        assert_eq!(
            store.content_status().await.unwrap().pending_publications,
            1
        );
        stop.send(()).unwrap();
        let result = tokio::time::timeout(Duration::from_secs(1), worker)
            .await
            .expect("shutdown must not wait for the externally held lock")
            .unwrap();
        assert!(matches!(
            result,
            Ok(()) | Err(WorkerError::Deadline("pool shutdown"))
        ));
        lock.rollback().await.unwrap();
        assert_eq!(
            load_catalog(&store).await.unwrap().snapshot().revision(),
            initial as u64
        );
    }
    // Canceled acceptance leaves durable pending work recoverable by a new worker.
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let url = cluster.url();
    let worker = tokio::spawn(async move {
        run_until(
            &url,
            2,
            Duration::from_secs(10),
            Duration::from_secs(1),
            async {
                stopped.await.unwrap();
                Ok(())
            },
        )
        .await
    });
    tokio::time::timeout(Duration::from_secs(3), async {
        while store.content_status().await.unwrap().active_templates != 2 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    stop.send(()).unwrap();
    worker.await.unwrap().unwrap();
    assert_eq!(load_catalog(&store).await.unwrap().snapshot().len(), 2);
    raw.close().await;
    store.close().await;
}
