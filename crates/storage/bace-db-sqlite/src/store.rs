use sqlx::{
    SqliteConnection, SqlitePool,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous},
};
use std::{
    path::Path,
    str::FromStr,
    time::{Duration, Instant},
};
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Sql(#[from] sqlx::Error),
    #[error(transparent)]
    Migration(#[from] sqlx::migrate::MigrateError),
    #[error("commit acknowledgment failed; resolve durable state before retrying: {0}")]
    CommitUncertain(#[source] sqlx::Error),
    #[error("mapped generation parent does not match current accepted layout")]
    GenerationConflict,
    #[error("character ownership epoch or state mismatch")]
    OwnershipConflict,
    #[error("revision conflict for object {0}")]
    Conflict(u32),
    #[error("account has no free character slots")]
    CharacterSlotsFull,
    #[error("invalid input: {0}")]
    Invalid(&'static str),
    #[error("publication does not exist, has already been decided, or is out of order")]
    PublicationOrder,
    #[error("publication {0} exceeds bounded mapped worker capacity")]
    PublicationTooLarge(i64),
    #[error("operation ID was reused with a different request")]
    OperationMismatch,
    #[error("character name in use")]
    NameConflict,
    #[error(transparent)]
    Journal(bace_db_journal::Error),
}
impl StoreError {
    /// SQLite returned BUSY and the operation did not commit. Errors with an
    /// unknown commit outcome have a separate variant.
    pub fn writer_contended(&self) -> bool {
        matches!(self, Self::Sql(error) if sqlite_busy(error))
    }
}
#[derive(Clone, Debug)]
pub struct SqliteStore {
    pub(crate) reserved: bool,
    pub(crate) game: Option<bace_db_journal::game::GameHandle>,
    pub(crate) pool: SqlitePool,
    pub(crate) player_writes: std::sync::Arc<tokio::sync::Mutex<()>>,
}
impl SqliteStore {
    pub async fn connect(url: &str, max_connections: u32) -> Result<Self, StoreError> {
        Self::connect_bounded(url, max_connections, Duration::from_secs(30)).await
    }

    pub async fn connect_writer(
        url: &str,
        operation_timeout: Duration,
    ) -> Result<Self, StoreError> {
        Self::connect_bounded(url, 1, operation_timeout).await
    }

    pub async fn connect_bounded(
        url: &str,
        max_connections: u32,
        operation_timeout: Duration,
    ) -> Result<Self, StoreError> {
        if !url.starts_with("sqlite:") {
            return Err(StoreError::Invalid(
                "expected a SQLite URL (sqlite://path); existing databases must be converted by their operators",
            ));
        }
        let options = SqliteConnectOptions::from_str(url)?;
        let path = options.get_filename();
        if path == Path::new(":memory:") || url.contains("mode=memory") {
            return Err(StoreError::Invalid(
                "the production database requires a SQLite file",
            ));
        }
        if let Some(parent) = path.parent().filter(|path| !path.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        let mut file = std::fs::OpenOptions::new();
        file.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            file.mode(0o600);
        }
        match file.open(path) {
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.into()),
        }
        let path = path.canonicalize()?;
        Self::open(options.filename(path), max_connections, operation_timeout).await
    }

    pub(crate) async fn open(
        options: SqliteConnectOptions,
        max_connections: u32,
        timeout: Duration,
    ) -> Result<Self, StoreError> {
        if max_connections == 0 {
            return Err(StoreError::Invalid("pool must be bounded and nonzero"));
        }
        if !(Duration::from_millis(10)..=Duration::from_secs(60)).contains(&timeout) {
            return Err(StoreError::Invalid(
                "operation timeout must be between 10ms and 60s",
            ));
        }
        let pool = SqlitePoolOptions::new()
            .max_connections(max_connections)
            .acquire_timeout(timeout)
            .after_connect(move |connection, _| Box::pin(set_deadline(connection, timeout)))
            .before_acquire(move |connection, _| {
                Box::pin(async move {
                    set_deadline(connection, timeout).await?;
                    Ok(true)
                })
            })
            .connect_with(
                options
                    .create_if_missing(true)
                    .foreign_keys(true)
                    .journal_mode(SqliteJournalMode::Wal)
                    .synchronous(SqliteSynchronous::Full)
                    .busy_timeout(timeout / 2),
            )
            .await?;
        Ok(Self {
            pool,
            reserved: false,
            game: None,
            player_writes: Default::default(),
        })
    }

    pub async fn migrate(&self) -> Result<(), StoreError> {
        sqlx::migrate!("./migrations").run(&self.pool).await?;
        Ok(())
    }
    pub async fn close(&self) {
        if let Err(e) = self.drain_player_journal().await {
            eprintln!("player journal shutdown failed: {e}");
        }
        if !self.reserved {
            self.pool.close().await;
        }
    }
    pub async fn drain_player_journal(&self) -> Result<(), StoreError> {
        if !self.reserved
            && let Some(g) = &self.game
        {
            g.close().await?;
        }
        Ok(())
    }
}

async fn set_deadline(
    connection: &mut SqliteConnection,
    timeout: Duration,
) -> Result<(), sqlx::Error> {
    let deadline = Instant::now() + timeout;
    connection
        .lock_handle()
        .await?
        .set_progress_handler(1000, move || Instant::now() < deadline);
    Ok(())
}

pub(crate) fn commit_error(error: sqlx::Error) -> StoreError {
    // A deferred constraint or a busy writer leaves the transaction open for
    // rollback. Treat I/O failures during COMMIT conservatively as uncertain.
    match &error {
        sqlx::Error::Database(db)
            if db.is_unique_violation()
                || db.is_foreign_key_violation()
                || db.is_check_violation()
                || db.kind() == sqlx::error::ErrorKind::NotNullViolation
                || sqlite_busy(&error) =>
        {
            StoreError::Sql(error)
        }
        _ => StoreError::CommitUncertain(error),
    }
}

fn sqlite_busy(error: &sqlx::Error) -> bool {
    error
        .as_database_error()
        .and_then(|error| error.code())
        .and_then(|code| code.parse::<i32>().ok())
        .is_some_and(|code| code & 0xff == 5)
}

/// These bounded identity sets contain typed integers only. Embed them so each
/// query can use an indexed IN predicate without serializing IDs or exceeding
/// SQLite's bind-parameter limit. Callers disable statement caching for these queries.
pub(crate) fn sql_ids(ids: &[i64]) -> String {
    use std::fmt::Write;
    let mut list = String::new();
    for id in ids {
        if !list.is_empty() {
            list.push(',');
        }
        write!(&mut list, "{id}").expect("writing to a String cannot fail");
    }
    list
}
