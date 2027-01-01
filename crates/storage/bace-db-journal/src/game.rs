//! CP05 stores one ordered, versioned set of typed records. Each transaction
//! stages changes privately and appends one checksummed operation before
//! publishing any of them. No gameplay structs or SQL statements are stored.
mod tables;
use crate::{Error, Journal, Limits, checkpoint::Format, frame, rolling};
use serde::{Serialize, de::DeserializeOwned};
use std::{io, path::Path, sync::Arc};
use tables::{Changes, Key};
pub(crate) use tables::{Frozen, TABLE_LIMIT, Tables};
use tokio::sync::{Mutex, Semaphore};

pub struct GameDatabase(Journal);
pub struct Transaction<'a> {
    state: &'a Tables,
    changes: Changes,
    pending: usize,
    routine_limit: usize,
}
impl GameDatabase {
    pub fn create(path: &Path, limits: Limits) -> Result<Self, Error> {
        Journal::create_segmented(path, [], limits, Format::Game).map(Self)
    }
    pub fn open(path: &Path, limits: Limits) -> Result<Self, Error> {
        Journal::open_mode(path, limits, true).map(Self)
    }
    pub fn checkpoint(&mut self) -> Result<(), Error> {
        self.0.checkpoint()
    }
    pub fn stats(&self) -> crate::Stats {
        self.0.stats()
    }
    pub fn transaction<T>(
        &mut self,
        f: impl FnOnce(&mut Transaction<'_>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let db = &mut self.0;
        db.poll_checkpoint()?;
        let (value, encoded, window) = {
            let index = db.index.read().map_err(|_| Error::Poisoned)?;
            let state = index.game.as_ref().ok_or(Error::Poisoned)?;
            let mut tx = Transaction {
                state,
                changes: Changes::new(),
                pending: 0,
                routine_limit: db.limits.owners,
            };
            let result = f(&mut tx)?;
            if tx.pending != 0 {
                return Err(Error::Invalid("aborted game transaction"));
            }
            if tx.changes.is_empty() {
                return Ok(result);
            }
            // Only row-only writes may be overtaken by point reads. Account,
            // lease, epoch and ownership transitions always use the FIFO path.
            let window = tx
                .changes
                .keys()
                .all(|k| matches!(k, Key::Row(_)))
                .then(|| index.syncing.clone());
            (result, state.encode(&tx.changes)?, window)
        };
        rolling::maintain(db)?;
        let seq = db.sequence.checked_add(1).ok_or(Error::Full)?;
        frame::database(&mut db.buffer, seq, &[], &encoded);
        let result = db.append_frame_with_window(seq, None, window);
        db.invalidate_if_poisoned();
        result?;
        Ok(value)
    }
}

/// A single FIFO writer per shard. A cancelled request retains its permit
/// and writer lock until the blocking operation completes.
#[derive(Clone)]
pub struct GameHandle {
    db: Arc<Mutex<Option<GameDatabase>>>,
    committed: std::sync::Weak<std::sync::RwLock<crate::store::Index>>,
    admission: Arc<Semaphore>,
}
impl std::fmt::Debug for GameHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("GameHandle")
    }
}
impl GameHandle {
    pub fn new(db: GameDatabase) -> Self {
        Self {
            committed: Arc::downgrade(&db.0.index),
            db: Arc::new(Mutex::new(Some(db))),
            admission: Arc::new(Semaphore::new(32)),
        }
    }
    pub fn reserved(&self) -> Self {
        Self {
            db: self.db.clone(),
            committed: self.committed.clone(),
            admission: Arc::new(Semaphore::new(2)),
        }
    }
    /// Check the published epoch without joining the transaction queue. The
    /// exclusive world lock remains held by the caller. Only publication holds
    /// the index write lock, never the disk sync preceding it.
    pub async fn check_world(&self, expected: u64) -> Result<(), Error> {
        loop {
            if let Ok(mut guard) = self.db.try_lock() {
                guard.as_mut().ok_or(Error::Poisoned)?.0.poll_checkpoint()?;
            }
            {
                let shared = self.committed.upgrade().ok_or(Error::Poisoned)?;
                match shared.try_read() {
                    Ok(index) => {
                        index.reader.as_ref().ok_or(Error::Poisoned)?;
                        let tables = index.game.as_ref().ok_or(Error::Poisoned)?;
                        let epoch = tables.get(&Key::Epoch).map(decode::<u64>).transpose()?;
                        return if epoch == Some(expected) {
                            Ok(())
                        } else {
                            Err(Error::OwnershipConflict)
                        };
                    }
                    Err(std::sync::TryLockError::Poisoned(_)) => return Err(Error::Poisoned),
                    Err(std::sync::TryLockError::WouldBlock) => {}
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
        }
    }
    pub async fn call<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Transaction<'_>) -> Result<T, Error> + Send + 'static,
    ) -> Result<T, Error> {
        let permit = self
            .admission
            .clone()
            .try_acquire_owned()
            .map_err(|_| Error::Full)?;
        let mut db = self.db.clone().lock_owned().await;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            db.as_mut().ok_or(Error::Poisoned)?.transaction(f)
        })
        .await
        .map_err(|_| Error::Uncertain(io::Error::other("game writer aborted")))?
    }
    /// Snapshot cumulative foreground and checkpoint counters between writer turns.
    pub async fn stats(&self) -> Result<crate::Stats, Error> {
        let guard = self.db.lock().await;
        Ok(guard.as_ref().ok_or(Error::Poisoned)?.stats())
    }
    pub async fn close(&self) -> Result<(), Error> {
        let mut guard = self.db.clone().lock_owned().await;
        tokio::task::spawn_blocking(move || {
            if let Some(db) = guard.as_mut() {
                db.0.finish_checkpoint()?;
                db.0.healthy()?;
                db.0.index.write().map_err(|_| Error::Poisoned)?.reader = None;
                *guard = None;
            }
            Ok(())
        })
        .await
        .map_err(|_| Error::Poisoned)?
    }
}
impl Transaction<'_> {
    // A caller may inspect an error and still return Ok. Never publish a
    // partially staged operation in that case, including nested operations.
    fn stage<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T, Error>) -> Result<T, Error> {
        self.pending += 1;
        let value = f(self)?;
        self.pending -= 1;
        Ok(value)
    }
    fn raw(&self, key: &Key) -> Option<&[u8]> {
        self.changes
            .get(key)
            .map_or_else(|| self.state.get(key), |v| v.as_deref())
    }
    fn get<T: DeserializeOwned>(&self, key: Key) -> Result<Option<T>, Error> {
        self.raw(&key).map(decode).transpose()
    }
    fn required<T: DeserializeOwned>(&self, key: Key) -> Result<T, Error> {
        self.get(key)?.ok_or(Error::OwnershipConflict)
    }
    fn put(&mut self, key: Key, value: impl Serialize) -> Result<(), Error> {
        self.changes.insert(key, Some(Arc::from(encode(&value)?)));
        Ok(())
    }
    fn remove(&mut self, key: Key) {
        self.changes.insert(key, None);
    }
    fn keys(&self, low: Key, high: Key, n: usize) -> Vec<Key> {
        self.state.keys(&self.changes, low, high, n)
    }
}
fn encode<T: Serialize>(value: &T) -> Result<Vec<u8>, Error> {
    postcard::to_stdvec(value).map_err(|_| Error::Invalid("game record"))
}
fn decode<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, Error> {
    let (value, rest) =
        postcard::take_from_bytes(bytes).map_err(|_| Error::Corrupt("game record"))?;
    if !rest.is_empty() {
        return Err(Error::Corrupt("trailing game data"));
    }
    Ok(value)
}
mod accounts;
mod group;
mod players;
mod published;
mod saves;
pub use group::{MAX_ROUTINE_GROUP, routine_prefix};
pub use players::{PlayerIdentity, PlayerIdentityQuery};

fn unix_time() -> Result<i64, Error> {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .map_err(|_| Error::Invalid("system clock"))
}
mod allegiance;
mod constructed_promotion;
mod housing;
mod inventory;
mod leases;
mod npc_workflow;
mod placements;
mod recalls;
pub use npc_workflow::StoredNpcSourceHead;
mod projectiles;
mod staff_gags;
mod vendor_stock;

#[cfg(test)]
mod tests;
