//! BTree/sector layout ported from the pinned ACE.DatLoader DatDatabaseHeader,
//! DatDirectoryHeader, DatFile and DatReader. Adds bounds and cycle checks.
mod directories;
mod index;
use directories::{Directory, Hints};
pub use index::DatIndex;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::{Arc, OnceLock};

const HEADER_OFFSET: u64 = 0x140;
const DIRECTORY_BYTES: usize = 62 * 4 + 4 + 61 * 24;
const MAX_RECORD_BYTES: usize = 64 * 1024 * 1024;
const MAX_DIRECTORIES: usize = 100_000;
const MAX_RECORDS: usize = 5_000_000;

#[derive(Debug, Clone, Copy)]
pub struct DatHeader {
    pub block_size: u32,
    pub file_size: u32,
    pub dataset: u32,
    pub subset: u32,
    pub root: u32,
    pub engine_version: u32,
    pub game_version: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct DatRecord {
    pub id: u32,
    pub offset: u32,
    pub size: u32,
    pub iteration: u32,
}

/// A lookup tied to its archive. Callers can enforce budgets and inspect
/// iteration before reading without looking up the same ID a second time.
pub struct DatEntry<'a> {
    archive: &'a DatArchive,
    record: &'a DatRecord,
}

impl DatEntry<'_> {
    pub fn metadata(&self) -> DatRecord {
        *self.record
    }

    pub fn read(&self) -> Result<Vec<u8>, DatError> {
        self.archive.read_indexed(self.record)
    }
}

#[derive(Clone)]
pub struct DatArchive {
    file: Arc<File>,
    header: DatHeader,
    records: Arc<DatIndex>,
    spells: Arc<OnceLock<Arc<crate::SpellTable>>>,
    approved: bool,
}

impl DatArchive {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, DatError> {
        Self::open_file(File::open(path)?, None)
    }
    /// Hash the same descriptor that is retained for every later indexed read.
    pub fn open_verified(path: impl AsRef<Path>, expected_sha256: &str) -> Result<Self, DatError> {
        let mut file = File::open(path)?;
        let mut hints = Hints::default();
        if expected_sha256.len() != 64
            || fingerprint_file(&mut file, Some(&mut hints))? != expected_sha256
        {
            return Err(DatError::Format("unapproved DAT fingerprint"));
        }
        Self::open_file(file, Some(hints))
    }
    fn open_file(file: File, hints: Option<Hints>) -> Result<Self, DatError> {
        let physical_size = file.metadata()?.len();
        let mut raw = [0_u8; 80];
        read_exact_at(&file, &mut raw, HEADER_OFFSET)?;
        if word(&raw, 0)? != 0x5442 {
            return Err(DatError::Format("unsupported DAT magic"));
        }
        let header = DatHeader {
            block_size: word(&raw, 4)?,
            file_size: word(&raw, 8)?,
            dataset: word(&raw, 12)?,
            subset: word(&raw, 16)?,
            root: word(&raw, 32)?,
            engine_version: word(&raw, 52)?,
            game_version: word(&raw, 56)?,
        };
        if header.file_size as u64 != physical_size
            || !(256..=65536).contains(&header.block_size)
            || !header.block_size.is_power_of_two()
            || !(1..=4).contains(&header.dataset)
        {
            return Err(DatError::Format("invalid DAT header dimensions or dataset"));
        }
        let approved = hints.is_some();
        let mut hints = hints.unwrap_or_default();
        let mut count = 0;
        let mut stack = vec![header.root];
        let mut visited = BTreeSet::new();
        while let Some(offset) = stack.pop() {
            if !visited.insert(offset) || visited.len() > MAX_DIRECTORIES {
                return Err(DatError::Format("directory cycle or limit"));
            }
            let range = match hints.visit(offset, header.block_size, &mut stack) {
                Some(range) => range,
                None => {
                    let bytes = read_chain(&file, header, offset, DIRECTORY_BYTES)?;
                    let directory = Directory::decode(&bytes, &mut hints.rows)?;
                    stack.extend(directory.children);
                    directory.records
                }
            };
            count += range.len();
            if count > MAX_RECORDS
                || hints.rows[range]
                    .iter()
                    .any(|r| r.size as usize > MAX_RECORD_BYTES)
            {
                return Err(DatError::Format("record allocation limit"));
            }
        }
        drop(visited);
        let records = DatIndex::build(hints.finish())?;
        Ok(Self {
            file: Arc::new(file),
            header,
            records: Arc::new(records),
            spells: Arc::new(OnceLock::new()),
            approved,
        })
    }
    pub fn header(&self) -> DatHeader {
        self.header
    }
    pub fn records(&self) -> &DatIndex {
        &self.records
    }
    pub(crate) fn is_approved(&self) -> bool {
        self.approved
    }
    pub fn entry(&self, id: u32) -> Option<DatEntry<'_>> {
        Some(DatEntry {
            archive: self,
            record: self.records.get(&id)?,
        })
    }
    pub fn read(&mut self, id: u32) -> Result<Vec<u8>, DatError> {
        let record = self.records.get(&id).ok_or(DatError::Missing(id))?;
        self.read_indexed(record)
    }

    pub(crate) fn read_indexed(&self, record: &DatRecord) -> Result<Vec<u8>, DatError> {
        read_chain(&self.file, self.header, record.offset, record.size as usize)
    }

    /// A Portal archive and its clones pin the same immutable spell table.
    /// Each caller still charges the source bytes to its preparation budget.
    pub fn read_spell_table(
        &mut self,
        budget: &mut usize,
    ) -> Result<Arc<crate::SpellTable>, DatError> {
        let id = crate::SpellTable::RECORD_ID;
        if self.header.dataset != 1 {
            return Err(DatError::Format("spell table requires a Portal DAT"));
        }
        let record = self.records.get(&id).ok_or(DatError::Missing(id))?;
        *budget = budget
            .checked_sub(record.size as usize)
            .ok_or(DatError::Format("spell table preparation byte budget"))?;
        if let Some(table) = self.spells.get() {
            return Ok(table.clone());
        }
        let decoded = Arc::new(crate::SpellTable::decode(&self.read_indexed(record)?)?);
        Ok(self.spells.get_or_init(|| decoded).clone())
    }
}

fn check_sector(header: DatHeader, offset: u32) -> Result<(), DatError> {
    if offset == 0
        || !offset.is_multiple_of(header.block_size)
        || u64::from(offset) + u64::from(header.block_size) > u64::from(header.file_size)
    {
        return Err(DatError::Format("invalid or cyclic sector chain"));
    }
    Ok(())
}

fn read_chain(
    file: &File,
    header: DatHeader,
    mut offset: u32,
    size: usize,
) -> Result<Vec<u8>, DatError> {
    if size > MAX_RECORD_BYTES {
        return Err(DatError::Format("record allocation limit"));
    }
    let step = header.block_size as usize;
    let payload = step - 4;
    // Read straight into the result. At most one sector of additional space
    // covers the links, including for runs of 64 adjacent Cell sectors.
    let sectors = size.div_ceil(payload);
    let window = sectors.min(step / 4).min(65_536 / step);
    let mut output = vec![0; size + 4 * window];
    let mut written = 0;
    // Avoid reading a full window for short runs in fragmented archives.
    // Ramp up on complete runs and restart at one sector after a gap.
    let mut run = window.min(8);
    // Brent's cycle detector uses constant space. The declared payload
    // length and terminal link independently bound even short cycles.
    let mut anchor = offset;
    let mut period = 1;
    let mut distance = 0;
    while written < size {
        check_sector(header, offset)?;
        let remaining = size - written;
        let available = (header.file_size - offset) as usize / step;
        let blocks = run.min(available).min(remaining.div_ceil(payload));
        run = (blocks * 2).min(window);
        let bytes = remaining.min(blocks * payload) + 4 * blocks;
        let mut cursor = written;
        read_exact_at(file, &mut output[cursor..cursor + bytes], u64::from(offset))?;
        for _ in 0..blocks {
            let next = word(&output, cursor)?;
            let count = (size - written).min(payload);
            output.copy_within(cursor + 4..cursor + 4 + count, written);
            written += count;
            cursor += step;
            distance += 1;
            if next == anchor {
                return Err(DatError::Format("invalid or cyclic sector chain"));
            }
            if distance == period {
                anchor = next;
                period *= 2;
                distance = 0;
            }
            let contiguous = next == offset + header.block_size;
            offset = next;
            // The link, never proximity on disk, authorizes the next sector.
            if !contiguous {
                run = 1;
                break;
            }
        }
    }
    output.truncate(size);
    if size != 0 && offset != 0 {
        return Err(DatError::Format(
            "sector chain exceeds declared record length",
        ));
    }
    Ok(output)
}

fn word(bytes: &[u8], offset: usize) -> Result<u32, DatError> {
    let raw: [u8; 4] = bytes
        .get(offset..offset + 4)
        .ok_or(DatError::Format("truncated record"))?
        .try_into()
        .map_err(|_| DatError::Format("truncated record"))?;
    Ok(u32::from_le_bytes(raw))
}

pub fn fingerprint(path: impl AsRef<Path>) -> Result<String, DatError> {
    let mut file = File::open(path)?;
    fingerprint_file(&mut file, None)
}

fn fingerprint_file(file: &mut File, mut hints: Option<&mut Hints>) -> Result<String, DatError> {
    let mut digest = Sha256::new();
    let mut buffer = [0u8; directories::READ_BUFFER];
    let mut consumed = 0u64;
    let mut carry = 0;
    loop {
        let count = file.read(&mut buffer[carry..])?;
        if count == 0 {
            break;
        }
        let end = carry + count;
        digest.update(&buffer[carry..end]);
        if let Some(hints) = hints.as_mut() {
            carry = hints.scan(consumed, &buffer[..end]);
            consumed += (end - carry) as u64;
            buffer.copy_within(end - carry..end, 0);
        }
    }
    Ok(format!("{:x}", digest.finalize()))
}

#[cfg(unix)]
fn read_exact_at(file: &File, mut bytes: &mut [u8], mut offset: u64) -> std::io::Result<()> {
    use std::os::unix::fs::FileExt;
    while !bytes.is_empty() {
        let count = file.read_at(bytes, offset)?;
        if count == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        offset += count as u64;
        bytes = &mut bytes[count..];
    }
    Ok(())
}

#[cfg(windows)]
fn read_exact_at(file: &File, mut bytes: &mut [u8], mut offset: u64) -> std::io::Result<()> {
    use std::os::windows::fs::FileExt;
    while !bytes.is_empty() {
        let count = file.seek_read(bytes, offset)?;
        if count == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        offset += count as u64;
        bytes = &mut bytes[count..];
    }
    Ok(())
}

#[derive(Debug, thiserror::Error)]
pub enum DatError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("invalid DAT: {0}")]
    Format(&'static str),
    #[error("DAT record {0:08X} is missing")]
    Missing(u32),
}
