use super::{Error, Key as K, Transaction};
use bace_persistence::{DurableItemPlace as Place, *};
use bace_storage_codec::{ItemPlacementV2, ItemSaveV2};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, VecDeque};

impl Transaction<'_> {
    pub fn item_place(&self, id: u32) -> Result<Option<Place>, Error> {
        let Some((kind, a, b, c, d)) = self.get::<(u8, u32, u32, bool, u32)>(K::Place(id))? else {
            return Ok(None);
        };
        Ok(Some(match kind {
            0 => Place::Contained {
                container: a,
                slot: b,
                pack_slot: c,
                equipped: d,
            },
            1 => Place::World { cell: a },
            2 => Place::Removed,
            _ => return Err(Error::Corrupt("placement")),
        }))
    }
    pub fn item_location(&self, id: u32) -> Result<Option<ItemLocation>, Error> {
        Ok(match self.item_place(id)? {
            Some(Place::Contained {
                container, slot, ..
            }) => Some(ItemLocation { container, slot }),
            _ => None,
        })
    }
    pub(super) fn detach(&mut self, id: u32) -> Result<(), Error> {
        match self.item_place(id)? {
            Some(Place::Contained {
                container,
                slot,
                pack_slot,
                equipped,
            }) => {
                self.remove(K::Child(container, id));
                self.remove(K::Slot(container, slot, pack_slot, equipped));
            }
            Some(Place::World { cell }) => self.remove(K::World(cell, id)),
            _ => {}
        }
        self.remove(K::Place(id));
        Ok(())
    }
    pub(super) fn attach(&mut self, id: u32, p: Place) -> Result<(), Error> {
        let v = match p {
            Place::Contained {
                container,
                slot,
                pack_slot,
                equipped,
            } => {
                let key = K::Slot(container, slot, pack_slot, equipped);
                if self.raw(&key).is_some()
                    || container == 0
                    || container == id
                    || pack_slot && equipped != 0
                {
                    return Err(Error::OwnershipConflict);
                }
                self.put(key, id)?;
                self.put(K::Child(container, id), ())?;
                (0u8, container, slot, pack_slot, equipped)
            }
            Place::World { cell } => {
                self.put(K::World(cell, id), ())?;
                (1, cell, 0, false, 0)
            }
            Place::Removed => (2, 0, 0, false, 0),
        };
        self.put(K::Place(id), v)
    }
    pub(super) fn children(&self, id: u32, n: usize) -> Vec<u32> {
        self.keys(K::Child(id, 0), K::Child(id, u32::MAX), n)
            .into_iter()
            .filter_map(|k| {
                if let K::Child(_, child) = k {
                    Some(child)
                } else {
                    None
                }
            })
            .collect()
    }
    pub(super) fn check_participants(
        &self,
        ids: &BTreeSet<u32>,
        leases: &[CharacterLease],
    ) -> Result<(), Error> {
        let found = self.character_leases(&ids.iter().copied().collect::<Vec<_>>())?;
        let mut requested = leases.to_vec();
        requested.sort_by_key(|l| l.character_id);
        if found != requested
            || leases
                .iter()
                .any(|l| !matches!(l.state, OwnershipState::Online | OwnershipState::Offline))
        {
            return Err(Error::OwnershipConflict);
        }
        Ok(())
    }
    pub(super) fn root(&self, mut id: u32, participants: &BTreeSet<u32>) -> Result<u32, Error> {
        for _ in 0..64 {
            if !participants.contains(&id) {
                return Err(Error::Invalid("missing ancestor"));
            }
            match self.item_location(id)? {
                Some(l) => id = l.container,
                None => return Ok(id),
            }
        }
        Err(Error::Invalid("containment cycle or depth"))
    }
    pub(super) fn check_path(&self, id: u32, participants: &BTreeSet<u32>) -> Result<(), Error> {
        let root = self.root(id, participants)?;
        if let Some((_, Some(owner), _)) = self.get::<(u32, Option<u32>, u64)>(K::Dwelling(root))?
            && !participants.contains(&owner)
        {
            return Err(Error::Invalid("unreserved housing owner"));
        }
        Ok(())
    }
    pub(super) fn forest(
        &self,
        roots: Vec<u32>,
        depth: u16,
        limits: InventoryLoadLimits,
        descend: bool,
    ) -> Result<Vec<LocatedSnapshot>, Error> {
        if roots.len() > limits.max_items
            || limits.max_items > 4096
            || !(1..=64).contains(&limits.max_depth)
            || limits.max_total_bytes > 64 << 20
        {
            return Err(Error::Invalid("forest bounds"));
        }
        let mut queue: VecDeque<_> = roots.into_iter().map(|id| (id, depth)).collect();
        let mut seen = BTreeSet::new();
        let mut total = 0usize;
        let mut result = Vec::new();
        while let Some((id, depth)) = queue.pop_front() {
            if usize::from(depth) > limits.max_depth || !seen.insert(id) {
                return Err(Error::Invalid("tree depth"));
            }
            let aggregate = self.aggregate(id)?;
            total = total
                .checked_add(aggregate.bytes.len())
                .filter(|t| *t <= limits.max_total_bytes)
                .ok_or(Error::Invalid("forest bytes"))?;
            let placement = self.item_place(id)?.ok_or(Error::Corrupt("placement"))?;
            result.push(LocatedSnapshot {
                aggregate,
                placement,
                depth,
            });
            if descend {
                let left = limits.max_items - result.len() - queue.len();
                let children = self.children(id, left + 1);
                if children.len() > left {
                    return Err(Error::Invalid("inventory count"));
                }
                queue.extend(children.into_iter().map(|child| (child, depth + 1)));
            }
        }
        Ok(result)
    }
    pub fn load_character_inventory(
        &self,
        l: CharacterLease,
        limits: InventoryLoadLimits,
    ) -> Result<LoadedInventory, Error> {
        if l.state != OwnershipState::Loading || limits.max_items > 1024 {
            return Err(Error::Invalid("loading lease"));
        }
        self.check_lease(l)?;
        let items = self.inventory_tree(l.character_id, limits)?;
        Ok(LoadedInventory { lease: l, items })
    }
    pub(super) fn inventory_tree(
        &self,
        root: u32,
        limits: InventoryLoadLimits,
    ) -> Result<Vec<StoredInventoryItem>, Error> {
        if limits.max_items > 4096 {
            return Err(Error::Invalid("item count"));
        }
        let mut items = Vec::new();
        for row in self.forest(self.children(root, limits.max_items + 1), 1, limits, true)? {
            let Place::Contained {
                container,
                slot,
                pack_slot,
                equipped,
            } = row.placement
            else {
                return Err(Error::Corrupt("contained item"));
            };
            items.push(StoredInventoryItem {
                identity: self.identity(row.aggregate.object_id)?,
                aggregate: row.aggregate,
                depth: row.depth,
                location: ItemLocation { container, slot },
                pack_slot,
                equipped,
            });
        }
        items.sort_by_key(|i| {
            (
                i.depth,
                i.location.container,
                i.pack_slot,
                i.location.slot,
                i.aggregate.object_id,
            )
        });
        Ok(items)
    }
    fn world_roots(&self, cells: &[u32], limit: usize) -> Result<Vec<u32>, Error> {
        if limit > 4096
            || cells.is_empty()
            || cells.len() > 1024
            || cells.contains(&0)
            || cells.iter().collect::<BTreeSet<_>>().len() != cells.len()
        {
            return Err(Error::Invalid("cell bounds"));
        }
        let mut ids = Vec::new();
        for &cell in cells {
            for k in self.keys(
                K::World(cell, 0),
                K::World(cell, u32::MAX),
                limit + 1 - ids.len(),
            ) {
                if let K::World(_, id) = k {
                    ids.push(id)
                }
            }
            if ids.len() > limit {
                return Err(Error::Invalid("cell count"));
            }
        }
        ids.sort_unstable();
        Ok(ids)
    }
    pub fn load_world_item_trees(
        &self,
        cells: &[u32],
        limits: InventoryLoadLimits,
    ) -> Result<Vec<LocatedSnapshot>, Error> {
        self.forest(self.world_roots(cells, limits.max_items)?, 0, limits, true)
    }
    pub fn load_world_items(
        &self,
        cell: u32,
        max_items: usize,
        max_bytes: usize,
    ) -> Result<Vec<StoredAggregate>, Error> {
        Ok(self
            .forest(
                self.world_roots(&[cell], max_items)?,
                0,
                InventoryLoadLimits {
                    max_items,
                    max_total_bytes: max_bytes,
                    max_depth: 1,
                },
                false,
            )?
            .into_iter()
            .map(|r| r.aggregate)
            .collect())
    }
    pub fn inventory_operation(
        &mut self,
        op: &InventoryOperation,
    ) -> Result<OperationOutcome, Error> {
        self.stage(|tx| {
            let ids = validate(op)?;
            if tx.receipted(&op.operation_id, fingerprint(op))? {
                return Ok(OperationOutcome::AlreadyCommitted);
            }
            tx.check_participants(&ids, &op.leases)?;
            for &id in &ids {
                tx.check_path(id, &ids)?;
            }
            let mut flags = Vec::with_capacity(op.transfers.len());
            for t in &op.transfers {
                if tx.raw(&K::ExplicitPlace(t.item)).is_some() {
                    return Err(Error::Invalid(
                        "V2 items require explicit placement transaction",
                    ));
                }
                if tx.item_location(t.item)? != t.expected || tx.raw(&K::Lease(t.item)).is_some() {
                    return Err(Error::Conflict(t.item));
                }
                flags.push(match tx.item_place(t.item)? {
                    Some(Place::Contained {
                        pack_slot,
                        equipped,
                        ..
                    }) => (pack_slot, equipped),
                    None => (false, 0),
                    _ => return Err(Error::OwnershipConflict),
                });
            }
            // Check the old item metadata before unlinking. All slots must be
            // vacated together so two participants can swap occupied slots.
            let acks = tx.write_rows(&op.snapshots)?;
            for t in &op.transfers {
                tx.detach(t.item)?;
            }
            for (t, (pack_slot, equipped)) in op.transfers.iter().zip(flags) {
                if let Some(l) = t.destination {
                    tx.attach(
                        t.item,
                        Place::Contained {
                            container: l.container,
                            slot: l.slot,
                            pack_slot,
                            equipped,
                        },
                    )?;
                }
            }
            for &id in &ids {
                tx.check_path(id, &ids)?;
            }
            Ok(OperationOutcome::Committed(acks))
        })
    }
}

pub(crate) fn dto_place(place: &ItemPlacementV2) -> Place {
    match place {
        ItemPlacementV2::Contained {
            container,
            slot,
            pack_slot,
            equipped,
        } => Place::Contained {
            container: *container,
            slot: *slot,
            pack_slot: *pack_slot,
            equipped: *equipped,
        },
        ItemPlacementV2::World(p) => Place::World {
            cell: p.obj_cell_id,
        },
        ItemPlacementV2::Removed => Place::Removed,
    }
}
pub(crate) fn decode_placed_snapshot(bytes: &[u8]) -> Result<(u32, ItemPlacementV2), Error> {
    let info = bace_storage_codec::inspect(
        bytes,
        bace_storage_codec::CodecLimits {
            max_payload_bytes: 2 * 1024 * 1024,
        },
    )
    .map_err(|_| Error::Invalid("placed snapshot envelope"))?;
    match (info.kind, info.schema_version) {
        (101, 5) => {
            let value = bace_storage_codec::ItemSaveV5::decode(bytes)
                .map_err(|_| Error::Invalid("placed item V5 snapshot"))?;
            Ok((
                value.entity.object_id,
                value.previous.previous.previous.placement,
            ))
        }
        (101, 4) => {
            let value = bace_storage_codec::ItemSaveV4::decode(bytes)
                .map_err(|_| Error::Invalid("placed item V4 snapshot"))?;
            Ok((value.entity.object_id, value.previous.previous.placement))
        }
        (101, 3) => {
            let value = bace_storage_codec::ItemSaveV3::decode(bytes)
                .map_err(|_| Error::Invalid("placed item V3 snapshot"))?;
            Ok((value.entity.object_id, value.previous.placement))
        }
        (102, 5) => {
            let value = bace_storage_codec::CorpseSaveV5::decode(bytes)
                .map_err(|_| Error::Invalid("placed corpse V5 snapshot"))?;
            Ok((
                value.corpse.entity.object_id,
                value.previous.previous.previous.placement,
            ))
        }
        (102, 4) => {
            let value = bace_storage_codec::CorpseSaveV4::decode(bytes)
                .map_err(|_| Error::Invalid("placed corpse V4 snapshot"))?;
            Ok((
                value.corpse.entity.object_id,
                value.previous.previous.placement,
            ))
        }
        (102, 3) => {
            let value = bace_storage_codec::CorpseSaveV3::decode(bytes)
                .map_err(|_| Error::Invalid("placed corpse V3 snapshot"))?;
            Ok((value.corpse.entity.object_id, value.previous.placement))
        }
        (101, 2) => {
            let value =
                ItemSaveV2::decode(bytes).map_err(|_| Error::Invalid("placed item V2 snapshot"))?;
            Ok((value.entity.object_id, value.placement))
        }
        (102, 2) => {
            let value = bace_storage_codec::CorpseSaveV2::decode(bytes)
                .map_err(|_| Error::Invalid("placed corpse V2 snapshot"))?;
            Ok((value.corpse.entity.object_id, value.placement))
        }
        _ => Err(Error::Invalid(
            "placed snapshot needs explicit item/corpse V2 migration",
        )),
    }
}

fn validate(operation: &InventoryOperation) -> Result<BTreeSet<u32>, Error> {
    super::saves::validate(&operation.snapshots)?;
    if operation.operation_id.is_empty()
        || operation.operation_id.len() > 128
        || operation.transfers.len() > 1024
        || operation.leases.len() > 1024
    {
        return Err(Error::Invalid("inventory operation bounds"));
    }
    let participants: BTreeSet<_> = operation.snapshots.iter().map(|s| s.object_id).collect();
    let mut leases = BTreeSet::new();
    for lease in &operation.leases {
        if !matches!(
            lease.state,
            OwnershipState::Online | OwnershipState::Offline
        ) || lease.epoch < 0
            || !participants.contains(&lease.character_id)
            || !leases.insert(lease.character_id)
        {
            return Err(Error::OwnershipConflict);
        }
    }
    let mut items = BTreeSet::new();
    for transfer in &operation.transfers {
        if !items.insert(transfer.item)
            || !participants.contains(&transfer.item)
            || transfer.expected == transfer.destination
        {
            return Err(Error::Invalid(
                "duplicate, absent or unchanged transferred item",
            ));
        }
        for place in [transfer.expected, transfer.destination]
            .into_iter()
            .flatten()
        {
            if place.container == transfer.item || !participants.contains(&place.container) {
                return Err(Error::Invalid("unreserved transfer participant"));
            }
        }
    }
    Ok(participants)
}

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
