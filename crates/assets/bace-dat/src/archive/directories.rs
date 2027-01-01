//! Reuse directory metadata from the mandatory sequential fingerprint pass.
//! A matching byte pattern is only a read hint. The root walk decides which
//! directories belong to the index and checks all its usual invariants.
use super::{DIRECTORY_BYTES, DatError, DatRecord, word};

// Approved Cell and Portal/Language sectors hold a directory in 7 or 2
// sectors. Each sector includes its own 4-byte link.

const MAX_HINTS: usize = 32_768;

pub(super) struct Directory {
    pub children: Box<[u32]>,
    pub records: std::ops::Range<usize>,
}

impl Directory {
    pub fn decode(bytes: &[u8], rows: &mut Vec<DatRecord>) -> Result<Self, DatError> {
        let count = word(bytes, 62 * 4)? as usize;
        if count > 61 {
            return Err(DatError::Format("directory entry limit"));
        }
        let mut children = Vec::new();
        if word(bytes, 0)? != 0 {
            for branch in 0..=count {
                children.push(word(bytes, branch * 4)?);
            }
        }
        let first = rows.len();
        for index in 0..count {
            let start = 62 * 4 + 4 + index * 24;
            rows.push(DatRecord {
                id: word(bytes, start + 4)?,
                offset: word(bytes, start + 8)?,
                size: word(bytes, start + 12)?,
                iteration: word(bytes, start + 20)?,
            });
        }
        Ok(Self {
            children: children.into_boxed_slice(),
            records: first..rows.len(),
        })
    }
}

#[derive(Default)]
pub(super) struct Hints {
    step: usize,
    // Appended in physical file order. Consume each hint at most once.
    entries: Vec<(u32, Directory, bool)>,
    pub rows: Vec<DatRecord>,
}

impl Hints {
    pub fn visit(
        &mut self,
        offset: u32,
        block_size: u32,
        stack: &mut Vec<u32>,
    ) -> Option<std::ops::Range<usize>> {
        if self.step != block_size as usize {
            return None;
        }
        let i = self
            .entries
            .binary_search_by_key(&offset, |entry| entry.0)
            .ok()?;
        let (_, directory, reached) = &mut self.entries[i];
        *reached = true;
        stack.extend_from_slice(&directory.children);
        Some(directory.records.clone())
    }

    /// Compact reachable hints in place. Fallback reads were appended after
    /// the last hint and are all reachable. Never allocate a second index.
    pub fn finish(mut self) -> Vec<DatRecord> {
        let mut used = 0;
        let mut end = 0;
        for (_, directory, reached) in self.entries {
            end = directory.records.end;
            if reached {
                let count = directory.records.len();
                self.rows.copy_within(directory.records, used);
                used += count;
            }
        }
        self.rows.copy_within(end.., used);
        self.rows.truncate(used + self.rows.len() - end);
        self.rows
    }

    fn full(&self) -> bool {
        self.entries.len() == MAX_HINTS || self.rows.len() > 1_048_576 - 61
    }

    /// Keep an incomplete window for the next read. Only two known sector
    /// sizes use this optimization. Fragmented chains, short reads, and hints
    /// beyond the cap always have the checked positioned reader as a fallback.
    pub fn scan(&mut self, start: u64, bytes: &[u8]) -> usize {
        if start == 0 {
            self.step = match word(bytes, super::HEADER_OFFSET as usize + 4) {
                Ok(256) => 256,
                Ok(1024) => 1024,
                _ => return 0,
            };
        }
        if self.step == 0 || self.full() {
            return 0;
        }
        let span = DIRECTORY_BYTES.div_ceil(self.step - 4) * self.step;
        let mut cursor = 0;
        while cursor + span <= bytes.len() {
            let offset = start + cursor as u64;
            if offset + span as u64 > u64::from(u32::MAX) {
                return 0;
            }
            if offset != 0
                && let Some(directory) = contiguous(
                    &bytes[cursor..cursor + span],
                    self.step,
                    offset as u32,
                    &mut self.rows,
                )
            {
                self.entries.push((offset as u32, directory, false));
                if self.full() {
                    return 0;
                }
            }
            cursor += self.step;
        }
        bytes.len() - cursor
    }
}

fn contiguous(
    bytes: &[u8],
    step: usize,
    offset: u32,
    rows: &mut Vec<DatRecord>,
) -> Option<Directory> {
    // A leaf uses only the first branch word. Other unused words can contain
    // arbitrary padding. Never interpret them as pointers.
    if word(bytes, 0).ok()? != offset + step as u32
        || !word(bytes, 4).ok()?.is_multiple_of(step as u32)
        || word(bytes, 252).ok()? > 61
    {
        return None;
    }
    let mut raw = [0; DIRECTORY_BYTES];
    for (i, (sector, payload)) in bytes
        .chunks_exact(step)
        .zip(raw.chunks_mut(step - 4))
        .enumerate()
    {
        let next = (i + 1) * step;
        let link = if next == bytes.len() {
            0
        } else {
            offset + next as u32
        };
        if word(sector, 0).ok()? != link {
            return None;
        }
        payload.copy_from_slice(&sector[4..4 + payload.len()]);
    }
    Directory::decode(&raw, rows).ok()
}

pub(super) const READ_BUFFER: usize = 64 * 1024;
