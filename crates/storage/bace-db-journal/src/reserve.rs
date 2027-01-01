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
const MAX: u64 = 4 << 20;
// Disambiguates digests ending in FREE. Complete frames always end in a
// known non-FREE run. A damaged checksum must never look like a short write.
pub(crate) const MARK: [u8; 16] = [!FREE; 16];

pub(crate) fn size(format: Format, limits: Limits) -> u64 {
    if matches!(format, Format::Database | Format::Game) {
        limits.checkpoint_bytes.min(MAX)
    } else {
        0
    }
}

pub(crate) fn prepare(mut file: &File, mut bytes: u64) -> Result<(), Error> {
    while bytes > 0 {
        let n = bytes.min(BLOCK as u64);
        file.write_all(&FILL[..n as usize])?;
        bytes -= n;
    }
    Ok(())
}

/// Only strip a contiguous suffix of the reservation. Bytes beyond MAX
/// always came from extending the log. Never skip past an interior gap.
pub(crate) fn used(mut file: &File, reserved: bool) -> Result<u64, Error> {
    let end = file.metadata()?.len();
    if !reserved || end > MAX || end == 0 {
        return Ok(end);
    }
    // Read the bounded reserve in file order. Seeking backwards through a
    // cold standby defeated read-ahead under competing disk traffic. Inspect
    // the complete suffix even on an apparently empty segment.
    let mut data = vec![0; end as usize];
    file.seek(SeekFrom::Start(0))?;
    file.read_exact(&mut data)?;
    Ok(data
        .iter()
        .rposition(|&b| b != FREE)
        .map_or(0, |i| i as u64 + 1))
}
