//! One atomic rename publishes the header, immutable checkpoint prefix
//! and empty append region as a unit. Never truncate the active generation.
use crate::projection::Projection;
use crate::{
    frame::take,
    index::Rows,
    store::{Error, INDEX_LIMIT, Journal, PAYLOAD, Row, Seed, read_row},
};
use bace_persistence::{CharacterLease, OwnershipState, StoredAggregate};
use bace_types::ObjectGuid;
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};
pub(crate) const ACTIVE: &str = "current.journal";
const NEXT: &str = "next.journal";

const MAGIC: &[u8; 8] = b"BACECP01";
const ROLLING: &[u8; 8] = b"BACECP02";
const GAME: &[u8; 8] = b"BACECP05";
const DATABASE: &[u8; 8] = b"BACECP04";
const PLAYERS: &[u8; 8] = b"BACECP03";
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Format {
    Synchronous,
    Rolling,
    Players,
    Database,
    Game,
}
impl Format {
    fn sessions(self) -> bool {
        matches!(self, Self::Players | Self::Database | Self::Game)
    }
}
const HEAD_LEN: usize = 100;
const META: usize = 33;
pub(crate) enum Extra {
    Catalog(crate::catalog::History),
    Game(crate::game::Frozen),
}
pub(crate) struct State {
    pub game: Option<crate::game::Tables>,
    pub catalog: Option<crate::catalog::Catalog>,
    pub file: File,
    pub index: Rows,
    pub format: Format,
    pub used_projection: bool,
    pub cache_bytes: u64,
    pub players: Option<crate::sessions::Registry>,
    pub generation: u64,
    pub sequence: u64,
    pub base: u64,
}
pub(crate) fn lock(path: &Path, create: bool) -> Result<(PathBuf, File), Error> {
    if create {
        fs::create_dir(path)?
    }
    let path = path.canonicalize()?;
    let lock = File::options()
        .read(true)
        .write(true)
        .create_new(create)
        .open(path.join("LOCK"))?;
    lock.try_lock().map_err(std::io::Error::from)?;
    Ok((path, lock))
}
pub(crate) fn sync_dir(dir: &Path) -> Result<(), Error> {
    #[cfg(unix)]
    File::open(dir)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = dir; // No power-loss durability claim on unverified platforms.
    Ok(())
}

pub(crate) fn write_generation(
    format: Format,
    dir: &Path,
    generation: u64,
    sequence: u64,
    history: Option<Extra>,
    seeds: impl Iterator<Item = Result<(Seed, u32), Error>>,
) -> Result<State, Error> {
    let path = dir.join(NEXT);
    // Under the exclusive lock only an interrupted compaction can leave NEXT.
    if path.try_exists()? {
        fs::remove_file(&path)?;
    }
    let mut options = File::options();
    options.read(true).write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut temp = options.open(path)?;
    temp.seek(SeekFrom::Start(HEAD_LEN as u64))?;
    let mut hash = Sha256::new();
    let mut count = 0u32;
    let mut size = HEAD_LEN as u64;
    {
        let mut out = BufWriter::with_capacity(256 << 10, &mut temp);
        let mut header = Vec::with_capacity(META);
        for seed in seeds {
            let (seed, total_logins) = seed?;
            let Seed {
                aggregate,
                guid,
                lease,
            } = seed;
            if count as usize >= INDEX_LIMIT || !(52..=PAYLOAD).contains(&aggregate.bytes.len()) {
                return Err(Error::Invalid("seed bounds"));
            }
            let (tag, epoch) = match lease {
                None => (0, 0),
                Some(l) if l.character_id == aggregate.object_id && l.epoch >= 0 => (
                    match l.state {
                        OwnershipState::Offline => 1,
                        OwnershipState::Online => 2,
                        OwnershipState::Loading if format.sessions() => 3,
                        OwnershipState::LoggingOut if format.sessions() => 4,
                        _ => return Err(Error::Invalid("transitional lease")),
                    },
                    l.epoch,
                ),
                _ => return Err(Error::Invalid("seed lease")),
            };
            header.clear();
            header.extend(aggregate.object_id.to_le_bytes());
            header.extend(aggregate.persisted_version.to_le_bytes());
            header.extend(guid.0.to_le_bytes());
            header.push(tag);
            header.extend(epoch.to_le_bytes());
            if format.sessions() {
                header.extend(total_logins.to_le_bytes());
            }
            header.extend((aggregate.bytes.len() as u32).to_le_bytes());
            for part in [&header, &aggregate.bytes] {
                out.write_all(part)?;
                hash.update(part);
                size += part.len() as u64;
            }
            count += 1;
        }
        if let Some(Extra::Game(frozen)) = history {
            size += frozen.write(&mut out, &mut hash)?;
        } else if let Some(Extra::Catalog(history)) = history {
            for page in history.iter() {
                out.write_all(page)?;
                hash.update(page.as_slice());
                size += page.len() as u64;
            }
        }
        out.flush()?;
    }
    if count == 0 && !format.sessions() {
        return Err(Error::Invalid("empty seed"));
    }
    let mut head = Vec::with_capacity(HEAD_LEN);
    head.extend(match format {
        Format::Synchronous => MAGIC,
        Format::Rolling => ROLLING,
        Format::Players => PLAYERS,
        Format::Game => GAME,
        Format::Database => DATABASE,
    });
    head.extend(generation.to_le_bytes());
    head.extend(sequence.to_le_bytes());
    head.extend(size.to_le_bytes());
    head.extend(count.to_le_bytes());
    head.extend(hash.finalize());
    head.extend(Sha256::digest(&head));
    temp.rewind()?;
    temp.write_all(&head)?;
    temp.sync_all()?;
    scan(temp, dir, Scan::Verify)
}

pub(crate) fn publish(dir: &Path) -> Result<(), Error> {
    fs::rename(dir.join(NEXT), dir.join(ACTIVE)).map_err(Error::Uncertain)?;
    sync_dir(dir)
}

pub(crate) fn create(
    format: Format,
    dir: &Path,
    seeds: impl IntoIterator<Item = Seed>,
) -> Result<State, Error> {
    let state = write_generation(
        format,
        dir,
        1,
        0,
        None,
        seeds.into_iter().map(|s| Ok((s, 0))),
    )?;
    publish(dir)?;
    if let Some(parent) = dir.parent() {
        sync_dir(parent)?
    }
    Ok(state)
}

pub(crate) fn open(dir: &Path) -> Result<State, Error> {
    let file = || {
        File::options()
            .read(true)
            .write(true)
            .open(dir.join(ACTIVE))
    };
    let state = match scan(file()?, dir, Scan::Open) {
        // A damaged cache may only cost one more scan. Never use it as
        // evidence that the authoritative checkpoint itself is corrupt.
        Err(Error::Corrupt(_)) if dir.join(crate::projection::CACHE).is_file() => {
            scan(file()?, dir, Scan::Decode)?
        }
        other => other?,
    };
    sync_dir(dir)?;
    let stale = dir.join(NEXT);
    if stale.try_exists()? {
        fs::remove_file(stale)?;
    }
    Ok(state)
}

enum Scan {
    Open,
    Verify,
    Decode,
}

fn scan(mut file: File, dir: &Path, mode: Scan) -> Result<State, Error> {
    file.rewind()?;
    let mut head = [0; HEAD_LEN];
    file.read_exact(&mut head)?;
    if head[68..] != Sha256::digest(&head[..68])[..] {
        return Err(Error::Corrupt("head checksum"));
    }
    let mut src = head.as_slice();
    let format = match &take::<8>(&mut src)? {
        MAGIC => Format::Synchronous,
        ROLLING => Format::Rolling,
        PLAYERS => Format::Players,
        GAME => Format::Game,
        DATABASE => Format::Database,
        _ => return Err(Error::Corrupt("checkpoint format")),
    };
    let generation = u64::from_le_bytes(take(&mut src)?);
    let sequence = u64::from_le_bytes(take(&mut src)?);
    let base = u64::from_le_bytes(take(&mut src)?);
    let count = u32::from_le_bytes(take(&mut src)?) as usize;
    let meta = if format.sessions() { META + 4 } else { META };
    let expected = take::<32>(&mut src)?;
    if generation == 0
        || (format == Format::Game && count != 0)
        || count > INDEX_LIMIT
        || (count == 0 && !format.sessions())
        || base < HEAD_LEN as u64
        || base
            > HEAD_LEN as u64
                + (count as u64) * (meta + PAYLOAD) as u64
                + if format == Format::Game {
                    crate::game::TABLE_LIMIT as u64
                } else if format == Format::Database {
                    crate::catalog::LIMIT as u64
                } else {
                    0
                }
    {
        return Err(Error::Corrupt("checkpoint bounds"));
    }
    let len = file.metadata()?.len();
    if len < base || (format != Format::Synchronous && len != base) {
        return Err(Error::Corrupt("short checkpoint"));
    }
    let mut projection = match (format, mode) {
        (Format::Players, Scan::Verify) if count >= 64 => Projection::build(&head[68..]),
        (Format::Players, Scan::Open) if count >= 64 => Projection::open(dir, &head[68..], count),
        _ => Projection::Decode,
    };
    let mut reader = BufReader::with_capacity(256 << 10, (&file).take(base - HEAD_LEN as u64));
    let mut hash = Sha256::new();
    let capacity = count.min(16_384);
    let mut index = Rows::with_capacity(capacity);
    let mut guids = HashSet::with_capacity(capacity);
    let mut slots = HashSet::with_capacity(capacity / 2);
    let mut owners = Vec::new();
    let mut names = std::collections::HashMap::with_capacity(capacity / 4);
    let mut offset = HEAD_LEN as u64;
    let mut bytes = Vec::new();
    for _ in 0..count {
        let mut header = [0; META + 4];
        reader.read_exact(&mut header[..meta])?;
        hash.update(&header[..meta]);
        let mut fields = &header[..meta];
        let id = u32::from_le_bytes(take(&mut fields)?);
        let version = i64::from_le_bytes(take(&mut fields)?);
        let guid = ObjectGuid(u64::from_le_bytes(take(&mut fields)?));
        let [tag] = take(&mut fields)?;
        let epoch = i64::from_le_bytes(take(&mut fields)?);
        let total_logins = if format.sessions() {
            let value = u32::from_le_bytes(take(&mut fields)?);
            if value > i32::MAX as u32
                || (matches!(tag, 2 | 4) && value == 0)
                || (tag == 0 && value != 0)
            {
                return Err(Error::Corrupt("V3 login count"));
            }
            value
        } else {
            0
        };
        let len = u32::from_le_bytes(take(&mut fields)?);
        if id == 0
            || version < 1
            || !guid.is_durable()
            || !guids.insert(guid)
            || !(52..=PAYLOAD).contains(&(len as usize))
            || epoch < 0
        {
            return Err(Error::Corrupt("checkpoint row"));
        }
        bytes.resize(len as usize, 0);
        reader.read_exact(&mut bytes)?;
        hash.update(&bytes);
        let (lease, parent) = match tag {
            0 if epoch == 0 => {
                let placement = projection.item(id, &bytes)?;
                if !slots.insert(placement) {
                    return Err(Error::Corrupt("occupied item slot"));
                }
                (None, placement.0)
            }
            1..=4 if tag <= 2 || format.sessions() => {
                let (key, account) = projection.player(id, &bytes)?;
                if format == Format::Database {
                    owners.push((id, account.ok_or(Error::Corrupt("missing account"))?));
                }
                if names.insert(key, id).is_some() {
                    return Err(Error::Corrupt("duplicate player name"));
                }
                (
                    Some(CharacterLease {
                        character_id: id,
                        epoch,
                        state: match tag {
                            1 => OwnershipState::Offline,
                            2 => OwnershipState::Online,
                            3 => OwnershipState::Loading,
                            _ => OwnershipState::LoggingOut,
                        },
                    }),
                    0,
                )
            }
            _ => return Err(Error::Corrupt("checkpoint lease")),
        };
        offset += meta as u64;
        let mut digest = [0; 32];
        digest.copy_from_slice(&bytes[20..52]);
        if index
            .insert(
                id,
                Row {
                    version,
                    total_logins,
                    guid,
                    offset,
                    len,
                    digest,
                    lease,
                    parent,
                },
            )
            .is_some()
        {
            return Err(Error::Corrupt("duplicate alias"));
        }
        offset += len as u64;
    }
    let game = if format == Format::Game {
        let result = crate::game::Tables::read(&mut reader, base - offset, &mut hash)?;
        offset = base;
        Some(result)
    } else {
        None
    };
    let mut history = Vec::new();
    if format == Format::Database {
        let remaining = base
            .checked_sub(offset)
            .filter(|n| *n <= crate::catalog::LIMIT as u64)
            .ok_or(Error::Corrupt("catalog length"))?;
        history.resize(remaining as usize, 0);
        reader.read_exact(&mut history)?;
        hash.update(&history);
        offset += remaining;
    }
    if offset != base || hash.finalize()[..] != expected {
        return Err(Error::Corrupt("checkpoint digest or length"));
    }
    for row in index.values() {
        let mut parent = row.parent;
        for _ in 1..64 {
            if parent == 0 {
                break;
            }
            parent = index
                .get(&parent)
                .ok_or(Error::Corrupt("missing ancestor"))?
                .parent;
        }
        if parent != 0 {
            return Err(Error::Corrupt("ancestry limit or cycle"));
        }
    }
    // The accelerator is optional. Its write can fail without preventing
    // publication of the fully verified, self-contained checkpoint.
    let used_projection = matches!(projection, Projection::Read { .. });
    let cache_bytes = projection.save(dir).unwrap_or(0);
    let catalog = if format == Format::Database {
        let catalog = crate::catalog::Catalog::recover(&history, &index, &names)?;
        for (id, account) in owners {
            if catalog
                .players
                .get(&id)
                .is_none_or(|p| p.account_id != account)
            {
                return Err(Error::Corrupt("checkpoint account mismatch"));
            }
        }
        Some(catalog)
    } else {
        None
    };
    Ok(State {
        game,
        catalog,
        cache_bytes,
        used_projection,
        format,
        players: (format.sessions()).then_some(crate::sessions::Registry { guids, names }),
        file,
        index,
        generation,
        sequence,
        base,
    })
}
pub(crate) fn compact(store: &mut Journal) -> Result<(), Error> {
    let generation = store
        .generation
        .checked_add(1)
        .ok_or(Error::Invalid("generation exhaustion"))?;
    let dir = &store.directory;
    let index = store.index.read().map_err(|_| Error::Poisoned)?;
    let rows = index.active.iter().map(|(&id, &row)| {
        let aggregate: StoredAggregate = read_row(&store.file, id, row)?;
        Ok((
            Seed {
                aggregate,
                guid: row.guid,
                lease: row.lease,
            },
            row.total_logins,
        ))
    });
    let next = write_generation(
        Format::Synchronous,
        dir,
        generation,
        store.sequence,
        None,
        rows,
    )?;
    #[cfg(test)]
    crate::tests::checkpoint_fault(store.fault, false)?;
    store.poisoned = true;
    publish(dir)?;
    #[cfg(test)]
    crate::tests::checkpoint_fault(store.fault, true)?;
    drop(index);
    store.file = next.file.into();
    store.index.write().map_err(|_| Error::Poisoned)?.active = next.index;
    store.base = next.base;
    store.end = next.base;
    store.generation = generation;
    store.stats.checkpoints += 1;
    store.stats.bytes_written += next.base;
    store.stats.syncs += 1 + u64::from(cfg!(unix));
    store.poisoned = false;
    Ok(())
}
