//! DX05 encodes a TX05 replacement set using unchanged suffixes from
//! the immediately preceding committed state. Checkpoints remain full rows.
use super::{Changes, Error, Key, Tables, record};
use crate::frame::take;
use sha2::{Digest, Sha256};

const MAX_FULL: usize = 1 << 20;
const MAX_ROWS: usize = 1024;
const RATIO: usize = 32;
const BAD: Error = Error::Corrupt("game row delta");

fn version(row: &[u8]) -> Option<i64> {
    Some(i64::from_le_bytes(*row.first_chunk()?))
}

impl Tables {
    pub(super) fn compact_rows(&self, changes: &Changes, full: &[u8]) -> Option<Vec<u8>> {
        if !(1024..=MAX_FULL).contains(&full.len()) || changes.len() > MAX_ROWS {
            return None;
        }
        let mut delta = Vec::from(*b"DX05");
        delta.resize(36, 0);
        for (key, value) in changes {
            let Key::Row(id) = key else { return None };
            let new = value.as_deref()?;
            let old = self.get(key)?;
            if version(old)?.checked_add(1)? != version(new)? {
                return None;
            }
            // Keep the version and at least 1/32 of each row literal to
            // bound replay work even for a long sequence of tiny changes.
            let limit = (new.len() - new.len().div_ceil(RATIO).max(8)).min(old.len() - 8);
            let mut same = 0;
            while limit - same >= 64
                && new[new.len() - same - 64..new.len() - same]
                    == old[old.len() - same - 64..old.len() - same]
            {
                same += 64;
            }
            let prefix = &new[..new.len() - same];
            delta.extend(id.to_le_bytes());
            delta.extend((prefix.len() as u32).to_le_bytes());
            delta.extend((same as u32).to_le_bytes());
            delta.extend(prefix);
        }
        if delta.len() > full.len() / 2 {
            return None;
        }
        delta[4..36].copy_from_slice(&Sha256::digest(full));
        Some(delta)
    }

    pub(super) fn expand_rows(&self, mut body: &[u8]) -> Result<Vec<u8>, Error> {
        let limit = body.len().saturating_mul(RATIO).min(MAX_FULL);
        let expected = take::<32>(&mut body)?;
        let mut out = Vec::from(*b"TX05");
        let mut row = Vec::new();
        let mut previous = None;
        let mut count = 0;
        while !body.is_empty() {
            let id = u32::from_le_bytes(take(&mut body)?);
            let n = u32::from_le_bytes(take(&mut body)?) as usize;
            let same = u32::from_le_bytes(take(&mut body)?) as usize;
            count += 1;
            if count > MAX_ROWS
                || previous.is_some_and(|p| p >= id)
                || n < 8
                || n > body.len()
                || n.saturating_add(same) > limit - out.len()
                || same > n * (RATIO - 1)
            {
                return Err(BAD);
            }
            previous = Some(id);
            let key = Key::Row(id);
            let old = self.get(&key).ok_or(BAD)?;
            if same + 8 > old.len()
                || version(old).and_then(|v| v.checked_add(1)).ok_or(BAD)?
                    != version(body).ok_or(BAD)?
            {
                return Err(BAD);
            }
            row.clear();
            row.extend_from_slice(&body[..n]);
            row.extend_from_slice(&old[old.len() - same..]);
            body = &body[n..];
            record(&key, Some(&row), &mut out)?;
            if out.len() > limit {
                return Err(BAD);
            }
        }
        if count == 0 || expected != <[u8; 32]>::from(Sha256::digest(&out)) {
            return Err(BAD);
        }
        Ok(out)
    }
}
