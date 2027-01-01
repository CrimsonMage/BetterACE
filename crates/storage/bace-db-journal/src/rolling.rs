//! V2 has a read-only checkpoint and two generation-numbered append files.
//! At rotation the next file already exists durably. The writer never copies
//! a suffix or waits for checkpoint I/O before acknowledging a group.
use crate::{
    Error, Journal, Limits, Seed, checkpoint, frame,
    index::{Layer, Rows},
    store::read_row,
};
use std::{
    fs::{self, File},
    io, mem,
    path::{Path, PathBuf},
    sync::Arc,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

pub(crate) enum Maintenance {
    Ready(Segment),
    Running(JoinHandle<Result<Completed, Error>>),
}

pub(crate) struct Segment {
    base: u64,
    writer: Arc<File>,
    reader: Arc<File>,
}

impl Segment {
    fn open(path: &Path, writer: File, game: bool) -> Result<Self, Error> {
        // Independent cursor even on platforms where positional reads
        // update the file pointer.
        Ok(Self {
            base: crate::reserve::base(&writer, game)?,
            writer: writer.into(),
            reader: File::open(path)?.into(),
        })
    }
}

pub(crate) struct Completed {
    generation: u64,
    bytes: u64,
    standby: Segment,
    elapsed: Duration,
}

fn tail(dir: &Path, generation: u64) -> PathBuf {
    dir.join(format!("tail-{generation}.journal"))
}

fn next(generation: u64) -> Result<u64, Error> {
    generation
        .checked_add(1)
        .ok_or(Error::Invalid("generation exhaustion"))
}

fn new_tail(path: &Path, reserve: u64) -> Result<File, Error> {
    let mut options = File::options();
    options.read(true).write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    // An interrupted reservation must never present a half-initialized
    // standby to recovery. Only the locked writer creates these files.
    let staging = path.with_extension("preparing");
    if staging.try_exists()? {
        fs::remove_file(&staging)?;
    }
    if path.try_exists()? {
        return Err(Error::Corrupt("existing standby"));
    }
    let file = options.open(&staging)?;
    crate::reserve::prepare(&file, reserve)?;
    file.sync_all()?;
    fs::rename(staging, path)?;
    Ok(file)
}

impl Journal {
    /// Create the rolling V2 experiment. Open recognizes both V1 and V2.
    pub fn create_rolling(
        directory: &Path,
        seed: impl IntoIterator<Item = Seed>,
        limits: Limits,
    ) -> Result<Self, Error> {
        Self::create_segmented(directory, seed, limits, checkpoint::Format::Rolling)
    }

    pub(crate) fn create_segmented(
        directory: &Path,
        seed: impl IntoIterator<Item = Seed>,
        limits: Limits,
        format: checkpoint::Format,
    ) -> Result<Self, Error> {
        limits.check()?;
        let (directory, lock) = checkpoint::lock(directory, true)?;
        let reserve = crate::reserve::size(format, limits);
        new_tail(&tail(&directory, 1), reserve)?;
        new_tail(&tail(&directory, 2), reserve)?;
        let state = checkpoint::create(format, &directory, seed)?;
        let mut store = Self::from_state(directory, lock, limits, state);
        attach(&mut store)?;
        Ok(store)
    }

    /// Poll from the writer when idle to surface a background failure.
    /// Returns true while the checkpoint is still running.
    pub fn poll_checkpoint(&mut self) -> Result<bool, Error> {
        self.healthy()?;
        if let Some(Maintenance::Running(worker)) = &self.rolling {
            if !worker.is_finished() {
                return Ok(true);
            }
            self.finish_checkpoint()?;
        }
        Ok(false)
    }

    /// Explicit blocking drain for shutdown or after backpressure.
    pub fn finish_checkpoint(&mut self) -> Result<(), Error> {
        let result = self.join_checkpoint();
        self.invalidate_if_poisoned();
        result
    }

    fn join_checkpoint(&mut self) -> Result<(), Error> {
        self.healthy()?;
        if !matches!(self.rolling, Some(Maintenance::Running(_))) {
            return Ok(());
        }
        self.poisoned = true;
        let Some(Maintenance::Running(worker)) = self.rolling.take() else {
            return Err(Error::Corrupt("checkpoint state"));
        };
        let Completed {
            generation,
            bytes,
            standby,
            elapsed,
        } = worker
            .join()
            .map_err(|_| Error::Io(io::Error::other("checkpoint worker panicked")))??;
        self.stats.checkpoints += 1;
        self.stats.syncs += 2 + 2 * u64::from(cfg!(unix));
        self.stats.bytes_written += bytes;
        self.stats.longest_checkpoint = self.stats.longest_checkpoint.max(elapsed);
        self.generation = generation;
        self.rolling = Some(Maintenance::Ready(standby));
        self.poisoned = false;
        Ok(())
    }
}

pub(crate) fn join_on_drop(store: &mut Journal) {
    if let Some(Maintenance::Running(worker)) = store.rolling.take() {
        // Never release the writer lock while a worker could still publish.
        let _ = worker.join();
    }
}

pub(crate) fn attach(store: &mut Journal) -> Result<(), Error> {
    let dir = &store.directory;
    let generation = store.generation;
    let open = |path: &Path| File::options().read(true).write(true).open(path);
    // A published checkpoint always requires this file. Never silently
    // recreate it, even if no later segment appears to contain a group.
    let current = tail(dir, generation);
    let game = store
        .index
        .read()
        .map_err(|_| Error::Poisoned)?
        .game
        .is_some();
    let active = Segment::open(&current, open(&current)?, game)?;
    let path = tail(dir, next(generation)?);
    let standby = if path.try_exists()? {
        open(&path)?
    } else {
        new_tail(
            &path,
            if game {
                crate::reserve::size(checkpoint::Format::Game, store.limits)
            } else if store.reserved {
                crate::reserve::size(checkpoint::Format::Database, store.limits)
            } else {
                0
            },
        )?
    };
    let standby = Segment::open(&path, standby, game)?;
    let stale = tail(dir, generation - 1);
    if stale.try_exists()? {
        fs::remove_file(stale)?;
    }
    checkpoint::sync_dir(dir)?;
    {
        let mut index = store.index.write().map_err(|_| Error::Poisoned)?;
        index.reader = Some(active.reader);
        index.base = Some(Layer {
            rows: Arc::new(mem::take(&mut index.active)),
            file: mem::replace(&mut store.file, active.writer),
        });
    }
    store.base = active.base;
    store.end = active.base;
    let interrupted =
        crate::reserve::used(&standby.writer, store.reserved, standby.base)? != standby.base;
    frame::recover(store, !interrupted)?;
    store.rolling = Some(Maintenance::Ready(standby));
    if interrupted {
        // Only the newest segment may have a torn suffix.
        if store.end == store.base {
            return Err(Error::Corrupt("incomplete sealed segment"));
        }
        rotate(store)?;
        let sequence = store.sequence;
        frame::recover(store, true)?;
        spawn(store, sequence)?;
    }
    Ok(())
}

pub(crate) fn maintain(store: &mut Journal) -> Result<(), Error> {
    let busy = store.poll_checkpoint()?;
    if store.needs_checkpoint() {
        if !busy {
            start(store)?;
        } else if store.end - store.base >= (store.limits.checkpoint_bytes * 8).min(1 << 30) {
            return Err(Error::Full);
        }
    }
    Ok(())
}

pub(crate) fn start(store: &mut Journal) -> Result<(), Error> {
    rotate(store)?;
    spawn(store, store.sequence).inspect_err(|_| store.invalidate_if_poisoned())
}

fn rotate(store: &mut Journal) -> Result<(), Error> {
    let Some(Maintenance::Ready(file)) = store.rolling.take() else {
        return Err(Error::Corrupt("missing standby"));
    };
    let mut index = store.index.write().map_err(|_| Error::Poisoned)?;
    index.reader = Some(file.reader);
    if let Some(game) = &mut index.game {
        game.rotate();
    }
    index.sealed = Some(Layer {
        rows: Arc::new(mem::take(&mut index.active)),
        file: mem::replace(&mut store.file, file.writer),
    });
    store.base = file.base;
    store.end = file.base;
    Ok(())
}

fn spawn(store: &mut Journal, sequence: u64) -> Result<(), Error> {
    store.poisoned = true;
    let dir = store.directory.clone();
    let generation = store.generation;
    let (base, sealed, format, history) = {
        let index = store.index.read().map_err(|_| Error::Poisoned)?;
        (
            index
                .base
                .as_ref()
                .ok_or(Error::Corrupt("missing base"))?
                .rows
                .clone(),
            index
                .sealed
                .as_ref()
                .ok_or(Error::Corrupt("missing tail"))?
                .rows
                .clone(),
            if index.game.is_some() {
                checkpoint::Format::Game
            } else if index.catalog.is_some() {
                checkpoint::Format::Database
            } else if index.players.is_some() {
                checkpoint::Format::Players
            } else {
                checkpoint::Format::Rolling
            },
            index
                .game
                .as_ref()
                .map(|g| checkpoint::Extra::Game(g.frozen()))
                .or_else(|| {
                    index
                        .catalog
                        .as_ref()
                        .map(|c| checkpoint::Extra::Catalog(c.history.clone()))
                }),
        )
    };
    #[cfg(test)]
    let fault = store.fault;
    #[cfg(test)]
    let gate = store.gate.take();
    let reserve = crate::reserve::size(format, store.limits);
    let shared = store.index.clone();
    let worker = thread::Builder::new()
        .name("journal-checkpoint".into())
        .spawn(move || {
            let begin = Instant::now();
            let replacement = next(generation)?;
            let state = snapshot(&dir, replacement, sequence, &base, &sealed, format, history)?;
            #[cfg(test)]
            {
                if let Some(rx) = gate {
                    rx.recv_timeout(Duration::from_secs(10))
                        .expect("checkpoint gate");
                }
                crate::tests::checkpoint_fault(fault, false)?;
            }
            checkpoint::publish(&dir)?;
            #[cfg(test)]
            crate::tests::checkpoint_fault(fault, true)?;
            // Only retire the old log after the new head is directory-synced.
            // The foreground's open file handles remain usable until handoff.
            fs::remove_file(tail(&dir, generation))?;
            let path = tail(&dir, next(replacement)?);
            let standby = Segment::open(
                &path,
                new_tail(&path, reserve)?,
                format == checkpoint::Format::Game,
            )?;
            checkpoint::sync_dir(&dir)?;
            // Active rows shadow both frozen layers. Replace the two frozen
            // layers together, preserving concurrent writes and pinned reads.
            let layer = Layer {
                file: state.file.into(),
                rows: Arc::new(state.index),
            };
            let retired = {
                let mut index = shared.write().map_err(|_| Error::Poisoned)?;
                let old = if let Some(game) = state.game {
                    Some(
                        index
                            .game
                            .as_mut()
                            .ok_or(Error::Corrupt("missing game tables"))?
                            .replace_base(game),
                    )
                } else {
                    None
                };
                (index.base.replace(layer), index.sealed.take(), old)
            };
            // Closing unlinked files and freeing large maps can stall a save.
            // Do both outside the metadata lock, before reporting completion.
            drop((retired, base, sealed, state.players));
            Ok(Completed {
                generation: replacement,
                bytes: state.base + state.cache_bytes + reserve + standby.base,
                standby,
                elapsed: begin.elapsed(),
            })
        })?;
    store.rolling = Some(Maintenance::Running(worker));
    store.poisoned = false;
    Ok(())
}

fn snapshot(
    dir: &Path,
    generation: u64,
    seq: u64,
    base: &Rows,
    sealed: &Rows,
    format: checkpoint::Format,
    history: Option<checkpoint::Extra>,
) -> Result<checkpoint::State, Error> {
    // Independent cursors on platforms without positional reads. Copy in
    // physical order within each file to keep read-ahead effective.
    let checkpoint = File::open(dir.join(checkpoint::ACTIVE))?;
    let log = File::open(tail(dir, generation - 1))?;
    let mut ids: Vec<_> = base
        .iter()
        .map(|(&id, row)| match sealed.get(&id) {
            Some(updated) if updated.offset != crate::index::INHERITED => {
                (true, updated.offset, id)
            }
            _ => (false, row.offset, id),
        })
        .collect();
    // A newly created character may exist only in the sealed tail.
    ids.extend(
        sealed
            .iter()
            .filter(|(id, _)| !base.contains_key(id))
            .map(|(&id, row)| (true, row.offset, id)),
    );
    ids.sort_unstable();
    let rows = ids.into_iter().map(|(in_log, offset, id)| {
        let file = if in_log { &log } else { &checkpoint };
        let mut row = *sealed.get(&id).unwrap_or_else(|| &base[&id]);
        row.offset = offset;
        Ok((
            Seed {
                aggregate: read_row(file, id, row)?,
                guid: row.guid,
                lease: row.lease,
            },
            row.total_logins,
        ))
    });
    checkpoint::write_generation(format, dir, generation, seq, history, rows)
}
