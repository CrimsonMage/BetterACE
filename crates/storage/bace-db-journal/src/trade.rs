//! Atomic, receipt-backed moves between existing player inventories.
//! No world drops or manufacture of unregistered objects.
use crate::{
    Error, PlayerDatabase,
    catalog::Record,
    frame,
    index::Index,
    store::{MAX_BYTES, PAYLOAD, ROWS},
    validation,
};
use bace_persistence::{
    InventoryOperation, ItemLocation, OperationOutcome, OwnedSaveBatch, OwnershipState,
};
use bace_storage_codec::{ItemPlacementV2, ItemSaveV5};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};

fn placement(item: &ItemSaveV5) -> Result<(ItemLocation, bool, u32), Error> {
    let ItemPlacementV2::Contained {
        container,
        slot,
        pack_slot,
        equipped,
    } = item.placement
    else {
        return Err(Error::Invalid("requires contained item"));
    };
    Ok((ItemLocation { container, slot }, pack_slot, equipped))
}
impl PlayerDatabase {
    pub fn inventory_operation(
        &mut self,
        op: &InventoryOperation,
    ) -> Result<OperationOutcome, Error> {
        if !(1..=ROWS).contains(&op.snapshots.len())
            || !(1..=2).contains(&op.leases.len())
            || op.transfers.len() > ROWS
            || op.operation_id.is_empty()
            || op.operation_id.len() > 128
            || op.snapshots.iter().any(|s| {
                s.bytes.len() > PAYLOAD || s.expected_version < 1 || s.expected_version == i64::MAX
            })
            || op.snapshots.iter().map(|s| s.bytes.len()).sum::<usize>() > MAX_BYTES
            || op
                .leases
                .iter()
                .any(|l| !matches!(l.state, OwnershipState::Online | OwnershipState::Offline))
        {
            return Err(Error::Invalid("inventory bounds"));
        }
        let digest = fingerprint(op);
        if let Some(old) = self.receipt(&op.operation_id)? {
            return if old == digest {
                Ok(OperationOutcome::AlreadyCommitted)
            } else {
                Err(Error::Invalid("operation ID reused"))
            };
        }
        let changes: HashMap<_, _> = op.snapshots.iter().map(|s| (s.object_id, s)).collect();
        let transfers: HashMap<_, _> = op.transfers.iter().map(|t| (t.item, t)).collect();
        if changes.len() != op.snapshots.len() || transfers.len() != op.transfers.len() {
            return Err(Error::Invalid("duplicate participant"));
        }
        let mut parents = HashMap::new();
        let mut slots = HashSet::new();
        let mut roots = HashSet::new();
        let mut sizes = HashMap::new();
        for &l in &op.leases {
            let id = l.character_id;
            let s = changes.get(&id).ok_or(Error::Conflict(id))?;
            if !roots.insert(id) || transfers.contains_key(&id) {
                return Err(Error::Conflict(id));
            }
            let b = OwnedSaveBatch {
                actor_identity: Some(self.identity(id)?),
                participants: vec![id],
                item_identities: vec![],
                leases: vec![l],
                snapshots: vec![(*s).clone()],
            };
            validation::validate(
                &self.0.file,
                &*self.0.index.read().map_err(|_| Error::Poisoned)?,
                &b,
            )?;
            sizes.insert(id, s.bytes.len());
            for row in self.load_owner(l)?.into_iter().skip(1) {
                let key = row.object_id;
                let old =
                    ItemSaveV5::decode(&row.bytes).map_err(|_| Error::Corrupt("trade item"))?;
                let before = placement(&old)?;
                let mut place = before;
                let mut size = row.bytes.len();
                if let Some(next) = changes.get(&key) {
                    let item = ItemSaveV5::decode(&next.bytes)
                        .map_err(|_| Error::Invalid("trade item"))?;
                    place = placement(&item)?;
                    if item.entity.object_id != key
                        || next.expected_version != row.persisted_version
                        || item.entity.mutation_revision != next.mutation_revision
                        || before.1 != place.1
                        || before.2 != place.2
                    {
                        return Err(Error::Conflict(key));
                    }
                    bace_storage_codec::validate_item_source_destination_transition(&old, &item)
                        .map_err(|_| Error::Invalid("item origin"))?;
                    size = next.bytes.len();
                }
                if let Some(t) = transfers.get(&key) {
                    if before.0 == place.0
                        || t.expected != Some(before.0)
                        || t.destination != Some(place.0)
                    {
                        return Err(Error::Conflict(key));
                    }
                } else if before != place {
                    return Err(Error::Conflict(key));
                }
                if !slots.insert((place.0.container, place.0.slot, place.1, place.2)) {
                    return Err(Error::Invalid("occupied slot"));
                }
                sizes.insert(key, size);
                parents.insert(key, (before.0.container, place.0.container));
            }
        }
        if changes.keys().any(|id| !sizes.contains_key(id))
            || transfers.keys().any(|id| !changes.contains_key(id))
        {
            return Err(Error::Invalid("unleased participant"));
        }
        let mut totals: HashMap<u32, (usize, usize)> = HashMap::new();
        for (&key, &bytes) in &sizes {
            for after in [false, true] {
                let mut id = key;
                for _ in 0..63 {
                    let Some(&(old, new)) = parents.get(&id) else {
                        break;
                    };
                    id = if after { new } else { old };
                    if changes.contains_key(&key) && !changes.contains_key(&id) {
                        return Err(Error::Conflict(id));
                    }
                }
                if !roots.contains(&id) {
                    return Err(Error::Invalid("cycle, depth or unleased root"));
                }
                if after {
                    let total = totals.entry(id).or_default();
                    total.0 += 1;
                    total.1 += bytes;
                    if total.0 > ROWS || total.1 > MAX_BYTES {
                        return Err(Error::Invalid("owner capacity"));
                    }
                }
            }
        }
        let seq = self
            .0
            .sequence
            .checked_add(1)
            .ok_or(Error::Invalid("sequence exhausted"))?;
        let mut group = Vec::new();
        let mut rows: Vec<_> = changes.values().copied().collect();
        rows.sort_by_key(|s| s.object_id);
        frame::encode(&mut group, seq, &rows);
        let mut payload = Vec::new();
        payload.extend((transfers.len() as u32).to_le_bytes());
        for id in transfers.keys() {
            payload.extend(id.to_le_bytes());
            payload.extend(parents[id].1.to_le_bytes());
        }
        payload.extend(group);
        self.0
            .record(Record::Receipt(op.operation_id.clone(), digest), &payload)?;
        Ok(OperationOutcome::Committed(
            rows.into_iter().map(validation::ack).collect(),
        ))
    }
}

pub(crate) fn apply(index: &mut Index, start: u64, mut src: &[u8], seq: u64) -> Result<(), Error> {
    let n = u32::from_le_bytes(frame::take(&mut src)?) as usize;
    if n > ROWS {
        return Err(Error::Corrupt("trade size"));
    }
    let mut moves = Vec::with_capacity(n);
    for _ in 0..n {
        let id = u32::from_le_bytes(frame::take(&mut src)?);
        let to = u32::from_le_bytes(frame::take(&mut src)?);
        if index.get(&to).is_none() {
            return Err(Error::Corrupt("trade parent"));
        }
        moves.push((id, to));
    }
    if !src.starts_with(b"BACEGR01") {
        return Err(Error::Corrupt("trade frame"));
    }
    frame::apply(index, start + 4 + n as u64 * 8, src, seq)?;
    for (id, to) in moves {
        let row = index
            .active
            .get_mut(&id)
            .ok_or(Error::Corrupt("trade row"))?;
        let siblings = index
            .children
            .get_mut(&row.parent)
            .ok_or(Error::Corrupt("trade tree"))?;
        let slot = siblings
            .binary_search(&id)
            .map_err(|_| Error::Corrupt("trade child"))?;
        siblings.remove(slot);
        row.parent = to;
        let dest = index.children.entry(to).or_default();
        let slot = dest
            .binary_search(&id)
            .err()
            .ok_or(Error::Corrupt("duplicate child"))?;
        dest.insert(slot, id);
    }
    Ok(())
}

// Same canonical request ordering as bace-db-sqlite/src/inventory.rs.
fn fingerprint(operation: &InventoryOperation) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(b"betterace-inventory-operation-v1");
    let mut snapshots: Vec<_> = operation.snapshots.iter().collect();
    snapshots.sort_by_key(|s| s.object_id);
    hash.update((snapshots.len() as u64).to_le_bytes());
    for s in snapshots {
        hash.update(s.object_id.to_le_bytes());
        hash.update(s.mutation_revision.to_le_bytes());
        hash.update(s.expected_version.to_le_bytes());
        hash.update((s.bytes.len() as u64).to_le_bytes());
        hash.update(&s.bytes);
    }
    let mut leases: Vec<_> = operation.leases.iter().collect();
    leases.sort_by_key(|l| l.character_id);
    hash.update((leases.len() as u64).to_le_bytes());
    for l in leases {
        hash.update(l.character_id.to_le_bytes());
        hash.update(l.epoch.to_le_bytes());
        hash.update([u8::from(l.state == OwnershipState::Online)]);
    }
    let mut transfers: Vec<_> = operation.transfers.iter().collect();
    transfers.sort_by_key(|t| t.item);
    hash.update((transfers.len() as u64).to_le_bytes());
    for t in transfers {
        hash.update(t.item.to_le_bytes());
        for place in [t.expected, t.destination] {
            hash.update([u8::from(place.is_some())]);
            if let Some(p) = place {
                hash.update(p.container.to_le_bytes());
                hash.update(p.slot.to_le_bytes());
            }
        }
    }
    hash.finalize().into()
}
