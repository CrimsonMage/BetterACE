//! Disposable V3 checkpoint metadata. The authoritative file is still hashed
//! end to end. Cache hits skip typed decoding only for the exact checkpoint
//! which passed validation when the checkpoint worker produced this file.
use crate::{Error, frame::take};
use bace_storage_codec::{ItemPlacementV2, ItemSaveV5, PlayerSaveV6};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::Path,
};

pub(crate) const CACHE: &str = "lookup.cache";
const MAGIC: &[u8; 8] = b"BACEIX01";
const LIMIT: usize = 16 << 20;

pub(crate) enum Projection {
    Decode,
    Build(Vec<u8>),
    Read { bytes: Vec<u8>, at: usize },
}

impl Projection {
    pub(crate) fn build(header_digest: &[u8]) -> Self {
        let mut bytes = Vec::from(*MAGIC);
        bytes.extend(header_digest);
        Self::Build(bytes)
    }

    pub(crate) fn open(dir: &Path, header_digest: &[u8], count: usize) -> Self {
        Self::read(dir, header_digest, count).unwrap_or(Self::Decode)
    }

    fn read(dir: &Path, header_digest: &[u8], count: usize) -> Option<Self> {
        let path = dir.join(CACHE);
        if !fs::symlink_metadata(&path).ok()?.is_file() {
            return None;
        }
        let file = File::open(path).ok()?;
        let limit = LIMIT.min(72 + count * 105);
        let meta = file.metadata().ok()?;
        if !meta.is_file() || meta.len() < 72 || meta.len() > limit as u64 {
            return None;
        }
        let mut bytes = Vec::with_capacity(meta.len() as usize);
        file.take(limit as u64 + 1).read_to_end(&mut bytes).ok()?;
        if bytes.len() != meta.len() as usize
            || !bytes.starts_with(MAGIC)
            || &bytes[8..40] != header_digest
        {
            return None;
        }
        let end = bytes.len() - 32;
        if Sha256::digest(&bytes[..end])[..] != bytes[end..] {
            return None;
        }
        bytes.truncate(end);
        // Reject malformed variable-length fields before using any cached row.
        let mut src = &bytes[40..];
        for _ in 0..count {
            let id = u32::from_le_bytes(take(&mut src).ok()?);
            let [n] = take(&mut src).ok()?;
            if id == 0 || n > 100 {
                return None;
            }
            if n == 0 {
                let container = u32::from_le_bytes(take(&mut src).ok()?);
                let _slot = take::<4>(&mut src).ok()?;
                let [pack] = take(&mut src).ok()?;
                let equipped = u32::from_le_bytes(take(&mut src).ok()?);
                if container == 0 || container == id || pack > 1 || (pack == 1 && equipped != 0) {
                    return None;
                }
            } else {
                std::str::from_utf8(src.get(..n as usize)?).ok()?;
                src = &src[n as usize..];
            }
        }
        src.is_empty().then_some(Self::Read { bytes, at: 40 })
    }

    fn record(&mut self, id: u32, len: u8) -> Option<&mut Vec<u8>> {
        if matches!(self, Self::Build(out) if out.len() + 105 + 32 > LIMIT) {
            *self = Self::Decode;
        }
        if let Self::Build(out) = self {
            out.extend(id.to_le_bytes());
            out.push(len);
            Some(out)
        } else {
            None
        }
    }

    fn cached(&mut self, id: u32, actor: bool) -> Result<Option<&[u8]>, Error> {
        let Self::Read { bytes, at } = self else {
            return Ok(None);
        };
        let mut src = bytes.get(*at..).ok_or(Error::Corrupt("cached row"))?;
        let alias = u32::from_le_bytes(take(&mut src)?);
        let [len] = take(&mut src)?;
        if alias != id || (len != 0) != actor {
            return Err(Error::Corrupt("cached identity"));
        }
        let n = if actor { len as usize } else { 13 };
        *at += 5 + n;
        Ok(Some(src.get(..n).ok_or(Error::Corrupt("cached field"))?))
    }

    pub(crate) fn player(&mut self, id: u32, bytes: &[u8]) -> Result<(String, Option<u64>), Error> {
        if let Some(name) = self.cached(id, true)? {
            return Ok((
                std::str::from_utf8(name)
                    .map_err(|_| Error::Corrupt("cached name"))?
                    .to_lowercase(),
                None,
            ));
        }
        let p = PlayerSaveV6::decode(bytes).map_err(|_| Error::Corrupt("seed player"))?;
        if p.player.entity.object_id != id || p.rares.is_some() {
            return Err(Error::Corrupt("player identity or unsupported rare stream"));
        }
        let name = &p.player.name;
        if !(1..=100).contains(&name.len()) {
            return Err(Error::Corrupt("player name length"));
        }
        if let Some(out) = self.record(id, name.len() as u8) {
            out.extend(name.as_bytes());
        }
        Ok((name.to_lowercase(), Some(p.player.account_id)))
    }

    pub(crate) fn item(&mut self, id: u32, bytes: &[u8]) -> Result<(u32, u32, bool, u32), Error> {
        if let Some(mut data) = self.cached(id, false)? {
            return Ok((
                u32::from_le_bytes(take(&mut data)?),
                u32::from_le_bytes(take(&mut data)?),
                take::<1>(&mut data)?[0] != 0,
                u32::from_le_bytes(take(&mut data)?),
            ));
        }
        let item = ItemSaveV5::decode(bytes).map_err(|_| Error::Corrupt("seed item"))?;
        let ItemPlacementV2::Contained {
            container,
            slot,
            pack_slot,
            equipped,
        } = item.placement
        else {
            return Err(Error::Corrupt("unowned item"));
        };
        if item.entity.object_id != id {
            return Err(Error::Corrupt("item identity"));
        }
        if let Some(out) = self.record(id, 0) {
            out.extend(container.to_le_bytes());
            out.extend(slot.to_le_bytes());
            out.push(u8::from(pack_slot));
            out.extend(equipped.to_le_bytes());
        }
        Ok((container, slot, pack_slot, equipped))
    }

    // No durability dependency. A stale, incomplete or absent cache can be
    // discarded at any point without losing a committed update.
    pub(crate) fn save(self, dir: &Path) -> std::io::Result<u64> {
        let Self::Build(mut bytes) = self else {
            return Ok(0);
        };
        bytes.extend(Sha256::digest(&bytes));
        let path = dir.join(CACHE);
        if path.try_exists()? {
            fs::remove_file(&path)?;
        }
        let mut options = File::options();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        options.open(path)?.write_all(&bytes)?;
        Ok(bytes.len() as u64)
    }
}
