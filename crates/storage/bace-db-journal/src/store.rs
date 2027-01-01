pub(crate) use crate::index::Index;
use crate::{checkpoint, frame, rolling, validation};
use bace_persistence::{CharacterLease, OwnedSaveBatch, SaveAck, StoredAggregate};
use bace_types::ObjectGuid;
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{self, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{Arc, RwLock},
};

pub(crate) const PAYLOAD: usize = 2 * 1024 * 1024 + 52;
pub(crate) const MAX_BYTES: usize = 64 * 1024 * 1024;
pub(crate) const ROWS: usize = 1024;
pub(crate) const INDEX_LIMIT: usize = 1_000_000;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("journal I/O: {0}")]
    Io(#[from] io::Error),
    #[error("cannot confirm publication, reopen and reconcile: {0}")]
    Uncertain(io::Error),
    #[error("journal requires recovery")]
    Poisoned,
    #[error("invalid journal: {0}")]
    Corrupt(&'static str),
    #[error("invalid request: {0}")]
    Invalid(&'static str),
    #[error("ownership or revision conflict on object {0}")]
    Conflict(u32),
    #[error("ownership conflict")]
    OwnershipConflict,
    #[error("operation ID mismatch")]
    OperationMismatch,
    #[error("character slots full")]
    CharacterSlotsFull,
    #[error("character name in use")]
    NameConflict,
    #[error("journal capacity exhausted")]
    Full,
}

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub owners: usize,
    pub checkpoint_bytes: u64,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            owners: 16,
            checkpoint_bytes: 64 << 20,
        }
    }
}
impl Limits {
    pub(crate) fn check(self) -> Result<(), Error> {
        if !(1..=64).contains(&self.owners) || !(1..=1 << 30).contains(&self.checkpoint_bytes) {
            return Err(Error::Invalid("limits"));
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct Seed {
    pub aggregate: StoredAggregate,
    pub guid: ObjectGuid,
    /// Present only for a character. Immutable until a new experiment is created.
    pub lease: Option<CharacterLease>,
}
#[derive(Default, Debug, Clone, Copy)]
pub struct Stats {
    pub commits: u64,
    pub syncs: u64,
    /// Foreground append time only, excluding recovery and checkpoint I/O.
    pub tail_write_time: std::time::Duration,
    pub tail_sync_time: std::time::Duration,
    pub tail_publish_time: std::time::Duration,
    /// Phase maxima since open. These may come from different appends.
    pub longest_tail_write: std::time::Duration,
    pub longest_tail_sync: std::time::Duration,
    pub longest_tail_publish: std::time::Duration,
    pub tail_syncs: u64,
    pub tail_bytes: u64,
    pub bytes_written: u64,
    pub checkpoints: u64,
    pub longest_checkpoint: std::time::Duration,
    pub replayed: u64,
    pub recovered_tail_bytes: u64,
    /// The exact verified checkpoint had a usable, checksummed metadata cache.
    pub used_projection: bool,
}
#[derive(Clone, Copy)]
pub(crate) struct Row {
    pub guid: ObjectGuid,
    pub lease: Option<CharacterLease>,
    pub parent: u32,
    pub version: i64,
    pub total_logins: u32,
    pub offset: u64,
    pub len: u32,
    pub digest: [u8; 32],
}

pub struct Journal {
    pub(crate) directory: PathBuf,
    pub(crate) lock: File,
    pub(crate) file: Arc<File>,
    pub(crate) index: Arc<RwLock<Index>>,
    pub(crate) generation: u64,
    pub(crate) sequence: u64,
    #[cfg(test)]
    pub(crate) gate: Option<std::sync::mpsc::Receiver<()>>,
    #[cfg(test)]
    pub(crate) sync_gate: Option<(std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>)>,
    pub(crate) base: u64,
    pub(crate) end: u64,
    pub(crate) limits: Limits,
    pub(crate) stats: Stats,
    pub(crate) poisoned: bool,
    pub(crate) rolling: Option<rolling::Maintenance>,
    pub(crate) reader_taken: bool,
    pub(crate) buffer: Vec<u8>,
    pub(crate) reserved: bool,
    #[cfg(test)]
    pub(crate) fault: Option<crate::tests::Fault>,
}

// The typed decoder checks the complete envelope. Avoid hashing it
// twice on the write path while still pinning the indexed digest.
pub(crate) fn read_for_decode(file: &File, row: Row) -> Result<Vec<u8>, Error> {
    let mut bytes = vec![0; row.len as usize];
    #[cfg(unix)]
    std::os::unix::fs::FileExt::read_exact_at(file, &mut bytes, row.offset)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileExt;
        let mut done = 0;
        while done < bytes.len() {
            let n = file.seek_read(&mut bytes[done..], row.offset + done as u64)?;
            if n == 0 {
                return Err(Error::Corrupt("short indexed record"));
            }
            done += n;
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        use std::io::Read;
        let mut cursor = file;
        cursor.seek(SeekFrom::Start(row.offset))?;
        cursor.read_exact(&mut bytes)?;
    }
    if bytes.get(20..52) != Some(row.digest.as_slice()) {
        return Err(Error::Corrupt("indexed digest"));
    }
    Ok(bytes)
}
pub(crate) fn read_row(file: &File, id: u32, row: Row) -> Result<StoredAggregate, Error> {
    let bytes = read_for_decode(file, row)?;
    if bace_storage_codec::inspect(
        &bytes,
        bace_storage_codec::CodecLimits {
            max_payload_bytes: PAYLOAD - 52,
        },
    )
    .is_err()
    {
        return Err(Error::Corrupt("indexed payload"));
    }
    Ok(StoredAggregate {
        object_id: id,
        persisted_version: row.version,
        bytes,
    })
}

/// Take an already deadline-ordered prefix. Never bypass the oldest
/// conflicting or oversized owner to backfill a group with younger work.
pub fn group_prefix(queued: &[OwnedSaveBatch], limit: usize) -> Result<usize, Error> {
    if !(1..=64).contains(&limit) {
        return Err(Error::Invalid("group limit"));
    }
    let mut ids = HashSet::new();
    let mut bytes = 0usize;
    let mut rows = 0;
    for (i, b) in queued.iter().take(limit).enumerate() {
        if b.snapshots.len() > ROWS
            || b.participants.len() > ROWS
            || b.item_identities.len() > ROWS
            || b.leases.len() > ROWS
        {
            return if i == 0 {
                Err(Error::Invalid("owner bounds"))
            } else {
                Ok(i)
            };
        }
        rows += b.snapshots.len();
        for s in &b.snapshots {
            bytes = bytes.saturating_add(s.bytes.len())
        }
        if bytes > MAX_BYTES || rows > ROWS || b.participants.iter().any(|id| ids.contains(id)) {
            return if i == 0 {
                Err(Error::Invalid("group size"))
            } else {
                Ok(i)
            };
        }
        ids.extend(b.participants.iter().copied());
    }
    Ok(queued.len().min(limit))
}

impl Journal {
    pub fn create(
        directory: &Path,
        seed: impl IntoIterator<Item = Seed>,
        limits: Limits,
    ) -> Result<Self, Error> {
        limits.check()?;
        let (directory, lock) = checkpoint::lock(directory, true)?;
        let state = checkpoint::create(checkpoint::Format::Synchronous, &directory, seed)?;
        Ok(Self::from_state(directory, lock, limits, state))
    }
    pub fn open(directory: &Path, limits: Limits) -> Result<Self, Error> {
        Self::open_mode(directory, limits, false)
    }
    pub(crate) fn open_mode(directory: &Path, limits: Limits, game: bool) -> Result<Self, Error> {
        limits.check()?;
        let (directory, lock) = checkpoint::lock(directory, false)?;
        let state = checkpoint::open(&directory)?;
        if game != (state.format == checkpoint::Format::Game) {
            return Err(Error::Invalid("wrong journal format for this owner"));
        }
        let rolling = state.format != checkpoint::Format::Synchronous;
        let mut store = Self::from_state(directory, lock, limits, state);
        if rolling {
            rolling::attach(&mut store)?;
        } else {
            frame::recover(&mut store, true)?;
        }
        Ok(store)
    }
    pub(crate) fn from_state(
        directory: PathBuf,
        lock: File,
        limits: Limits,
        state: checkpoint::State,
    ) -> Self {
        let mut children = HashMap::<u32, Vec<u32>>::new();
        for (&id, row) in &state.index {
            if row.parent != 0 {
                children.entry(row.parent).or_default().push(id);
            }
        }
        for ids in children.values_mut() {
            ids.sort_unstable();
        }
        Self {
            reserved: matches!(
                state.format,
                checkpoint::Format::Database | checkpoint::Format::Game
            ),
            reader_taken: false,
            rolling: None,
            directory,
            lock,
            file: Arc::new(state.file),
            index: Arc::new(RwLock::new(Index {
                active: state.index,
                game: state.game,
                catalog: state.catalog,
                children,
                players: state.players,
                ..Index::default()
            })),
            generation: state.generation,
            sequence: state.sequence,
            #[cfg(test)]
            gate: None,
            #[cfg(test)]
            sync_gate: None,
            base: state.base,
            end: state.base,
            limits,
            stats: Stats {
                used_projection: state.used_projection,
                ..Stats::default()
            },
            poisoned: false,
            buffer: Vec::new(),
            #[cfg(test)]
            fault: None,
        }
    }
    pub fn stats(&self) -> Stats {
        self.stats
    }
    /// Lower bound, excludes the hash table's control bytes and allocator overhead.
    pub fn index_capacity_bytes(&self) -> usize {
        let index = self.index.read().unwrap_or_else(|e| e.into_inner());
        index.capacity() * std::mem::size_of::<(u32, Row)>()
            + index.children.capacity() * std::mem::size_of::<(u32, Vec<u32>)>()
            + index.players.as_ref().map_or(0, |p| {
                p.guids.capacity() * std::mem::size_of::<ObjectGuid>()
                    + p.names.capacity() * std::mem::size_of::<(String, u32)>()
                    + p.names.keys().map(String::capacity).sum::<usize>()
            })
            + index
                .children
                .values()
                .map(|v| v.capacity() * 4)
                .sum::<usize>()
    }
    pub fn needs_checkpoint(&self) -> bool {
        self.end - self.base >= self.limits.checkpoint_bytes
    }
    pub(crate) fn healthy(&self) -> Result<(), Error> {
        if self.poisoned {
            Err(Error::Poisoned)
        } else {
            Ok(())
        }
    }
    pub fn load(&mut self, id: u32) -> Result<Option<StoredAggregate>, Error> {
        self.healthy()?;
        let pinned = self
            .index
            .read()
            .map_err(|_| Error::Poisoned)?
            .locate(&self.file, id)
            .map(|(file, row)| (file.clone(), row));
        pinned
            .map(|(file, row)| read_row(&file, id, row))
            .transpose()
    }
    /// Read a fixed ownership tree in parent-first order, with no global scan.
    /// The caller still owns login fencing and gameplay admission.
    pub fn load_owner(&mut self, lease: CharacterLease) -> Result<Vec<StoredAggregate>, Error> {
        self.healthy()?;
        crate::reader::load_owner(&self.index, Some(&self.file), lease)
    }
    pub fn checkpoint(&mut self) -> Result<(), Error> {
        self.healthy()?;
        if self.rolling.is_some() {
            self.finish_checkpoint()?;
            if self.end > self.base {
                rolling::start(self)?;
                self.finish_checkpoint()?;
            }
            return Ok(());
        }
        checkpoint::compact(self)
    }
    pub fn resolve_owned_batch(
        &mut self,
        b: &OwnedSaveBatch,
    ) -> Result<Option<Vec<SaveAck>>, Error> {
        self.healthy()?;
        validation::guards(&*self.index.read().map_err(|_| Error::Poisoned)?, b)?;
        let mut committed = None;
        let mut acks = Vec::new();
        for s in &b.snapshots {
            let row = self.index.read().map_err(|_| Error::Poisoned)?[&s.object_id];
            let wrote = if row.version == s.expected_version {
                false
            } else if row.version == s.expected_version + 1
                && self
                    .load(s.object_id)?
                    .ok_or(Error::Conflict(s.object_id))?
                    .bytes
                    == s.bytes
            {
                true
            } else {
                return Err(Error::Conflict(s.object_id));
            };
            if committed.replace(wrote).is_some_and(|prior| prior != wrote) {
                return Err(Error::Conflict(s.object_id));
            }
            if wrote {
                // Reconciliation must never manufacture a later mutation
                // acknowledgment from an older, byte-identical request.
                let revision = if row.lease.is_some() {
                    bace_storage_codec::PlayerSaveV6::decode(&s.bytes)
                        .map_err(|_| Error::Corrupt("resolution player"))?
                        .player
                        .entity
                        .mutation_revision
                } else {
                    bace_storage_codec::ItemSaveV5::decode(&s.bytes)
                        .map_err(|_| Error::Corrupt("resolution item"))?
                        .entity
                        .mutation_revision
                };
                if revision != s.mutation_revision {
                    return Err(Error::Conflict(s.object_id));
                }
                acks.push(validation::ack(s))
            }
        }
        acks.sort_unstable_by_key(|a| a.object_id);
        Ok(committed.unwrap_or(false).then_some(acks))
    }

    /// Results follow input order. An outer error never releases acknowledgments.
    pub fn commit_group(
        &mut self,
        group: &[OwnedSaveBatch],
    ) -> Result<Vec<Result<Vec<SaveAck>, Error>>, Error> {
        let result = self.try_commit(group);
        self.invalidate_if_poisoned();
        result
    }

    pub(crate) fn invalidate_if_poisoned(&self) {
        if self.poisoned
            && let Ok(mut index) = self.index.write()
        {
            index.reader = None;
        }
    }

    fn try_commit(
        &mut self,
        group: &[OwnedSaveBatch],
    ) -> Result<Vec<Result<Vec<SaveAck>, Error>>, Error> {
        self.healthy()?;
        if self.rolling.is_some() {
            rolling::maintain(self)?;
        } else if self.needs_checkpoint() {
            return Err(Error::Full);
        }
        if group.is_empty() || group_prefix(group, self.limits.owners)? != group.len() {
            return Err(Error::Invalid("not an independent bounded group"));
        }
        let mut results = Vec::with_capacity(group.len());
        let mut accepted = Vec::new();
        let index = self.index.read().map_err(|_| Error::Poisoned)?;
        for b in group {
            match validation::validate(&self.file, &index, b) {
                Ok(acks) => {
                    accepted.extend(&b.snapshots);
                    results.push(Ok(acks))
                }
                Err(e @ (Error::Conflict(_) | Error::Invalid(_))) => results.push(Err(e)),
                Err(e) => return Err(e),
            }
        }
        drop(index);
        if accepted.is_empty() {
            return Ok(results);
        }
        let seq = self
            .sequence
            .checked_add(1)
            .ok_or(Error::Invalid("sequence exhaustion"))?;
        frame::encode(&mut self.buffer, seq, &accepted);
        self.append_frame(seq, None)?;
        Ok(results)
    }

    // Linux fdatasync covers data and retrieval metadata, including size.
    // Checkpoint files, standby creation and directory publication still
    // use sync_all. Other platforms retain their original barrier.
    pub(crate) fn sync_tail(&self) -> io::Result<()> {
        if cfg!(target_os = "linux") && self.reserved {
            self.file.sync_data()
        } else {
            self.file.sync_all()
        }
    }

    pub(crate) fn append_frame(
        &mut self,
        seq: u64,
        creation: Option<crate::creation::Creation>,
    ) -> Result<(), Error> {
        self.append_frame_with_window(seq, creation, None)
    }

    pub(crate) fn append_frame_with_window(
        &mut self,
        seq: u64,
        creation: Option<crate::creation::Creation>,
        window: Option<Arc<std::sync::atomic::AtomicBool>>,
    ) -> Result<(), Error> {
        debug_assert_eq!(self.sequence.checked_add(1), Some(seq));
        if self.reserved {
            self.buffer.extend(crate::reserve::MARK);
        }
        self.append_frames(&[self.buffer.len()], creation, window)
    }

    pub(crate) fn append_frames(
        &mut self,
        ends: &[usize],
        creation: Option<crate::creation::Creation>,
        window: Option<Arc<std::sync::atomic::AtomicBool>>,
    ) -> Result<(), Error> {
        let last = self
            .sequence
            .checked_add(ends.len() as u64)
            .ok_or(Error::Invalid("sequence exhaustion"))?;
        let start = std::time::Instant::now();
        let mut writer = &*self.file;
        writer.seek(SeekFrom::Start(self.end))?;
        self.poisoned = true;
        #[cfg(test)]
        crate::tests::before_write(self.fault, &mut writer, &self.buffer)?;
        writer.write_all(&self.buffer).map_err(Error::Uncertain)?;
        // Close admission before taking the publication lock, including
        // on an uncertain outcome. Hold no index lock during disk I/O.
        let written = std::time::Instant::now();
        {
            let _guard = window.map(SyncWindow::open);
            #[cfg(test)]
            crate::tests::sync_failure(self.fault)?;
            #[cfg(test)]
            if let Some((ready, release)) = self.sync_gate.take() {
                ready.send(()).unwrap();
                release
                    .recv_timeout(std::time::Duration::from_secs(10))
                    .unwrap();
            }
            self.sync_tail().map_err(Error::Uncertain)?;
        }
        let synced = std::time::Instant::now();
        #[cfg(test)]
        crate::tests::lost_ack(self.fault)?;
        {
            let mut index = self.index.write().map_err(|_| Error::Poisoned)?;
            if let Some(creation) = creation {
                creation.publish(&mut index)?;
            } else {
                let mut start = 0;
                for (i, &end) in ends.iter().enumerate() {
                    frame::apply(
                        &mut index,
                        self.end + start as u64,
                        &self.buffer[start..end],
                        self.sequence + i as u64 + 1,
                    )?;
                    start = end;
                }
            }
        }
        self.stats.tail_write_time += written - start;
        self.stats.tail_sync_time += synced - written;
        let publish = synced.elapsed();
        self.stats.tail_publish_time += publish;
        self.stats.longest_tail_write = self.stats.longest_tail_write.max(written - start);
        self.stats.longest_tail_sync = self.stats.longest_tail_sync.max(synced - written);
        self.stats.longest_tail_publish = self.stats.longest_tail_publish.max(publish);
        self.stats.tail_syncs += 1;
        self.stats.tail_bytes += self.buffer.len() as u64;
        self.sequence = last;
        self.end += self.buffer.len() as u64;
        self.stats.commits += ends.len() as u64;
        self.stats.syncs += 1;
        self.stats.bytes_written += self.buffer.len() as u64;
        self.poisoned = false;
        Ok(())
    }
}

impl Drop for Journal {
    fn drop(&mut self) {
        self.poisoned = true;
        self.invalidate_if_poisoned();
        rolling::join_on_drop(self);
        // Explicit unlock prevents a concurrently spawned child retaining the
        // open-file-description lock until exec. Closing is the fallback.
        let _ = self.lock.unlock();
    }
}

struct SyncWindow(Arc<std::sync::atomic::AtomicBool>);

impl SyncWindow {
    fn open(flag: Arc<std::sync::atomic::AtomicBool>) -> Self {
        flag.store(true, std::sync::atomic::Ordering::Release);
        Self(flag)
    }
}
impl Drop for SyncWindow {
    fn drop(&mut self) {
        self.0.store(false, std::sync::atomic::Ordering::Release);
    }
}
