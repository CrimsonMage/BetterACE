use super::{Error, Key as K, Transaction};
use bace_persistence::{
    DurableItemPlace, OperationOutcome, SaveAck, StoredVendorSource, StoredVendorState,
    StoredVendorStock, StoredVendorStockForest, StoredVendorStockItem, VendorStockOperation,
    VendorStockWrite,
};
use bace_storage_codec::VendorStockSaveV1;
use std::collections::{BTreeMap, BTreeSet};

impl Transaction<'_> {
    /// Read a single exact durable vendor source and world placement. Runtime
    /// still checks the active accepted source revision/hash before Use.
    pub fn load_vendor_source(
        &mut self,
        vendor_object_id: u32,
    ) -> Result<Option<StoredVendorSource>, Error> {
        self.stage(|tx|{
        let Some(DurableItemPlace::World { cell }) = tx.item_place(vendor_object_id)? else {
            return Ok(None);
        };
        let aggregate = tx.aggregate(vendor_object_id)?;
        let bytes = &aggregate.bytes;
        let source = bace_storage_codec::ItemSaveV5::decode(bytes)
            .map_err(|_| Error::Invalid("vendor source requires item V5"))?;
        if source.entity.object_id != vendor_object_id
            || !matches!(source.previous.previous.previous.placement, bace_storage_codec::ItemPlacementV2::World(ref position) if position.obj_cell_id == cell)
        {
            return Err(Error::Invalid("vendor source world identity"));
        }

        Ok(Some(StoredVendorSource { aggregate, cell }))

})
    }
    pub fn load_vendor_state(
        &mut self,
        vendor_object_id: u32,
    ) -> Result<Option<StoredVendorState>, Error> {
        self.stage(|tx| {
            let source = tx.load_vendor_source(vendor_object_id)?;
            let forest = tx.load_vendor_stock_forest(vendor_object_id)?;
            let state = match source {
                Some(source) => Some(StoredVendorState { source, forest }),
                None if forest.is_none() => None,
                None => return Err(Error::Invalid("vendor stock missing world source")),
            };

            Ok(state)
        })
    }
    pub fn load_vendor_stock(
        &mut self,
        vendor_object_id: u32,
    ) -> Result<Option<StoredVendorStock>, Error> {
        self.stage(|tx| {
            let Some((persisted_version, bytes)) =
                tx.get::<(i64, Vec<u8>)>(K::Vendor(vendor_object_id))?
            else {
                return Ok(None);
            };
            let marker =
                VendorStockSaveV1::decode(&bytes).map_err(|_| Error::Corrupt("vendor marker"))?;
            if marker.vendor_object_id != vendor_object_id {
                return Err(Error::Corrupt("vendor identity"));
            }
            Ok(Some(StoredVendorStock {
                vendor_object_id,
                marker_object_id: marker.marker_object_id,
                persisted_version,
                bytes,
            }))
        })
    }
    pub fn load_vendor_stock_forest(
        &mut self,
        id: u32,
    ) -> Result<Option<StoredVendorStockForest>, Error> {
        self.stage(|tx| {
            let Some(stored) = tx.load_vendor_stock(id)? else {
                return Ok(None);
            };
            forest(tx, stored)
        })
    }
    pub fn vendor_stock_operation(
        &mut self,
        operation: &VendorStockOperation,
    ) -> Result<OperationOutcome, Error> {
        self.stage(|tx| {
            super::placements::execute_vendor(
                tx,
                &operation.inventory,
                operation.world_epoch,
                operation.vendor_expected_version,
                &operation.marker,
            )
        })
    }
}

fn forest(
    tx: &Transaction<'_>,
    stored_marker: StoredVendorStock,
) -> Result<Option<StoredVendorStockForest>, Error> {
    let vendor_object_id = stored_marker.vendor_object_id;
    let marker = VendorStockSaveV1::decode(&stored_marker.bytes)
        .map_err(|_| Error::Invalid("vendor marker"))?;
    let ids: Vec<i64> = marker
        .defaults
        .iter()
        .map(|entry| (entry.root, &entry.child_ids))
        .chain(
            marker
                .unique
                .iter()
                .map(|entry| (entry.root, &entry.child_ids)),
        )
        .flat_map(|(root, children)| std::iter::once(root).chain(children.iter().copied()))
        .map(i64::from)
        .collect();
    if ids.is_empty() {
        return Ok(Some(StoredVendorStockForest {
            marker: stored_marker,
            items: Vec::new(),
        }));
    }

    let mut located = BTreeMap::new();
    let mut total = 0;
    for &raw in &ids {
        let id = raw as u32;
        let aggregate = tx.aggregate(id)?;
        total += aggregate.bytes.len();
        if total > 64 << 20 {
            return Err(Error::Invalid("vendor stock capacity"));
        }
        let placement = tx.item_place(id)?.ok_or(Error::OwnershipConflict)?;
        let bytes = &aggregate.bytes;
        let item = bace_storage_codec::ItemSaveV5::decode(bytes)
            .map_err(|_| Error::Invalid("vendor stock item V5 payload"))?;
        if item.entity.object_id != id
            || super::inventory::dto_place(&item.previous.previous.previous.placement) != placement
        {
            return Err(Error::Invalid("vendor stock item identity"));
        }

        located.insert(
            id,
            StoredVendorStockItem {
                aggregate,
                placement,
            },
        );
    }
    let mut items = Vec::with_capacity(ids.len());
    for (root, children) in marker
        .defaults
        .iter()
        .map(|entry| (entry.root, &entry.child_ids))
        .chain(
            marker
                .unique
                .iter()
                .map(|entry| (entry.root, &entry.child_ids)),
        )
    {
        let root_item = located
            .remove(&root)
            .ok_or(Error::Invalid("vendor stock missing root"))?;
        if !matches!(root_item.placement, DurableItemPlace::Contained { container, .. } if container == vendor_object_id)
        {
            return Err(Error::Invalid("vendor stock root owner"));
        }
        items.push(root_item);
        let mut accepted = BTreeSet::from([root]);
        for child in children {
            let item = located
                .remove(child)
                .ok_or(Error::Invalid("vendor stock missing child"))?;
            if !matches!(item.placement, DurableItemPlace::Contained { container, .. } if accepted.contains(&container))
            {
                return Err(Error::Invalid("vendor stock child ancestry"));
            }
            accepted.insert(*child);
            items.push(item);
        }
    }
    if !located.is_empty() {
        return Err(Error::Invalid("vendor stock extra item"));
    }
    Ok(Some(StoredVendorStockForest {
        marker: stored_marker,
        items,
    }))
}
pub(crate) fn validate(
    write: &VendorStockWrite,
    operation: &bace_persistence::PlacementOperation,
) -> Result<VendorStockSaveV1, Error> {
    let marker = VendorStockSaveV1::decode(&write.bytes)
        .map_err(|_| Error::Invalid("vendor marker payload"))?;
    if write.marker_object_id != marker.marker_object_id
        || write.expected_version < 0
        || write.expected_version == i64::MAX
        || write.mutation_revision == 0
        || marker.stock_revision <= write.expected_stock_revision
        || marker.stock_revision > i64::MAX as u64
        || marker.source_revision > i64::MAX as u64
        || write.expected_version == 0 && write.expected_stock_revision != 0
        || write.expected_version != 0 && write.expected_stock_revision == 0
        || !operation.participants.contains(&marker.marker_object_id)
        || !operation.participants.contains(&marker.vendor_object_id)
        || operation
            .snapshots
            .iter()
            .any(|s| s.object_id == marker.marker_object_id)
        || operation
            .changes
            .iter()
            .any(|c| c.item == marker.marker_object_id)
    {
        return Err(Error::Invalid("vendor marker CAS or participants"));
    }
    Ok(marker)
}

pub(crate) fn apply(
    tx: &mut Transaction<'_>,
    write: &VendorStockWrite,
    marker: &VendorStockSaveV1,
) -> Result<SaveAck, Error> {
    let id = marker.vendor_object_id;
    let key = K::VendorMarker(marker.marker_object_id);
    if let Some(stored) = tx.load_vendor_stock(id)? {
        let before =
            VendorStockSaveV1::decode(&stored.bytes).map_err(|_| Error::Corrupt("vendor"))?;
        if stored.persisted_version != write.expected_version
            || before.stock_revision != write.expected_stock_revision
            || before.marker_object_id != marker.marker_object_id
            || before.source_hash != marker.source_hash
            || before.source_revision != marker.source_revision
        {
            return Err(Error::Conflict(marker.marker_object_id));
        }
    } else {
        if write.expected_version != 0 {
            return Err(Error::Conflict(marker.marker_object_id));
        }
        if tx.version(marker.marker_object_id)? != 0 || tx.raw(&key).is_some() {
            return Err(Error::OwnershipConflict);
        }
        tx.put(key, id)?;
    }
    let version = write.expected_version.checked_add(1).ok_or(Error::Full)?;
    tx.put(K::Vendor(id), (version, &write.bytes))?;
    tx.load_vendor_stock_forest(id)?;
    Ok(SaveAck {
        object_id: marker.marker_object_id,
        mutation_revision: write.mutation_revision,
        persisted_version: version,
    })
}
