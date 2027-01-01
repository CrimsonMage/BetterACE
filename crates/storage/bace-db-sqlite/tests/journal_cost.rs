//! Local I/O experiment only. The flat file is a lower bound on append work.
//! It has no database semantics, recovery or permission to store live state.
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqliteSynchronous};
use sqlx::{Connection, SqliteConnection};
use std::io::Write;
use std::time::{Duration, Instant};

const ROWS: i64 = 1_000;
const WIDTH: usize = 4096;

fn append_cost(group: i64) -> Duration {
    let mut file = tempfile::tempfile().unwrap();
    let mut block = [1u8; WIDTH];
    let start = Instant::now();
    for id in 1..=ROWS {
        block[..8].copy_from_slice(&id.to_le_bytes());
        file.write_all(&block).unwrap();
        if id % group == 0 || id == ROWS {
            file.sync_all().unwrap();
        }
    }
    let elapsed = start.elapsed();
    assert_eq!(file.metadata().unwrap().len(), ROWS as u64 * WIDTH as u64);
    elapsed
}

async fn sqlite_cost(group: i64) -> Result<Duration, sqlx::Error> {
    let directory = tempfile::tempdir()?;
    let options = SqliteConnectOptions::new()
        .filename(directory.path().join("probe.sqlite3"))
        .create_if_missing(true)
        .foreign_keys(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Full);
    let mut connection = SqliteConnection::connect_with(&options).await?;
    sqlx::query("CREATE TABLE probe(id INTEGER PRIMARY KEY, revision INTEGER, payload BLOB)")
        .execute(&mut connection)
        .await?;
    sqlx::query(
        "WITH RECURSIVE ids(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM ids WHERE i<?)
        INSERT INTO probe SELECT i,0,zeroblob(?) FROM ids",
    )
    .bind(ROWS)
    .bind(WIDTH as i64)
    .execute(&mut connection)
    .await?;
    sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
        .execute(&mut connection)
        .await?;
    let mut block = [1u8; WIDTH];
    let start = Instant::now();
    let mut id = 1;
    while id <= ROWS {
        let mut write = connection.begin_with("BEGIN IMMEDIATE").await?;
        for _ in 0..group.min(ROWS - id + 1) {
            block[..8].copy_from_slice(&id.to_le_bytes());
            let result =
                sqlx::query("UPDATE probe SET revision=1,payload=? WHERE id=? AND revision=0")
                    .bind(block.as_slice())
                    .bind(id)
                    .execute(&mut *write)
                    .await?;
            assert_eq!(result.rows_affected(), 1);
            id += 1;
        }
        write.commit().await?;
    }
    let elapsed = start.elapsed();
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM probe WHERE revision=1 AND length(payload)=?")
            .bind(WIDTH as i64)
            .fetch_one(&mut connection)
            .await?;
    assert_eq!(count, ROWS);
    connection.close().await?;
    Ok(elapsed)
}

#[tokio::test]
#[ignore = "manual filesystem timing probe, run with --release and --nocapture"]
async fn durable_group_cost() -> Result<(), sqlx::Error> {
    for groups in [[1, 16], [16, 1], [1, 16]] {
        for group in groups {
            let append = append_cost(group);
            let sqlite = sqlite_cost(group).await?;
            println!("rows={ROWS} group={group} raw_append={append:?} sqlite_cas={sqlite:?}");
        }
    }
    Ok(())
}
