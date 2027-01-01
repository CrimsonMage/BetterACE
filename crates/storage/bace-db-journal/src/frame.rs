//! V1 group header protects the declared span separately from the commit
//! digest. A damaged length must never turn interior damage into a short tail.
use crate::store::{Error, Index, Journal, MAX_BYTES, PAYLOAD, ROWS};
use bace_persistence::SaveSnapshot;
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    io::{Read, Seek, SeekFrom},
};

const DATABASE: &[u8; 8] = b"BACEOP01";
const MAGIC: &[u8; 8] = b"BACEGR01";
const CREATE: &[u8; 8] = b"BACECR01";
const PLAYER: &[u8; 8] = b"BACEPL01";
const COMMIT: &[u8; 8] = b"BACEOK01";
pub(crate) const HEADER: usize = 56;
pub(crate) const FOOTER: usize = 40;
const RECORD: usize = 16;

pub(crate) fn encode(out: &mut Vec<u8>, sequence: u64, rows: &[&SaveSnapshot]) {
    out.clear();
    let size = rows.iter().map(|s| RECORD + s.bytes.len()).sum::<usize>();
    out.reserve(HEADER + size + FOOTER);
    out.extend(MAGIC);
    out.extend(sequence.to_le_bytes());
    out.extend((rows.len() as u32).to_le_bytes());
    out.extend((size as u32).to_le_bytes());
    out.extend(Sha256::digest(&out));
    for s in rows {
        out.extend(s.object_id.to_le_bytes());
        out.extend((s.expected_version + 1).to_le_bytes());
        out.extend((s.bytes.len() as u32).to_le_bytes());
        out.extend(&s.bytes);
    }
    out.extend(COMMIT);
    out.extend(Sha256::digest(&out));
}

pub(crate) fn encode_creation(
    out: &mut Vec<u8>,
    seq: u64,
    rows: &[(bace_types::ObjectIdentity, Vec<u8>)],
) {
    out.clear();
    let size = rows
        .iter()
        .map(|(_, bytes)| RECORD + bytes.len())
        .sum::<usize>();
    out.extend(CREATE);
    out.extend(seq.to_le_bytes());
    out.extend((rows.len() as u32).to_le_bytes());
    out.extend((size as u32).to_le_bytes());
    out.extend(Sha256::digest(&out));
    for (id, bytes) in rows {
        out.extend(id.guid.0.to_le_bytes());
        out.extend(id.alias.0.to_le_bytes());
        out.extend((bytes.len() as u32).to_le_bytes());
        out.extend(bytes);
    }
    out.extend(COMMIT);
    out.extend(Sha256::digest(&out));
}

pub(crate) fn push_players(
    out: &mut Vec<u8>,
    sequence: u64,
    event: u8,
    rows: &[crate::sessions::Event],
) {
    let start = out.len();
    out.extend(PLAYER);
    out.extend(sequence.to_le_bytes());
    out.extend((rows.len() as u32).to_le_bytes());
    let size: usize = rows.iter().map(|(_, _, s)| 33 + s.bytes.len()).sum();
    out.extend((size as u32).to_le_bytes());
    out.extend(Sha256::digest(&out[start..]));
    for (guid, lease, snapshot) in rows {
        out.push(event);
        out.extend(guid.0.to_le_bytes());
        out.extend(lease.epoch.to_le_bytes());
        out.extend(snapshot.object_id.to_le_bytes());
        out.extend(snapshot.persisted_version.to_le_bytes());
        out.extend((snapshot.bytes.len() as u32).to_le_bytes());
        out.extend(&snapshot.bytes);
    }
    out.extend(COMMIT);
    out.extend(Sha256::digest(&out[start..]));
}

pub(crate) fn take<const N: usize>(bytes: &mut &[u8]) -> Result<[u8; N], Error> {
    let (a, rest) = bytes
        .split_first_chunk()
        .ok_or(Error::Corrupt("short field"))?;
    *bytes = rest;
    Ok(*a)
}
pub(crate) fn database(out: &mut Vec<u8>, seq: u64, meta: &[u8], payload: &[u8]) {
    out.clear();
    out.extend(DATABASE);
    out.extend(seq.to_le_bytes());
    out.extend(1u32.to_le_bytes());
    out.extend(((meta.len() + payload.len()) as u32).to_le_bytes());
    out.extend(Sha256::digest(&out));
    out.extend(meta);
    out.extend(payload);
    out.extend(COMMIT);
    out.extend(Sha256::digest(&out));
}
fn header(bytes: &[u8], seq: u64) -> Result<(usize, usize), Error> {
    let mut src = bytes;
    let magic = &take::<8>(&mut src)?;
    if (magic != MAGIC && magic != PLAYER && magic != CREATE && magic != DATABASE)
        || u64::from_le_bytes(take(&mut src)?) != seq
    {
        return Err(Error::Corrupt("group sequence or format"));
    }
    let count = u32::from_le_bytes(take(&mut src)?) as usize;
    let size = u32::from_le_bytes(take(&mut src)?) as usize;
    if !(1..=ROWS).contains(&count)
        || (magic == PLAYER && (count > 64 || size < count * 85 || size > MAX_BYTES))
        || (magic == DATABASE && (count != 1 || !(5..=MAX_BYTES).contains(&size)))
        || (magic != DATABASE && size < count * (RECORD + 52))
        || size > MAX_BYTES + count * RECORD
        || take::<32>(&mut src)? != <[u8; 32]>::from(Sha256::digest(&bytes[..24]))
    {
        return Err(Error::Corrupt("group header"));
    }
    Ok((count, size))
}

// Only called for our own encoded bytes or a verified complete frame.
// Recovery discards the whole private index on any validation failure.
pub(crate) fn apply(index: &mut Index, start: u64, bytes: &[u8], seq: u64) -> Result<(), Error> {
    let (count, size) = header(bytes, seq)?;
    let mut body = bytes
        .get(HEADER..HEADER + size)
        .ok_or(Error::Corrupt("short group"))?;
    if let Some(game) = &mut index.game {
        if !bytes.starts_with(DATABASE) {
            return Err(Error::Corrupt("expected game transaction"));
        }
        return game.apply(body);
    }
    if bytes.starts_with(DATABASE) {
        return crate::catalog::apply(index, start + HEADER as u64, body, seq);
    }
    if bytes.starts_with(CREATE) && index.catalog.is_some() {
        return Err(Error::Corrupt("unregistered player"));
    }
    if bytes.starts_with(CREATE) {
        return crate::creation::Creation::parse(index, start, count, body)
            .map_err(|_| Error::Corrupt("invalid initial player tree"))?
            .publish(index);
    }
    if bytes.starts_with(PLAYER) {
        return crate::sessions::apply(index, start + HEADER as u64, count, body);
    }
    let mut ids = HashSet::with_capacity(count);
    for _ in 0..count {
        let id = u32::from_le_bytes(take(&mut body)?);
        let version = i64::from_le_bytes(take(&mut body)?);
        let len = u32::from_le_bytes(take(&mut body)?);
        let row = index.get_mut(&id).ok_or(Error::Corrupt("unknown object"))?;
        if !ids.insert(id)
            || row.version.checked_add(1) != Some(version)
            || !(52..=PAYLOAD).contains(&(len as usize))
            || body.len() < len as usize
        {
            return Err(Error::Corrupt("group record"));
        }
        if row.lease.is_some_and(|lease| {
            matches!(
                lease.state,
                bace_persistence::OwnershipState::Loading
                    | bace_persistence::OwnershipState::LoggingOut
            )
        }) {
            return Err(Error::Corrupt("routine write during transition"));
        }
        row.version = version;
        row.offset = start + (HEADER + size - body.len()) as u64;
        row.len = len;
        row.digest.copy_from_slice(&body[20..52]);
        body = &body[len as usize..];
    }
    if !body.is_empty() {
        return Err(Error::Corrupt("trailing group bytes"));
    }
    Ok(())
}

fn incomplete_header(bytes: &[u8], seq: u64) -> Result<(), Error> {
    let mut prefix = [0u8; 16];
    let magic = if bytes.starts_with(DATABASE) || DATABASE.starts_with(bytes) {
        DATABASE
    } else if bytes.starts_with(CREATE) || CREATE.starts_with(bytes) {
        CREATE
    } else if bytes.starts_with(PLAYER) || PLAYER.starts_with(bytes) {
        PLAYER
    } else {
        MAGIC
    };
    prefix[..8].copy_from_slice(magic);
    prefix[8..].copy_from_slice(&seq.to_le_bytes());
    let n = bytes.len().min(16);
    if prefix[..n] != bytes[..n] {
        return Err(Error::Corrupt("unexpected tail"));
    }
    if bytes.len() >= 20 {
        let mut count = &bytes[16..20];
        if !(1..=ROWS).contains(&(u32::from_le_bytes(take(&mut count)?) as usize)) {
            return Err(Error::Corrupt("partial header count"));
        }
    }
    if bytes.len() >= 24 {
        let mut full = bytes[..24].to_vec();
        full.extend(Sha256::digest(&bytes[..24]));
        header(&full, seq)?;
        if !full.starts_with(bytes) {
            return Err(Error::Corrupt("partial header digest"));
        }
    }
    Ok(())
}

pub(crate) fn recover(store: &mut Journal, allow_short_tail: bool) -> Result<(), Error> {
    let length = crate::reserve::used(&store.file, store.reserved, store.base)?;
    if length < store.base
        || length - store.base
            > (1 << 30)
                + MAX_BYTES as u64
                + (ROWS * RECORD + HEADER + FOOTER + crate::reserve::MARK.len()) as u64
    {
        return Err(Error::Corrupt("journal exceeds replay limit"));
    }
    let players = store
        .index
        .read()
        .map_err(|_| Error::Poisoned)?
        .players
        .is_some();
    let mut file = &*store.file;
    file.seek(SeekFrom::Start(store.base))?;
    let mut file =
        std::io::BufReader::with_capacity((length - store.base).min(64 << 10) as usize, file);
    let mut buf = Vec::new();
    while store.end < length {
        let remaining = length - store.end;
        let seq = store
            .sequence
            .checked_add(1)
            .ok_or(Error::Corrupt("sequence overflow"))?;
        buf.resize(remaining.min(HEADER as u64) as usize, 0);
        file.read_exact(&mut buf)?;
        if !players && !buf.starts_with(MAGIC) && !MAGIC.starts_with(&buf) {
            return Err(Error::Corrupt("V3 event outside V3"));
        }
        if buf.len() < HEADER {
            incomplete_header(&buf, seq)?;
            break;
        }
        let (_, size) = header(&buf, seq)?;
        let total = HEADER + size + FOOTER;
        if remaining < total as u64 {
            // A short footer must still match the available commit bytes.
            if remaining > (HEADER + size) as u64 {
                buf.resize(remaining as usize, 0);
                file.read_exact(&mut buf[HEADER..])?;
                let (payload, tail) = buf.split_at(HEADER + size);
                let mut expected = Vec::from(*COMMIT);
                expected.extend(
                    Sha256::new()
                        .chain_update(payload)
                        .chain_update(COMMIT)
                        .finalize(),
                );
                if !expected.starts_with(tail) {
                    return Err(Error::Corrupt("partial commit"));
                }
            }
            break;
        }
        buf.resize(total, 0);
        file.read_exact(&mut buf[HEADER..])?;
        if &buf[total - FOOTER..total - 32] != COMMIT
            || buf[total - 32..] != Sha256::digest(&buf[..total - 32])[..]
        {
            return Err(Error::Corrupt("group commit"));
        }
        let mut span = total;
        if store.reserved {
            let marker = crate::reserve::MARK;
            let available = (remaining as usize - total).min(marker.len());
            let mut bytes = [0; crate::reserve::MARK.len()];
            file.read_exact(&mut bytes[..available])?;
            if bytes[..available] != marker[..available] {
                return Err(Error::Corrupt("frame marker"));
            }
            if available < marker.len() {
                if !allow_short_tail {
                    return Err(Error::Corrupt("short sealed marker"));
                }
                // A full, verified commit survived. Restore only its
                // delimiter, never regenerate any part of the checksum.
                use std::io::Write;
                let mut writer = &*store.file;
                writer.seek(SeekFrom::Start(length))?;
                writer.write_all(&marker[available..])?;
            }
            span += marker.len();
        }
        apply(
            &mut *store.index.write().map_err(|_| Error::Poisoned)?,
            store.end,
            &buf,
            seq,
        )?;
        store.sequence = seq;
        store.end += span as u64;
        store.stats.replayed += 1;
    }
    if length > store.end {
        if !allow_short_tail {
            return Err(Error::Corrupt("short sealed segment"));
        }
        store.file.set_len(store.end)?;
        store.stats.recovered_tail_bytes = length - store.end;
    }
    // A complete group may have survived a failed sync. Re-establish durability
    // before allowing reconciliation, even when no tail was removed.
    store.sync_tail()?;
    Ok(())
}
