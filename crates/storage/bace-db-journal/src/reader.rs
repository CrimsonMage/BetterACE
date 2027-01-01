//! One independent entry reader. Pin at most one owner tree per call under
//! a short metadata lock. File reads, allocation of payloads and checksum
//! verification happen after releasing the lock.
use crate::{
    Error, Journal,
    index::Index,
    store::{MAX_BYTES, ROWS, read_row},
};
use bace_persistence::{CharacterLease, StoredAggregate};
use std::{
    collections::HashMap,
    sync::{Arc, RwLock, Weak},
};

pub(crate) type Children = HashMap<u32, Vec<u32>>;

pub struct EntryReader {
    index: Weak<RwLock<Index>>,
}

impl Journal {
    /// One reader per rolling writer. A read overlapping a commit sees a
    /// complete version from before or after it. No login lease is acquired.
    pub fn entry_reader(&mut self) -> Result<EntryReader, Error> {
        self.healthy()?;
        if self.rolling.is_none() || self.reader_taken {
            return Err(Error::Invalid("requires rolling writer without a reader"));
        }
        self.reader_taken = true;
        Ok(EntryReader {
            index: Arc::downgrade(&self.index),
        })
    }
}

pub(crate) fn owner_ids(index: &Index, lease: CharacterLease) -> Result<Vec<u32>, Error> {
    let id = lease.character_id;
    if index.get(&id).and_then(|r| r.lease) != Some(lease) {
        return Err(Error::Conflict(id));
    }
    let mut ids = vec![id];
    let mut bytes = 0;
    let mut cursor = 0;
    while cursor < ids.len() {
        let parent = ids[cursor];
        bytes += index[&parent].len as usize;
        if bytes > MAX_BYTES {
            return Err(Error::Invalid("owner byte limit"));
        }
        if let Some(items) = index.children.get(&parent) {
            if ids.len() + items.len() > ROWS {
                return Err(Error::Invalid("owner row limit"));
            }
            ids.extend_from_slice(items);
        }
        cursor += 1;
    }
    Ok(ids)
}

impl EntryReader {
    pub fn load_owner(&mut self, lease: CharacterLease) -> Result<Vec<StoredAggregate>, Error> {
        let shared = self.index.upgrade().ok_or(Error::Poisoned)?;
        load_owner(&shared, None, lease)
    }
}

pub(crate) fn load_owner(
    shared: &RwLock<Index>,
    writer: Option<&Arc<std::fs::File>>,
    lease: CharacterLease,
) -> Result<Vec<StoredAggregate>, Error> {
    let pinned = {
        let index = shared.read().map_err(|_| Error::Poisoned)?;
        let active = writer.or(index.reader.as_ref()).ok_or(Error::Poisoned)?;
        owner_ids(&index, lease)?
            .into_iter()
            .map(|id| {
                let (file, row) = index
                    .locate(active, id)
                    .ok_or(Error::Corrupt("missing child"))?;
                Ok((id, file.clone(), row))
            })
            .collect::<Result<Vec<_>, Error>>()?
    };
    pinned
        .into_iter()
        .map(|(id, file, row)| read_row(&file, id, row))
        .collect()
}
