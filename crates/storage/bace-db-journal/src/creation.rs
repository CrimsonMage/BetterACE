//! A new character and its initial containment tree are one durable frame.
//! Validate all rows before syncing. Publish only prepared metadata under the
//! exclusive reader lock, without decoding items or touching the disk there.
use crate::{
    Error, Journal,
    frame::{self, take},
    index::Index,
    rolling,
    sessions::check_creation,
    store::{INDEX_LIMIT, MAX_BYTES, PAYLOAD, ROWS, Row},
};
use bace_persistence::{CharacterLease, OwnershipState};
use bace_storage_codec::{ItemPlacementV2, ItemSaveV5};
use bace_types::{ObjectGuid, ObjectIdentity};
use std::collections::{HashMap, HashSet};

pub(crate) struct Creation {
    lease: CharacterLease,
    name: String,
    rows: Vec<(u32, Row)>,
    children: crate::reader::Children,
}

impl Creation {
    pub(crate) fn parse(
        index: &Index,
        start: u64,
        count: usize,
        mut body: &[u8],
    ) -> Result<Self, Error> {
        let registry = index
            .players
            .as_ref()
            .ok_or(Error::Invalid("requires V3"))?;
        if !(1..=ROWS).contains(&count) || count + registry.guids.len() > INDEX_LIMIT {
            return Err(Error::Invalid("creation capacity"));
        }
        let mut rows = Vec::with_capacity(count);
        let mut depths = HashMap::<u32, u32>::new();
        let mut children = crate::reader::Children::new();
        let mut guids = HashSet::new();
        let mut slots = HashSet::new();
        let mut actor = None;
        let mut offset = start + frame::HEADER as u64;
        let mut total = 0;
        for n in 0..count {
            let guid = ObjectGuid(u64::from_le_bytes(take(&mut body)?));
            let id = u32::from_le_bytes(take(&mut body)?);
            let len = u32::from_le_bytes(take(&mut body)?);
            total += len as usize;
            if !(52..=PAYLOAD).contains(&(len as usize))
                || total > MAX_BYTES
                || body.len() < len as usize
            {
                return Err(Error::Invalid("initial payload length"));
            }
            if id == 0
                || !guid.is_durable()
                || index.get(&id).is_some()
                || depths.contains_key(&id)
                || registry.guids.contains(&guid)
                || !guids.insert(guid)
            {
                return Err(Error::Conflict(id));
            }
            let (bytes, rest) = body.split_at(len as usize);
            body = rest;
            let (lease, parent) = if n == 0 {
                let name = check_creation(index, id, guid, bytes)?;
                let lease = CharacterLease {
                    character_id: id,
                    state: OwnershipState::Offline,
                    epoch: 0,
                };
                actor = Some((lease, name));
                depths.insert(id, 0);
                (Some(lease), 0)
            } else {
                let item = ItemSaveV5::decode(bytes).map_err(|_| Error::Invalid("initial item"))?;
                let ItemPlacementV2::Contained {
                    container,
                    slot,
                    pack_slot,
                    equipped,
                } = item.placement
                else {
                    return Err(Error::Invalid("initial item outside player tree"));
                };
                let depth = depths
                    .get(&container)
                    .ok_or(Error::Invalid("creation requires parent first"))?
                    + 1;
                if depth > 63
                    || item.entity.object_id != id
                    || !slots.insert((container, slot, pack_slot, equipped))
                {
                    return Err(Error::Invalid("initial tree depth, identity or slot"));
                }
                depths.insert(id, depth);
                children.entry(container).or_default().push(id);
                (None, container)
            };
            let mut digest = [0; 32];
            digest.copy_from_slice(&bytes[20..52]);
            offset += 16;
            rows.push((
                id,
                Row {
                    guid,
                    lease,
                    parent,
                    version: 1,
                    total_logins: 0,
                    offset,
                    len,
                    digest,
                },
            ));
            offset += u64::from(len);
        }
        if !body.is_empty() {
            return Err(Error::Invalid("trailing creation bytes"));
        }
        for list in children.values_mut() {
            list.sort_unstable();
        }
        let (lease, name) = actor.ok_or(Error::Invalid("missing actor"))?;
        Ok(Self {
            lease,
            name,
            rows,
            children,
        })
    }

    pub(crate) fn publish(self, index: &mut Index) -> Result<(), Error> {
        let registry = index
            .players
            .as_mut()
            .ok_or(Error::Corrupt("creation outside V3"))?;
        registry.names.insert(self.name, self.lease.character_id);
        for (id, row) in self.rows {
            registry.guids.insert(row.guid);
            index.active.insert(id, row);
        }
        index.children.extend(self.children);
        Ok(())
    }
}

impl Journal {
    /// Actor first, followed by contained items in parent-first order. All
    /// aliases and GUIDs are assigned externally, and must be unused.
    pub fn create_with_inventory(
        &mut self,
        rows: &[(ObjectIdentity, Vec<u8>)],
    ) -> Result<CharacterLease, Error> {
        self.healthy()?;
        if !(1..=ROWS).contains(&rows.len())
            || rows.iter().any(|(_, b)| b.len() > PAYLOAD)
            || rows.iter().map(|(_, b)| b.len()).sum::<usize>() > MAX_BYTES
        {
            return Err(Error::Invalid("creation bounds"));
        }
        if self
            .index
            .read()
            .map_err(|_| Error::Poisoned)?
            .players
            .is_none()
        {
            return Err(Error::Invalid("requires V3"));
        }
        if self
            .index
            .read()
            .map_err(|_| Error::Poisoned)?
            .catalog
            .is_some()
        {
            return Err(Error::Invalid("use database player registration"));
        }
        rolling::maintain(self)?;
        let seq = self
            .sequence
            .checked_add(1)
            .ok_or(Error::Invalid("sequence exhaustion"))?;
        frame::encode_creation(&mut self.buffer, seq, rows);
        let creation = Creation::parse(
            &*self.index.read().map_err(|_| Error::Poisoned)?,
            self.end,
            rows.len(),
            &self.buffer[frame::HEADER..self.buffer.len() - frame::FOOTER],
        )?;
        let lease = creation.lease;
        let result = self.append_frame(seq, Some(creation));
        self.invalidate_if_poisoned();
        result?;
        Ok(lease)
    }
}
