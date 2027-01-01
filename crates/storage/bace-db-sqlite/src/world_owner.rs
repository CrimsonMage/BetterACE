use crate::{SqliteStore, StoreError};
use sqlx::{ConnectOptions, SqliteConnection};
use std::fs::{File, OpenOptions, TryLockError};
use std::time::Duration;

#[cfg(test)]
mod tests;

/// One operating-system lock per canonical database file, held for the world lifetime.
/// The durable epoch still fences jobs on separate connections after a restart.
pub struct WorldOwner {
    lock: File,
    store: SqliteStore,
    verifier: SqliteConnection,
    epoch: u64,
}

impl SqliteStore {
    pub async fn acquire_world_owner(&self) -> Result<WorldOwner, StoreError> {
        let path = self.pool.connect_options().get_filename().canonicalize()?;
        let mut lock_path = path.into_os_string();
        lock_path.push(".world-lock");
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(lock_path)?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(StoreError::OwnershipConflict),
            Err(TryLockError::Error(error)) => return Err(error.into()),
        }
        let epoch: Option<i64> = sqlx::query_scalar("UPDATE world_execution_epoch SET epoch=epoch+1 WHERE singleton AND epoch<9223372036854775807 RETURNING epoch")
            .fetch_optional(&self.pool).await?;
        let epoch = epoch.ok_or(StoreError::Invalid("world execution epoch exhausted"))? as u64;
        // Keep the tiny epoch read independent of queued login/save queries.
        let verifier = self
            .pool
            .connect_options()
            .as_ref()
            .clone()
            .read_only(true)
            .create_if_missing(false)
            .busy_timeout(Duration::from_millis(200))
            .connect()
            .await?;
        Ok(WorldOwner {
            lock,
            store: self.clone(),
            verifier,
            epoch,
        })
    }
}

impl WorldOwner {
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Startup-only crash recovery after exclusive world ownership is established.
    /// Batches fence every previous lease, including offline jobs, while retaining
    /// the last durable snapshot. This cannot restore unsaved crash-lost memory.
    pub async fn recover_characters(&mut self) -> Result<u64, StoreError> {
        let mut after = 0_i64;
        let mut count = 0_u64;
        loop {
            let mut tx = self.store.pool.begin_with("BEGIN IMMEDIATE").await?;
            let ids: Vec<i64> = sqlx::query_scalar("SELECT character_id FROM character_ownership WHERE character_id>?1 ORDER BY character_id LIMIT 1024")
                .bind(after).fetch_all(&mut *tx).await?;
            if ids.is_empty() {
                tx.rollback().await?;
                return Ok(count);
            }
            for id in &ids {
                let changed = sqlx::query("UPDATE character_ownership SET epoch=epoch+1,state='offline' WHERE character_id=?1 AND epoch<9223372036854775807")
                    .bind(id).execute(&mut *tx).await?.rows_affected();
                if changed != 1 {
                    return Err(StoreError::OwnershipConflict);
                }
            }
            tx.commit().await.map_err(crate::store::commit_error)?;
            after = *ids
                .last()
                .ok_or(StoreError::Invalid("empty recovery batch"))?;
            count += ids.len() as u64;
        }
    }

    /// Call from lifecycle I/O, never from simulation. A failure requires stopping
    /// new world admission and recovering/draining the existing simulation owner.
    pub async fn check(&mut self) -> Result<(), StoreError> {
        let current: i64 =
            sqlx::query_scalar("SELECT epoch FROM world_execution_epoch WHERE singleton")
                .fetch_one(&mut self.verifier)
                .await?;
        if current as u64 != self.epoch {
            return Err(StoreError::OwnershipConflict);
        }
        Ok(())
    }

    pub async fn close(self) -> Result<(), StoreError> {
        self.lock.unlock()?;
        Ok(())
    }
}
