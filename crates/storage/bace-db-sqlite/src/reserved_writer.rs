use crate::{SqliteStore, StoreError};
use std::time::Duration;

impl SqliteStore {
    /// Reserve a connection for saves against the already admitted database file.
    pub async fn reserved_writer(&self, timeout: Duration) -> Result<Self, StoreError> {
        if let Some(game) = &self.game {
            return Ok(Self {
                reserved: true,
                game: Some(game.reserved()),
                ..self.clone()
            });
        }
        let mut writer = Self::open((*self.pool.connect_options()).clone(), 1, timeout).await?;
        writer.player_writes = self.player_writes.clone();

        Ok(writer)
    }

    // SQLite BUSY retries can repeatedly lose to a busy save queue. Take
    // FIFO turns across the two pools for player lease and snapshot writes.
    // Acquire capacity first so read pressure cannot hold the writer turn.
    // BEGIN IMMEDIATE and the database fences remain authoritative.
    pub(crate) async fn player_writer(
        &self,
    ) -> Result<
        (
            tokio::sync::MutexGuard<'_, ()>,
            sqlx::pool::PoolConnection<sqlx::Sqlite>,
        ),
        StoreError,
    > {
        let connection = self.pool.acquire().await?;
        Ok((self.player_writes.lock().await, connection))
    }
}
