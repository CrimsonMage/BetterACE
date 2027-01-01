//! CP04 stores the immutable catalog records after its ordinary snapshot rows.
//! Only OP01 may add records. The same frame covers all dependent snapshot bytes.
use crate::{
    Error, Journal,
    frame::{self, take},
    index::{Index, Rows},
    rolling,
};
use bace_auth::{AccessLevel, AccountName, AccountRecord, PasswordHashRecord};
use bace_persistence::PlayerSummary;
use bace_types::{AccountId, ObjectGuid};
use std::{collections::HashMap, sync::Arc};

pub(crate) const LIMIT: usize = 64 << 20;
// Sharing one Arc per event would copy up to a million pointers on
// the first post-rotation append. Freeze in 64 KiB pages instead.
const PAGE: usize = 64 << 10;
pub(crate) type History = Arc<Vec<Arc<Vec<u8>>>>;
#[derive(Default)]
pub(crate) struct Catalog {
    pub history: History,
    bytes: usize,
    events: usize,
    pub accounts: HashMap<AccountName, AccountRecord>,
    pub players: HashMap<u32, PlayerSummary>,
    pub rosters: HashMap<u64, Vec<u32>>,
    pub guids: HashMap<ObjectGuid, u32>,
    pub receipts: HashMap<String, [u8; 32]>,
    pub next: u32,
}

pub(crate) enum Record {
    Account(AccountName, PasswordHashRecord),
    Register {
        account: u64,
        id: u32,
        slot: u16,
        name: String,
        guid: ObjectGuid,
        fingerprint: [u8; 32],
    },
    Receipt(String, [u8; 32]),
    Allocate(u32),
    Deletion(u32, i64, u64),
}

fn text<'a>(src: &mut &'a [u8]) -> Result<&'a str, Error> {
    let len = u16::from_le_bytes(take(src)?) as usize;
    let (part, rest) = src
        .split_at_checked(len)
        .ok_or(Error::Corrupt("catalog string"))?;
    *src = rest;
    std::str::from_utf8(part).map_err(|_| Error::Corrupt("catalog utf8"))
}
fn put(out: &mut Vec<u8>, value: &str) -> Result<(), Error> {
    let n = u16::try_from(value.len()).map_err(|_| Error::Invalid("catalog string"))?;
    out.extend(n.to_le_bytes());
    out.extend(value.as_bytes());
    Ok(())
}
impl Record {
    fn encode(&self) -> Result<Vec<u8>, Error> {
        let mut out = vec![0; 4];
        match self {
            Self::Account(name, hash) => {
                out.push(1);
                put(&mut out, name.as_str())?;
                put(&mut out, hash.as_phc())?;
            }
            Self::Register {
                account,
                id,
                slot,
                name,
                guid,
                fingerprint,
            } => {
                out.push(2);
                out.extend(account.to_le_bytes());
                out.extend(id.to_le_bytes());
                out.extend(slot.to_le_bytes());
                put(&mut out, name)?;
                out.extend(guid.0.to_le_bytes());
                out.extend(fingerprint);
            }
            Self::Receipt(key, digest) => {
                out.push(3);
                put(&mut out, key)?;
                out.extend(digest);
            }
            Self::Allocate(id) => {
                out.push(4);
                out.extend(id.to_le_bytes());
            }
            Self::Deletion(id, revision, at) => {
                out.push(5);
                out.extend(id.to_le_bytes());
                out.extend(revision.to_le_bytes());
                out.extend(at.to_le_bytes());
            }
        }
        let size = out.len() as u32;
        out[..4].copy_from_slice(&size.to_le_bytes());
        Ok(out)
    }
    fn parse(raw: &[u8]) -> Result<(Self, usize), Error> {
        let mut src = raw;
        let len = u32::from_le_bytes(take(&mut src)?) as usize;
        if !(5..=2048).contains(&len) {
            return Err(Error::Corrupt("catalog span"));
        }
        src = raw.get(4..len).ok_or(Error::Corrupt("short catalog"))?;
        let record = match take::<1>(&mut src)?[0] {
            1 => {
                let value = text(&mut src)?;
                let name = AccountName::parse(value).map_err(|_| Error::Corrupt("account name"))?;
                if name.as_str() != value {
                    return Err(Error::Corrupt("account spelling"));
                }
                Self::Account(
                    name,
                    PasswordHashRecord::parse(text(&mut src)?)
                        .map_err(|_| Error::Corrupt("account hash"))?,
                )
            }
            2 => Self::Register {
                account: u64::from_le_bytes(take(&mut src)?),
                id: u32::from_le_bytes(take(&mut src)?),
                slot: u16::from_le_bytes(take(&mut src)?),
                name: text(&mut src)?.to_owned(),
                guid: ObjectGuid(u64::from_le_bytes(take(&mut src)?)),
                fingerprint: take(&mut src)?,
            },
            3 => Self::Receipt(text(&mut src)?.to_owned(), take(&mut src)?),
            4 => Self::Allocate(u32::from_le_bytes(take(&mut src)?)),
            5 => Self::Deletion(
                u32::from_le_bytes(take(&mut src)?),
                i64::from_le_bytes(take(&mut src)?),
                u64::from_le_bytes(take(&mut src)?),
            ),
            _ => return Err(Error::Corrupt("unknown catalog record")),
        };
        if !src.is_empty() {
            return Err(Error::Corrupt("trailing catalog bytes"));
        }
        Ok((record, len))
    }
}
impl Catalog {
    pub(crate) fn recover(
        mut src: &[u8],
        rows: &Rows,
        names: &HashMap<String, u32>,
    ) -> Result<Self, Error> {
        let mut c = Self {
            next: 0x5000_0001,
            ..Self::default()
        };
        while !src.is_empty() {
            let (record, n) = Record::parse(src)?;
            c.check(&record, n)?;
            c.publish(record, &src[..n]);
            src = &src[n..];
        }
        if c.players.len() != names.len() {
            return Err(Error::Corrupt("roster size"));
        }
        for (&id, p) in &c.players {
            let row = rows.get(&id).ok_or(Error::Corrupt("roster alias"))?;
            if row.lease.is_none()
                || c.guids.get(&row.guid) != Some(&id)
                || names.get(&p.name.to_lowercase()) != Some(&id)
            {
                return Err(Error::Corrupt("roster identity"));
            }
        }
        Ok(c)
    }
    fn check(&self, r: &Record, n: usize) -> Result<(), Error> {
        if self.bytes + n > LIMIT || self.events >= crate::store::INDEX_LIMIT {
            return Err(Error::Full);
        }
        let valid = match r {
            Record::Account(name, _) => !self.accounts.contains_key(name),
            Record::Register {
                account,
                id,
                slot,
                name,
                guid,
                ..
            } => {
                *account > 0
                    && *account <= self.accounts.len() as u64
                    && (0x5000_0001..self.next).contains(id)
                    && *slot < 100
                    && !name.is_empty()
                    && name.len() <= 100
                    && guid.is_durable()
                    && !self.guids.contains_key(guid)
                    && !self.players.contains_key(id)
                    && self
                        .rosters
                        .get(account)
                        .is_none_or(|list| list.iter().all(|i| self.players[i].slot != *slot))
            }
            Record::Receipt(key, _) => {
                !key.is_empty()
                    && key.len() <= 128
                    && !key.chars().any(char::is_control)
                    && !key.starts_with("register/")
                    && !self.receipts.contains_key(key)
            }
            Record::Allocate(id) => *id == self.next && *id <= 0x5fff_ffff,
            Record::Deletion(id, rev, at) => self.players.get(id).is_some_and(|p| {
                p.roster_revision.checked_add(1) == Some(*rev)
                    && p.delete_at.is_some() == (*at == 0)
            }),
        };
        if !valid {
            return Err(Error::Invalid("account, slot, receipt or roster conflict"));
        }
        Ok(())
    }
    fn publish(&mut self, r: Record, raw: &[u8]) {
        match r {
            Record::Account(name, password_hash) => {
                let id = AccountId(self.accounts.len() as u64 + 1);
                self.accounts.insert(
                    name.clone(),
                    AccountRecord {
                        id,
                        name,
                        password_hash,
                        access_level: AccessLevel::Player,
                        disabled: false,
                    },
                );
            }
            Record::Register {
                account,
                id,
                slot,
                name,
                guid,
                fingerprint,
            } => {
                self.rosters.entry(account).or_default().push(id);
                self.guids.insert(guid, id);
                self.receipts.insert(format!("register/{id}"), fingerprint);
                self.players.insert(
                    id,
                    PlayerSummary {
                        account_id: account,
                        object_id: id,
                        slot,
                        name,
                        roster_revision: 1,
                        is_plussed: false,
                        delete_at: None,
                    },
                );
            }
            Record::Receipt(key, digest) => {
                self.receipts.insert(key, digest);
            }
            Record::Allocate(_) => self.next += 1,
            Record::Deletion(id, rev, at) => {
                let p = self.players.get_mut(&id).expect("checked roster");
                p.roster_revision = rev;
                p.delete_at = (at != 0).then_some(at);
            }
        }
        self.bytes += raw.len();
        self.events += 1;
        let pages = Arc::make_mut(&mut self.history);
        if let Some(page) = pages.last_mut().filter(|p| p.len() + raw.len() <= PAGE) {
            Arc::make_mut(page).extend_from_slice(raw);
        } else {
            let mut page = Vec::with_capacity(PAGE);
            page.extend_from_slice(raw);
            pages.push(Arc::new(page));
        }
    }
}
pub(crate) fn apply(index: &mut Index, start: u64, body: &[u8], seq: u64) -> Result<(), Error> {
    let (r, n) = Record::parse(body)?;
    index
        .catalog
        .as_ref()
        .ok_or(Error::Corrupt("catalog outside CP04"))?
        .check(&r, n)?;
    let payload = &body[n..];
    let offset = start + n as u64;
    match &r {
        Record::Register {
            id,
            name,
            account,
            guid,
            ..
        } => {
            let mut src = payload;
            let count = u32::from_le_bytes(take(&mut src)?) as usize;
            let creation = crate::creation::Creation::parse(
                index,
                offset + 4 - frame::HEADER as u64,
                count,
                src,
            )?;
            let key = u64::from_le_bytes(take(&mut src)?);
            let alias = u32::from_le_bytes(take(&mut src)?);
            let len = u32::from_le_bytes(take(&mut src)?) as usize;
            let p = bace_storage_codec::PlayerSaveV6::decode(
                src.get(..len).ok_or(Error::Corrupt("short actor"))?,
            )
            .map_err(|_| Error::Corrupt("creation player"))?;
            if guid.0 != key
                || *id != alias
                || p.player.account_id != *account
                || *name != p.player.name
            {
                return Err(Error::Corrupt("registration mismatch"));
            }
            creation.publish(index)?;
        }
        Record::Receipt(..) => crate::trade::apply(index, offset, payload, seq)?,
        _ if !payload.is_empty() => return Err(Error::Corrupt("unexpected catalog payload")),
        _ => {}
    }
    index
        .catalog
        .as_mut()
        .ok_or(Error::Corrupt("catalog missing"))?
        .publish(r, &body[..n]);
    Ok(())
}
impl Journal {
    pub(crate) fn catalog_read<T>(&self, f: impl FnOnce(&Catalog) -> T) -> Result<T, Error> {
        self.healthy()?;
        let index = self.index.read().map_err(|_| Error::Poisoned)?;
        Ok(f(index
            .catalog
            .as_ref()
            .ok_or(Error::Invalid("requires CP04"))?))
    }
    pub(crate) fn record(&mut self, record: Record, payload: &[u8]) -> Result<(), Error> {
        self.healthy()?;
        let raw = record.encode()?;
        if raw.len() + payload.len() > crate::store::MAX_BYTES {
            return Err(Error::Invalid("catalog commit size"));
        }
        self.catalog_read(|c| c.check(&record, raw.len()))??;
        rolling::maintain(self)?;
        let seq = self
            .sequence
            .checked_add(1)
            .ok_or(Error::Invalid("sequence exhaustion"))?;
        frame::database(&mut self.buffer, seq, &raw, payload);
        let result = self.append_frame(seq, None);
        self.invalidate_if_poisoned();
        result
    }
}
