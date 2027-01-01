//! V3 character lifecycle. Each event refers to a single actor. Repeating
//! the payload lets frozen layers retire independently of later lease changes.
use crate::{
    Error, Journal, Limits,
    checkpoint::Format,
    frame::{self, take},
    index::Index,
    rolling,
    store::{INDEX_LIMIT, PAYLOAD, Row},
    validation,
};
use bace_persistence::{
    CharacterLease, OnlineLoginReceipt, OwnedSaveBatch, OwnershipState, SaveAck, SaveSnapshot,
    StoredAggregate,
};
use bace_storage_codec::PlayerSaveV6;
use bace_types::{EntityId, ObjectGuid, ObjectIdentity};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

pub(crate) struct Registry {
    pub guids: HashSet<ObjectGuid>,
    pub names: HashMap<String, u32>,
}

const LOGIN: u8 = 2;
const ADMIT: u8 = 3;
const ABORT: u8 = 4;
const LOGOUT: u8 = 5;
const RELEASE: u8 = 6;
const FENCE: u8 = 7;

fn next(before: CharacterLease, action: u8) -> Result<CharacterLease, Error> {
    use OwnershipState::*;
    let (state, increment) = match (before.state, action) {
        (Offline, LOGIN) => (Loading, 1),
        (Loading, ADMIT) => (Online, 0),
        (Loading, ABORT) => (Offline, 1),
        (Online, LOGOUT) => (LoggingOut, 1),
        (LoggingOut, RELEASE) => (Offline, 0),
        (Loading | Online | LoggingOut, FENCE) => (Offline, 1),
        _ => return Err(Error::Conflict(before.character_id)),
    };
    let epoch = before
        .epoch
        .checked_add(increment)
        .ok_or(Error::Invalid("epoch exhaustion"))?;
    Ok(CharacterLease {
        state,
        epoch,
        ..before
    })
}

pub(crate) fn check_creation(
    index: &Index,
    id: u32,
    guid: ObjectGuid,
    bytes: &[u8],
) -> Result<String, Error> {
    let registry = index
        .players
        .as_ref()
        .ok_or(Error::Invalid("requires V3"))?;
    if id == 0
        || !guid.is_durable()
        || !(52..=PAYLOAD).contains(&bytes.len())
        || registry.guids.len() >= INDEX_LIMIT
    {
        return Err(Error::Invalid("new character bounds"));
    }
    let player =
        PlayerSaveV6::decode(bytes).map_err(|_| Error::Invalid("new character payload"))?;
    if player.player.entity.object_id != id || player.rares.is_some() {
        return Err(Error::Invalid("new character identity or rare stream"));
    }
    let name = player.player.name.to_lowercase();
    if index.get(&id).is_some()
        || registry.guids.contains(&guid)
        || registry.names.contains_key(&name)
    {
        return Err(Error::Conflict(id));
    }
    Ok(name)
}

pub(crate) type Event = (ObjectGuid, CharacterLease, StoredAggregate);

pub(crate) fn apply(
    index: &mut Index,
    mut offset: u64,
    count: usize,
    mut body: &[u8],
) -> Result<(), Error> {
    for _ in 0..count {
        if count > 1 && body.first() != Some(&FENCE) {
            return Err(Error::Corrupt("mixed session events"));
        }
        let len = apply_event(index, offset + 33, body)?;
        offset += len as u64;
        body = &body[len..];
    }
    if !body.is_empty() {
        return Err(Error::Corrupt("trailing session data"));
    }
    Ok(())
}

fn apply_event(index: &mut Index, offset: u64, mut body: &[u8]) -> Result<usize, Error> {
    if index.players.is_none() {
        return Err(Error::Corrupt("session frame outside V3"));
    }
    let [action] = take(&mut body)?;
    let guid = ObjectGuid(u64::from_le_bytes(take(&mut body)?));
    let epoch = i64::from_le_bytes(take(&mut body)?);
    let id = u32::from_le_bytes(take(&mut body)?);
    let version = i64::from_le_bytes(take(&mut body)?);
    let len = u32::from_le_bytes(take(&mut body)?);
    if body.len() < len as usize || !(52..=PAYLOAD).contains(&(len as usize)) {
        return Err(Error::Corrupt("player frame length"));
    }
    let mut digest = [0; 32];
    digest.copy_from_slice(&body[20..52]);
    let reference = index.catalog.is_some() && action != RELEASE;
    if reference && len != 52 {
        return Err(Error::Corrupt("session reference size"));
    }
    let (lease, total_logins) = {
        let row = index.get(&id).ok_or(Error::Corrupt("missing actor"))?;
        let total_logins = row.total_logins + u32::from(action == ADMIT);
        if total_logins > i32::MAX as u32 {
            return Err(Error::Corrupt("login counter overflow"));
        }
        let prior = row.lease.ok_or(Error::Corrupt("item session"))?;
        let after =
            next(prior, action).map_err(|_| Error::Corrupt("illegal session transition"))?;
        if guid != row.guid
            || epoch != after.epoch
            || row.version.checked_add(i64::from(action == RELEASE)) != Some(version)
            || (action != RELEASE && (row.digest != digest || (!reference && row.len != len)))
        {
            return Err(Error::Corrupt("session identity or revision"));
        }
        (after, total_logins)
    };
    if reference {
        let inherited = !index.active.contains_key(&id);
        let row = index
            .get_mut(&id)
            .ok_or(Error::Corrupt("missing session row"))?;
        if inherited {
            row.offset = crate::index::INHERITED;
        }
        row.lease = Some(lease);
        row.total_logins = total_logins;
        return Ok(33 + len as usize);
    }
    index.active.insert(
        id,
        Row {
            guid,
            lease: Some(lease),
            parent: 0,
            version,
            total_logins,
            offset,
            len,
            digest,
        },
    );
    Ok(33 + len as usize)
}

impl Journal {
    /// Empty V3 store, independent of any existing database.
    pub fn create_players(directory: &Path, limits: Limits) -> Result<Self, Error> {
        Self::create_segmented(directory, [], limits, Format::Players)
    }

    /// Startup only. Revoke every interrupted session under the exclusive lock.
    /// A second attempt after interruption skips completed revocations.
    pub fn open_fenced(directory: &Path, limits: Limits) -> Result<Self, Error> {
        Self::open(directory, limits)?.fence_interrupted()
    }

    pub(crate) fn fence_interrupted(mut self) -> Result<Self, Error> {
        let journal = &mut self;
        let leases: Vec<_> = {
            let index = journal.index.read().map_err(|_| Error::Poisoned)?;
            let players = index
                .players
                .as_ref()
                .ok_or(Error::Invalid("requires V3"))?;
            players
                .names
                .values()
                .filter_map(|id| index.get(id)?.lease)
                .filter(|l| l.state != OwnershipState::Offline)
                .collect()
        };
        // No readers or clients exist during takeover. Several complete,
        // separately replayable frames can share a single durable sync.
        // Bound extra buffering to 1 MiB (or one larger player).
        let mut batch = Vec::with_capacity(256);
        let mut size = 0;
        for lease in leases {
            let guid = journal.actor(lease)?;
            let mut row = journal
                .load(lease.character_id)?
                .ok_or(Error::Corrupt("missing actor"))?;
            if journal.reserved {
                row.bytes.truncate(52);
            }
            let len = frame::HEADER + 33 + row.bytes.len() + frame::FOOTER;
            if !batch.is_empty() && (batch.len() == 256 || size + len > 1 << 20) {
                journal.fence(&batch)?;
                batch.clear();
                size = 0;
            }
            batch.push((guid, next(lease, FENCE)?, row));
            size += len;
        }
        if !batch.is_empty() {
            journal.fence(&batch)?;
        }
        Ok(self)
    }

    fn fence(&mut self, rows: &[Event]) -> Result<(), Error> {
        match rolling::maintain(self) {
            Err(Error::Full) => {
                self.finish_checkpoint()?;
                rolling::maintain(self)?;
            }
            other => other?,
        }
        let mut ends = Vec::with_capacity(rows.len().div_ceil(self.limits.owners));
        let mut seq = self.sequence;
        self.buffer.clear();
        for group in rows.chunks(self.limits.owners) {
            seq = seq
                .checked_add(1)
                .ok_or(Error::Invalid("sequence exhaustion"))?;
            frame::push_players(&mut self.buffer, seq, FENCE, group);
            if self.reserved {
                self.buffer.extend(crate::reserve::MARK);
            }
            ends.push(self.buffer.len());
        }
        self.append_frames(&ends, None, None)
    }

    pub fn character_lease(&self, id: u32) -> Result<Option<CharacterLease>, Error> {
        self.healthy()?;
        Ok(self
            .index
            .read()
            .map_err(|_| Error::Poisoned)?
            .get(&id)
            .and_then(|row| row.lease))
    }

    /// Same lowercase key as the V3 checkpoint uniqueness constraint.
    pub fn character_by_name(&self, name: &str) -> Result<Option<u32>, Error> {
        self.healthy()?;
        if name.len() > PAYLOAD {
            return Err(Error::Invalid("name length"));
        }
        let index = self.index.read().map_err(|_| Error::Poisoned)?;
        let registry = index
            .players
            .as_ref()
            .ok_or(Error::Invalid("requires V3"))?;
        Ok(registry.names.get(&name.to_lowercase()).copied())
    }

    /// The caller owns account authorization and allocates both durable identifiers.
    pub fn create_character(
        &mut self,
        identity: ObjectIdentity,
        bytes: Vec<u8>,
    ) -> Result<CharacterLease, Error> {
        self.create_with_inventory(&[(identity, bytes)])
    }

    /// After this returns, use load_owner with the loading lease.
    pub fn begin_login(&mut self, lease: CharacterLease) -> Result<CharacterLease, Error> {
        self.transition(lease, LOGIN)
    }
    pub fn finish_login(&mut self, lease: CharacterLease) -> Result<CharacterLease, Error> {
        Ok(self.finish_login_receipt(lease)?.lease)
    }

    pub fn finish_login_receipt(
        &mut self,
        lease: CharacterLease,
    ) -> Result<OnlineLoginReceipt, Error> {
        self.actor(lease)?;
        if self.index.read().map_err(|_| Error::Poisoned)?[&lease.character_id].total_logins
            >= i32::MAX as u32
        {
            return Err(Error::Invalid("login counter exhausted"));
        }
        let online = self.transition(lease, ADMIT)?;
        self.online_login_receipt(online)
    }

    pub fn online_login_receipt(&self, lease: CharacterLease) -> Result<OnlineLoginReceipt, Error> {
        self.actor(lease)?;
        if lease.state != OwnershipState::Online {
            return Err(Error::Conflict(lease.character_id));
        }
        let total_logins =
            self.index.read().map_err(|_| Error::Poisoned)?[&lease.character_id].total_logins;
        Ok(OnlineLoginReceipt {
            lease,
            total_logins,
        })
    }
    pub fn abort_loading(&mut self, lease: CharacterLease) -> Result<CharacterLease, Error> {
        self.transition(lease, ABORT)
    }
    pub fn begin_logout(&mut self, lease: CharacterLease) -> Result<CharacterLease, Error> {
        self.transition(lease, LOGOUT)
    }

    fn actor(&self, lease: CharacterLease) -> Result<ObjectGuid, Error> {
        self.healthy()?;
        let index = self.index.read().map_err(|_| Error::Poisoned)?;
        if index.players.is_none() {
            return Err(Error::Invalid("requires V3"));
        }
        let id = lease.character_id;
        let row = index
            .get(&id)
            .filter(|row| row.lease == Some(lease))
            .ok_or(Error::Conflict(id))?;
        Ok(row.guid)
    }

    fn transition(&mut self, before: CharacterLease, action: u8) -> Result<CharacterLease, Error> {
        let guid = self.actor(before)?;
        let after = next(before, action)?;
        let mut aggregate = self
            .load(before.character_id)?
            .ok_or(Error::Conflict(before.character_id))?;
        // Validate the indexed bytes before advancing ownership. CP04
        // persists just their frozen header and digest on lease changes.
        if self.reserved {
            aggregate.bytes.truncate(52);
        }
        self.write_event(action, guid, after, aggregate)?;
        Ok(after)
    }

    /// Atomically release ownership and commit the final player snapshot.
    pub fn finish_logout(
        &mut self,
        lease: CharacterLease,
        snapshot: SaveSnapshot,
    ) -> Result<(CharacterLease, SaveAck), Error> {
        let guid = self.actor(lease)?;
        let after = next(lease, RELEASE)?;
        let id = lease.character_id;
        let mut batch = OwnedSaveBatch {
            actor_identity: Some(ObjectIdentity {
                alias: EntityId(id),
                guid,
            }),
            participants: vec![id],
            leases: vec![lease],
            item_identities: vec![],
            snapshots: vec![snapshot],
        };
        let ack = validation::validate_rows(
            &self.file,
            &*self.index.read().map_err(|_| Error::Poisoned)?,
            &batch,
        )?
        .pop()
        .ok_or(Error::Invalid("missing final snapshot"))?;
        let aggregate = StoredAggregate {
            object_id: id,
            persisted_version: ack.persisted_version,
            bytes: batch.snapshots.remove(0).bytes,
        };
        self.write_event(RELEASE, guid, after, aggregate)?;
        Ok((after, ack))
    }

    fn write_event(
        &mut self,
        action: u8,
        guid: ObjectGuid,
        lease: CharacterLease,
        aggregate: StoredAggregate,
    ) -> Result<(), Error> {
        rolling::maintain(self)?;
        let seq = self
            .sequence
            .checked_add(1)
            .ok_or(Error::Invalid("sequence exhaustion"))?;
        self.buffer.clear();
        frame::push_players(&mut self.buffer, seq, action, &[(guid, lease, aggregate)]);
        let result = self.append_frame(seq, None);
        self.invalidate_if_poisoned();
        result
    }
}
