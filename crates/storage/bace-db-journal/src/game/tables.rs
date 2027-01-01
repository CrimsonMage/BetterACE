mod delta;
use super::{Error, decode, encode};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    sync::Arc,
};

// Frozen CP05 tags. Only append new variants. Changing existing fields or
// their order requires a new version and an explicit reader.
#[derive(Debug, Clone, Serialize, Deserialize, PartialOrd, Ord, PartialEq, Eq)]
pub(super) enum Key {
    Epoch,
    NextAccount,
    NextAlias,
    NextDynamic,
    NextGuid,
    Account(u64),
    Login(String),
    AccountOp([u8; 16]),
    Ban(u64),
    BanOp([u8; 16]),
    Player(u32),
    Name(String),
    Roster(u64, u16),
    Lease(u32),
    LoginCount(u32),
    Guid(u32),
    Alias(u64),
    Row(u32),
    Receipt(String),
    Created(u32),
    Place(u32),
    Child(u32, u32),
    World(u32, u32),
    Dwelling(u32),
    Owner(u32),
    Xp(String),
    PendingXp(u32, String),
    Gag([u8; 16]),
    Projectile(u32),
    Workflow([u8; 16]),
    NpcHead(u32),
    NpcCell(u32, u32),
    PendingWorkflow([u8; 16]),
    Node(u32),
    Metadata(u32),
    Vendor(u32),
    VendorMarker(u32),
    Banned(String),
    CachedXp(u32),
    Random(u32),
    Characters,
    Slot(u32, u32, bool, u32),
    Vassal(u32, u32),
    Chat(u32),
    NpcList(u8, u32),
    Flight(u64, u32),
    LeaseGeneration,
    ExplicitPlace(u32),
}
pub(super) type Changes = BTreeMap<Key, Option<Arc<[u8]>>>;
pub(crate) const TABLE_LIMIT: usize = 1 << 30;
const KEY_LIMIT: usize = 512;
const ROW_LIMIT: usize = 17 << 20;
const RECORDS: usize = 4_000_000;
const PER_COMMIT: usize = 16384;

#[derive(Default)]
pub(crate) struct Tables {
    base: Arc<Checkpoint>,
    sealed: Arc<Changes>,
    active: Changes,
    count: usize,
    bytes: usize,
}
pub(crate) struct Frozen(Arc<Checkpoint>, Arc<Changes>);

fn record(key: &Key, value: Option<&[u8]>, out: &mut Vec<u8>) -> Result<(), Error> {
    let bytes = encode(key)?;
    if bytes.len() > KEY_LIMIT || value.is_some_and(|v| v.len() > ROW_LIMIT) {
        return Err(Error::Full);
    }
    out.extend((bytes.len() as u16).to_le_bytes());
    out.extend(value.map_or(u32::MAX, |v| v.len() as u32).to_le_bytes());
    out.extend(bytes);
    out.extend(value.unwrap_or_default());
    Ok(())
}

// Checkpoints contain strictly ordered records. Keep one payload allocation,
// validate lengths and ordering once and binary-search the compact offsets.
// A sealed delta supersedes the corresponding base entry, including deletes.
#[derive(Default)]
struct Checkpoint {
    data: Vec<u8>,
    rows: Vec<(Key, u32, u32)>,
}
impl Checkpoint {
    fn value(&self, entry: &(Key, u32, u32)) -> &[u8] {
        &self.data[entry.1 as usize..entry.2 as usize]
    }
    fn get(&self, key: &Key) -> Option<&[u8]> {
        let i = self.rows.binary_search_by(|e| e.0.cmp(key)).ok()?;
        Some(self.value(&self.rows[i]))
    }
}
fn parse<'a>(body: &mut &'a [u8]) -> Result<(Key, Option<&'a [u8]>), Error> {
    let (header, rest) = body
        .split_first_chunk::<6>()
        .ok_or(Error::Corrupt("short game row"))?;
    let k = u16::from_le_bytes([header[0], header[1]]) as usize;
    let len = u32::from_le_bytes([header[2], header[3], header[4], header[5]]);
    let n = if len == u32::MAX { 0 } else { len as usize };
    if k == 0 || k > KEY_LIMIT || n > ROW_LIMIT || k + n > rest.len() {
        return Err(Error::Corrupt("game record span"));
    }
    let key = decode(&rest[..k])?;
    *body = &rest[k + n..];
    Ok((key, (len != u32::MAX).then_some(&rest[k..k + n])))
}

impl Frozen {
    pub(crate) fn write(&self, out: &mut impl Write, hash: &mut Sha256) -> Result<u64, Error> {
        let mut buffer = Vec::with_capacity(128 << 10);
        let mut size = 0;
        let mut base = self.0.rows.iter().peekable();
        let mut delta = self.1.iter().peekable();
        while base.peek().is_some() || delta.peek().is_some() {
            let changed = match (base.peek(), delta.peek()) {
                (Some(row), Some((key, _))) => {
                    let order = row.0.cmp(key);
                    if order.is_eq() {
                        base.next();
                    }
                    !order.is_lt()
                }
                (_, change) => change.is_some(),
            };
            if changed {
                let (key, val) = delta.next().ok_or(Error::Corrupt("delta cursor"))?;
                if let Some(v) = val {
                    record(key, Some(v), &mut buffer)?;
                }
            } else {
                let row = base.next().ok_or(Error::Corrupt("base cursor"))?;
                record(&row.0, Some(self.0.value(row)), &mut buffer)?;
            }
            if buffer.len() >= 128 << 10 {
                hash.update(&buffer);
                out.write_all(&buffer)?;
                size += buffer.len() as u64;
                buffer.clear();
            }
        }
        hash.update(&buffer);
        out.write_all(&buffer)?;
        Ok(size + buffer.len() as u64)
    }
}
impl Tables {
    pub(crate) fn read(
        input: &mut impl Read,
        bytes: u64,
        hash: &mut Sha256,
    ) -> Result<Self, Error> {
        if bytes > TABLE_LIMIT as u64 {
            return Err(Error::Corrupt("checkpoint capacity"));
        }
        let size = bytes as usize;
        let mut data = Vec::new();
        data.try_reserve_exact(size).map_err(|_| Error::Full)?;
        input.take(bytes).read_to_end(&mut data)?;
        if data.len() != size {
            return Err(Error::Corrupt("short checkpoint"));
        }
        hash.update(&data);
        let mut body = data.as_slice();
        let mut rows: Vec<(Key, u32, u32)> = Vec::new();
        while !body.is_empty() {
            let (key, val) = parse(&mut body)?;
            let len = val.ok_or(Error::Corrupt("deleted base row"))?.len();
            if rows.len() == RECORDS || rows.last().is_some_and(|row| row.0 >= key) {
                return Err(Error::Corrupt("game key order"));
            }
            let end = size - body.len();
            rows.push((key, (end - len) as u32, end as u32));
        }
        Ok(Self {
            count: rows.len(),
            base: Arc::new(Checkpoint { data, rows }),
            bytes: size,
            ..Default::default()
        })
    }
    pub(crate) fn rotate(&mut self) {
        self.sealed = Arc::new(std::mem::take(&mut self.active));
    }
    pub(crate) fn frozen(&self) -> Frozen {
        Frozen(self.base.clone(), self.sealed.clone())
    }
    pub(crate) fn replace_base(&mut self, next: Self) -> Frozen {
        Frozen(
            std::mem::replace(&mut self.base, next.base),
            std::mem::take(&mut self.sealed),
        )
    }
    pub(super) fn get(&self, key: &Key) -> Option<&[u8]> {
        self.active
            .get(key)
            .or_else(|| self.sealed.get(key))
            .map_or_else(|| self.base.get(key), |v| v.as_deref())
    }
    pub(super) fn keys(&self, changes: &Changes, low: Key, high: Key, n: usize) -> Vec<Key> {
        if low > high {
            return Vec::new();
        }
        let start = self.base.rows.partition_point(|row| row.0 < low);
        let mut base = self.base.rows[start..]
            .iter()
            .map(|row| &row.0)
            .take_while(|key| **key <= high)
            .peekable();
        let mut streams = [changes, &self.active, &self.sealed]
            .map(|m| m.range(low.clone()..=high.clone()).peekable());
        let mut out = Vec::new();
        while out.len() < n {
            let Some(key) = streams
                .iter_mut()
                .filter_map(|s| s.peek().map(|(k, _)| *k))
                .chain(base.peek().copied())
                .min()
            else {
                break;
            };
            let mut visible = None;
            for s in &mut streams {
                if let Some((_, v)) = s.next_if(|(k, _)| *k == key) {
                    visible.get_or_insert(v.is_some());
                }
            }
            if base.next_if(|k| *k == key).is_some() {
                visible.get_or_insert(true);
            }
            if visible == Some(true) {
                out.push(key.clone());
            }
        }
        out
    }
    fn totals(&self, changes: &Changes) -> Result<(usize, usize), Error> {
        let (mut bytes, mut count) = (self.bytes, self.count);
        for (key, val) in changes {
            let meta = 6 + encode(key)?.len();
            if let Some(old) = self.get(key) {
                bytes = bytes
                    .checked_sub(meta + old.len())
                    .ok_or(Error::Corrupt("game size"))?;
                count -= 1;
            }
            if let Some(value) = val {
                bytes += meta + value.len();
                count += 1;
            }
        }
        if count > RECORDS || bytes > TABLE_LIMIT {
            return Err(Error::Full);
        }
        Ok((bytes, count))
    }
    pub(super) fn encode(&self, changes: &Changes) -> Result<Vec<u8>, Error> {
        if changes.len() > PER_COMMIT {
            return Err(Error::Full);
        }
        self.totals(changes)?;
        let mut buffer = Vec::from(*b"TX05");
        for (key, val) in changes {
            record(key, val.as_deref(), &mut buffer)?;
            if buffer.len() > crate::store::MAX_BYTES {
                return Err(Error::Full);
            }
        }
        Ok(self.compact_rows(changes, &buffer).unwrap_or(buffer))
    }
    pub(crate) fn apply(&mut self, bytes: &[u8]) -> Result<(), Error> {
        let expanded;
        let bytes = if let Some(delta) = bytes.strip_prefix(b"DX05") {
            expanded = self.expand_rows(delta)?;
            &expanded[..]
        } else {
            bytes
        };
        let mut body = bytes
            .strip_prefix(b"TX05")
            .ok_or(Error::Corrupt("game transaction"))?;

        let mut changes = Changes::new();
        while !body.is_empty() {
            let (key, val) = parse(&mut body)?;
            if changes.len() >= PER_COMMIT || changes.insert(key, val.map(Arc::from)).is_some() {
                return Err(Error::Corrupt("game transaction keys"));
            }
        }
        (self.bytes, self.count) = self.totals(&changes)?;
        self.active.extend(changes);
        Ok(())
    }
}
