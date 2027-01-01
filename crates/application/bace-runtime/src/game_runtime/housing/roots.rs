//! Linked hooks and storage have ordinary immutable static identities. Install
//! their empty world rows once before admission, so even the first deposit has
//! an existing parent and subsequent loads discover all of its descendants.
use crate::region_unload_saves::RegionItemSource;
use bace_db_sqlite::SqliteStore;
use bace_persistence::{
    DurableItemPlace, OperationOutcome, PlacementChange, PlacementOperation, SaveSnapshot,
    WorldPlacementOperation,
};
use bace_storage_codec::{ItemPlacementV2, ItemSaveV2, ItemSaveV3, ItemSaveV4, ItemSaveV5};
use std::collections::BTreeMap;

pub(crate) async fn bootstrap_container_roots(
    store: &SqliteStore,
    epoch: u64,
    sources: &mut BTreeMap<u32, RegionItemSource>,
) -> Result<(), String> {
    let mut snapshots = Vec::new();
    let mut changes = Vec::new();
    let mut bytes = 0usize;
    for (&id, source) in sources.iter() {
        let item = &source.item;
        if item.persisted_version != 0
            || !(0x7000_0000..0x8000_0000).contains(&id)
            || !matches!(item.entity.state.weenie_type, 56 | 57)
        {
            continue;
        }
        let Some(ItemPlacementV2::World(position)) = &item.placement else {
            return Err("authored housing container has no world placement".into());
        };
        if item.entity.object_id != id
            || item.entity.mutation_revision != 1
            || source.corpse.is_some()
            || item.construction.is_some()
            || item.source_destination.is_some()
            || !item.enchantments.is_empty()
            || snapshots.len() >= 1024
        {
            return Err("invalid initial housing container".into());
        }
        let saved = ItemSaveV5 {
            previous: ItemSaveV4 {
                previous: ItemSaveV3 {
                    previous: ItemSaveV2 {
                        entity: item.entity.clone(),
                        placement: ItemPlacementV2::World(position.clone()),
                    },
                    enchantments: vec![],
                },
                construction: None,
            },
            source_destination: None,
        };
        let payload = saved.encode().map_err(|e| e.to_string())?;
        bytes = bytes
            .checked_add(payload.len())
            .filter(|n| *n <= 64 * 1024 * 1024)
            .ok_or("housing root byte capacity")?;
        snapshots.push(SaveSnapshot {
            object_id: id,
            mutation_revision: 1,
            expected_version: 0,
            bytes: payload,
        });
        changes.push(PlacementChange {
            item: id,
            expected: None,
            destination: DurableItemPlace::World {
                cell: position.obj_cell_id,
            },
        });
    }
    let Some(first) = snapshots.first() else {
        return Ok(());
    };
    let operation = WorldPlacementOperation {
        world_epoch: epoch,
        inventory: PlacementOperation {
            operation_id: format!(
                "house-containers:{epoch}:{}:{}",
                first.object_id,
                snapshots.len()
            ),
            participants: snapshots.iter().map(|s| s.object_id).collect(),
            snapshots,
            changes,
            leases: vec![],
            storage_views: vec![],
        },
    };
    let rows = &operation.inventory.snapshots;
    match store.world_placement_operation(&operation).await {
        Ok(OperationOutcome::Committed(acks)) => {
            if acks.len() != rows.len()
                || rows.iter().any(|row| {
                    !acks.iter().any(|ack| {
                        ack.object_id == row.object_id
                            && ack.persisted_version == 1
                            && ack.mutation_revision == 1
                    })
                })
            {
                return Err("initial house container receipt mismatch".into());
            }
        }
        other => {
            // Resolve an uncertain write before any retry. A competing write
            // requires a cold reload of the complete tree, even if the root
            // payload appears unchanged.
            if !matches!(other, Ok(OperationOutcome::AlreadyCommitted))
                && store
                    .resolve_operation(&operation.inventory.operation_id)
                    .await
                    .map_err(|e| e.to_string())?
                    .is_none()
            {
                return Err(format!("house container creation: {other:?}"));
            }
            for (row, change) in rows.iter().zip(&operation.inventory.changes) {
                let current = store
                    .load(row.object_id)
                    .await
                    .map_err(|e| e.to_string())?
                    .ok_or("missing committed house container")?;
                if current.persisted_version != 1
                    || current.bytes != row.bytes
                    || store
                        .item_place(row.object_id)
                        .await
                        .map_err(|e| e.to_string())?
                        != Some(change.destination)
                {
                    return Err("stale house container bootstrap".into());
                }
            }
        }
    }
    for row in rows {
        sources
            .get_mut(&row.object_id)
            .expect("staged housing source")
            .item
            .persisted_version = 1;
    }
    Ok(())
}
