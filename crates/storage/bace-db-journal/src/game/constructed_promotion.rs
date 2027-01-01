use super::{Error, Transaction};
use bace_persistence::{
    ConstructedCreaturePromotionOperation, OperationOutcome, PlacementOperation, SaveSnapshot,
};
use bace_storage_codec::{CodecLimits, ItemSaveV5};
use std::collections::{BTreeMap, BTreeSet};

impl Transaction<'_> {
    pub fn constructed_creature_promotion(
        &mut self,
        operation: &ConstructedCreaturePromotionOperation,
    ) -> Result<OperationOutcome, Error> {
        self.stage(|tx| {
            super::placements::execute_constructed_promotion(
                tx,
                &operation.inventory,
                operation.world_epoch,
                &operation.creature_roots,
            )
        })
    }
}

pub(crate) fn fresh_roots(operation: &PlacementOperation) -> Result<BTreeSet<u32>, Error> {
    let mut roots = BTreeSet::new();
    for snapshot in &operation.snapshots {
        if snapshot.expected_version != 0
            || snapshot.bytes.len() < 16
            || !snapshot.bytes.starts_with(b"ACERBIN\0")
            || u16::from_le_bytes([snapshot.bytes[10], snapshot.bytes[11]]) != 101
            || u16::from_le_bytes([snapshot.bytes[12], snapshot.bytes[13]]) != 5
        {
            continue;
        }
        let info = bace_storage_codec::inspect(
            &snapshot.bytes,
            CodecLimits {
                max_payload_bytes: 17 * 1024 * 1024,
            },
        )
        .map_err(|_| Error::Invalid("promotion snapshot envelope"))?;
        if (info.kind, info.schema_version) != (101, 5) {
            continue;
        }
        let item =
            ItemSaveV5::decode(&snapshot.bytes).map_err(|_| Error::Invalid("promotion item V5"))?;
        if item.construction.is_some() {
            if item.entity.object_id != snapshot.object_id {
                return Err(Error::Invalid("promotion creature identity"));
            }
            roots.insert(snapshot.object_id);
        }
    }
    Ok(roots)
}

pub(crate) fn validate_request(
    operation: &PlacementOperation,
    roots: &[u32],
    fresh: &BTreeSet<u32>,
) -> Result<(), Error> {
    if roots.is_empty() || roots.len() > 128 || roots.contains(&0) {
        return Err(Error::Invalid("promotion creature roots"));
    }
    let requested: BTreeSet<_> = roots.iter().copied().collect();
    if requested.len() != roots.len() || &requested != fresh {
        return Err(Error::Invalid("promotion root set"));
    }
    for root in roots {
        if !operation.changes.iter().any(|change| {
            change.item == *root
                && change.expected.is_none()
                && change.destination != bace_persistence::DurableItemPlace::Removed
        }) {
            return Err(Error::Invalid("promotion root fresh placement"));
        }
    }
    Ok(())
}

pub(crate) fn validate_committed_forest(
    tx: &mut Transaction<'_>,
    operation: &PlacementOperation,
    roots: &[u32],
) -> Result<(), Error> {
    let snapshots: BTreeMap<u32, &SaveSnapshot> = operation
        .snapshots
        .iter()
        .map(|snapshot| (snapshot.object_id, snapshot))
        .collect();
    let changes: BTreeSet<u32> = operation
        .changes
        .iter()
        .filter(|change| change.expected.is_none())
        .map(|change| change.item)
        .collect();
    let root_set: BTreeSet<u32> = roots.iter().copied().collect();
    let mut frontier: Vec<i64> = roots.iter().map(|id| i64::from(*id)).collect();
    let mut seen = root_set.clone();
    let mut members = BTreeMap::<u32, (u32, u32)>::new();

    for _ in 0..64 {
        if frontier.is_empty() {
            break;
        }
        let mut rows = Vec::new();
        for &id in &frontier {
            for child in tx.children(id as u32, 1025) {
                if rows.len() == 1024 {
                    return Err(Error::Invalid("promotion forest capacity"));
                }
                rows.push(child)
            }
        }
        frontier.clear();
        for id in rows {
            let Some(bace_persistence::DurableItemPlace::Contained {
                container: parent,
                equipped,
                ..
            }) = tx.item_place(id)?
            else {
                return Err(Error::OwnershipConflict);
            };
            let snapshot = snapshots
                .get(&id)
                .ok_or(Error::Invalid("promotion child snapshot missing"))?;
            let item = ItemSaveV5::decode(&snapshot.bytes)
                .map_err(|_| Error::Invalid("promotion child requires item V5"))?;
            if snapshot.expected_version != 0
                || !changes.contains(&id)
                || item.entity.object_id != id
                || !matches!(item.previous.previous.previous.placement, bace_storage_codec::ItemPlacementV2::Contained { container, equipped: location, .. } if container == parent && location == equipped)
                || members.insert(id, (parent, equipped)).is_some()
            {
                return Err(Error::Invalid("promotion child receipt or placement"));
            }
            if seen.insert(id) {
                frontier.push(i64::from(id));
            }
        }
        if members.len() > 1024 {
            return Err(Error::Invalid("promotion forest capacity"));
        }
    }
    if !frontier.is_empty() {
        return Err(Error::Invalid("promotion forest depth"));
    }
    for root in roots {
        let snapshot = snapshots
            .get(root)
            .ok_or(Error::Invalid("promotion root snapshot missing"))?;
        let item = ItemSaveV5::decode(&snapshot.bytes)
            .map_err(|_| Error::Invalid("promotion root requires item V5"))?;
        let construction = item
            .construction
            .as_ref()
            .ok_or(Error::Invalid("promotion construction missing"))?;
        let owned: BTreeSet<u32> = members
            .keys()
            .copied()
            .filter(|id| belongs_to(*id, *root, &root_set, &members))
            .collect();
        let physical: BTreeSet<u32> = members
            .keys()
            .copied()
            .filter(|id| physical_descendant(*id, *root, &members))
            .collect();
        if owned.len() > 1023 || physical.len() > 1023 {
            return Err(Error::Invalid("promotion creature capacity"));
        }
        let actual_equipment: BTreeSet<_> = owned
            .iter()
            .copied()
            .filter(|id| {
                members
                    .get(id)
                    .is_some_and(|(parent, equipped)| *parent == *root && *equipped != 0)
            })
            .collect();
        let ordered_equipment: BTreeSet<_> = construction.equipment_order.iter().copied().collect();
        let misplaced_equipment = owned.iter().any(|id| {
            members
                .get(id)
                .is_some_and(|(parent, equipped)| *parent != *root && *equipped != 0)
        });
        if actual_equipment != ordered_equipment
            || misplaced_equipment
            || construction.death_roster.iter().any(|row| {
                // The outer creature may drop a contained Creature root as
                // one source-selected child. Its nested equipment still has
                // the inner creature's exclusive construction owner.
                !(owned.contains(&row.entity)
                    || root_set.contains(&row.entity)
                        && members.get(&row.entity).is_some_and(|(parent, _)| {
                            *parent == *root || belongs_to(*parent, *root, &root_set, &members)
                        }))
                    || members.get(&row.entity).map(|(parent, _)| *parent)
                        != Some(row.parent.unwrap_or(*root))
            })
        {
            return Err(Error::Invalid("promotion equipment or death roster graph"));
        }
    }
    Ok(())
}

fn physical_descendant(id: u32, root: u32, members: &BTreeMap<u32, (u32, u32)>) -> bool {
    let mut current = id;
    for _ in 0..64 {
        if current == root {
            return id != root;
        }
        let Some((parent, _)) = members.get(&current) else {
            return false;
        };
        current = *parent;
    }
    false
}

fn belongs_to(
    id: u32,
    root: u32,
    roots: &BTreeSet<u32>,
    members: &BTreeMap<u32, (u32, u32)>,
) -> bool {
    let mut current = id;
    for _ in 0..64 {
        if current == root {
            return true;
        }
        if roots.contains(&current) {
            return false;
        }
        let Some((parent, _)) = members.get(&current) else {
            return false;
        };
        current = *parent;
    }
    false
}
