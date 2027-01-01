//! Only bounded point lookups may pass an in-flight sync. Lease operations,
//! roster retirement, receipts and uncertain-write resolution stay FIFO.
use super::{Changes, Error, GameHandle, Key, Transaction};
use bace_auth::{AccountName, AccountRecord};
use bace_persistence::StoredAggregate;
use std::sync::atomic::Ordering;

impl GameHandle {
    fn during_sync<T>(
        &self,
        query: impl FnOnce(&Transaction<'_>) -> Result<Option<T>, Error>,
    ) -> Result<Option<T>, Error> {
        let index = self.committed.upgrade().ok_or(Error::Poisoned)?;
        let Ok(index) = index.try_read() else {
            return Ok(None);
        };
        if !index.syncing.load(Ordering::Acquire) {
            return Ok(None);
        }
        index.reader.as_ref().ok_or(Error::Poisoned)?;
        let _permit = self.admission.try_acquire().map_err(|_| Error::Full)?;
        let view = Transaction {
            state: index.game.as_ref().ok_or(Error::Poisoned)?,
            changes: Changes::new(),
            pending: 0,
            routine_limit: 0,
        };
        query(&view)
    }

    /// Read the last published revision. Never use a point read to reconcile
    /// a timed-out save. Only the ordered resolve methods fence that write.
    pub async fn load_snapshot(&self, id: u32) -> Result<Option<StoredAggregate>, Error> {
        if let Some(result) = self.during_sync(|tx| {
            // Large records still use the blocking pool and ordered writer.
            if tx
                .raw(&Key::Row(id))
                .is_some_and(|bytes| bytes.len() > 64 << 10)
            {
                return Ok(None);
            }
            tx.load(id).map(Some)
        })? {
            return Ok(result);
        }
        self.call(move |tx| tx.load(id)).await
    }

    /// Authentication reads a committed account. Password verification
    /// remains separate from this index lookup.
    pub async fn lookup_account(&self, name: &AccountName) -> Result<Option<AccountRecord>, Error> {
        if let Some(result) = self.during_sync(|tx| tx.find_by_name(name).map(Some))? {
            return Ok(result);
        }
        let name = name.clone();
        self.call(move |tx| tx.find_by_name(&name)).await
    }
}
