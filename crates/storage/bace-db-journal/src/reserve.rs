//! CP04 and CP05 tails use a nonzero unused region. Unlike a zero-filled sparse file,
//! a hole or a zeroed sector is never mistaken for unwritten space.
use crate::{Error, Limits, checkpoint::Format};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
};

const FREE: u8 = 0xa5;
const BLOCK: usize = 64 << 10;
static FILL: [u8; BLOCK] = [FREE; BLOCK];
const LEGACY_MAX: u64 = 4 << 20;
const GAME_MAX: u64 = 64 << 20;
// RS05 v1 is an immutable tag on extended CP05 segments. Older readers
// reject the prefix. An untagged file retains the original 4 MiB rule,
// even if its physical size happens to match a larger reservation.
const EXTENDED: &[u8; 16] = b"RS05\x01\x00\x00\x00\x00\x00\x00\x04BACE";
const PREFIX: u64 = EXTENDED.len() as u64;
// Disambiguates digests ending in FREE. Complete frames always end in a
// known non-FREE run. A damaged checksum must never look like a short write.
pub(crate) const MARK: [u8; 16] = [!FREE; 16];

pub(crate) fn size(format: Format, limits: Limits) -> u64 {
    match format {
        Format::Game => limits.checkpoint_bytes.min(GAME_MAX),
        Format::Database => limits.checkpoint_bytes.min(LEGACY_MAX),
        _ => 0,
    }
}

pub(crate) fn base(mut file: &File, game: bool) -> Result<u64, Error> {
    if game && file.metadata()?.len() >= PREFIX {
        file.rewind()?;
        let mut tag = [0; EXTENDED.len()];
        file.read_exact(&mut tag)?;
        if &tag == EXTENDED {
            return Ok(PREFIX);
        }
    }
    Ok(0)
}

pub(crate) fn prepare(mut file: &File, mut bytes: u64) -> Result<(), Error> {
    if bytes > LEGACY_MAX {
        file.write_all(EXTENDED)?;
    }
    while bytes > 0 {
        let n = bytes.min(BLOCK as u64);
        file.write_all(&FILL[..n as usize])?;
        bytes -= n;
    }
    Ok(())
}

/// Only a contiguous suffix can be unused. Scan in bounded blocks and
/// never skip an interior gap. The on-disk tag determines the limit.
pub(crate) fn used(mut file: &File, reserved: bool, base: u64) -> Result<u64, Error> {
    let end = file.metadata()?.len();
    let cap = if base == PREFIX { GAME_MAX } else { LEGACY_MAX };
    if !reserved || end > base + cap || end <= base {
        return Ok(end);
    }
    let mut data = vec![0; (end - base).min(256 << 10) as usize];
    file.seek(SeekFrom::Start(base))?;
    let mut pos = base;
    let mut used = base;
    while pos < end {
        let n = (end - pos).min(data.len() as u64) as usize;
        file.read_exact(&mut data[..n])?;
        if let Some(i) = data[..n].iter().rposition(|&b| b != FREE) {
            used = pos + i as u64 + 1;
        }
        pos += n as u64;
    }
    Ok(used)
}
