use super::{
    Error, Key as K, Transaction,
    inventory::{decode_placed_snapshot, dto_place},
};
use bace_persistence::StorageViewPurpose;
use bace_persistence::{
    DurableItemPlace as Place, HouseOwnershipChange, HousingOperation, OperationOutcome,
    OwnershipState, PlacementOperation, VendorStockWrite,
};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

#[derive(Default)]
struct PlacementExtensions<'a> {
    vendor: Option<(&'a VendorStockWrite, i64)>,
    promotion: Option<&'a [u32]>,
}
impl Transaction<'_> {
    pub fn placement_operation(
        &mut self,
        operation: &PlacementOperation,
    ) -> Result<OperationOutcome, Error> {
        self.stage(|tx| execute(tx, operation, None, None, None, None))
    }
    pub fn world_placement_operation(
        &mut self,
        operation: &bace_persistence::WorldPlacementOperation,
    ) -> Result<OperationOutcome, Error> {
        self.stage(|tx| {
            execute(
                tx,
                &operation.inventory,
                None,
                None,
                Some(operation.world_epoch),
                None,
            )
        })
    }
    pub fn housing_operation(
        &mut self,
        operation: &HousingOperation,
    ) -> Result<OperationOutcome, Error> {
        self.stage(|tx| {
            execute(
                tx,
                &operation.inventory,
                Some(operation.ownership),
                None,
                None,
                None,
            )
        })
    }
}
fn place_hash(hash: &mut Sha256, place: Option<Place>) {
    match place {
        None => hash.update([0]),
        Some(Place::Contained {
            container,
            slot,
            pack_slot,
            equipped,
        }) => {
            hash.update([1]);
            hash.update(container.to_le_bytes());
            hash.update(slot.to_le_bytes());
            hash.update([u8::from(pack_slot)]);
            hash.update(equipped.to_le_bytes());
        }
        Some(Place::World { cell }) => {
            hash.update([2]);
            hash.update(cell.to_le_bytes());
        }
        Some(Place::Removed) => hash.update([3]),
    }
}
fn fingerprint(operation: &PlacementOperation, house: Option<HouseOwnershipChange>) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"betterace-placement-operation-v2");
    let mut snapshots: Vec<_> = operation.snapshots.iter().collect();
    snapshots.sort_by_key(|s| s.object_id);
    for s in snapshots {
        h.update(s.object_id.to_le_bytes());
        h.update(s.mutation_revision.to_le_bytes());
        h.update(s.expected_version.to_le_bytes());
        h.update((s.bytes.len() as u64).to_le_bytes());
        h.update(&s.bytes);
    }
    let mut participants = operation.participants.clone();
    participants.sort_unstable();
    h.update((participants.len() as u64).to_le_bytes());
    for id in participants {
        h.update(id.to_le_bytes())
    }
    let mut leases = operation.leases.clone();
    leases.sort_by_key(|l| l.character_id);
    h.update((leases.len() as u64).to_le_bytes());
    for l in leases {
        h.update(l.character_id.to_le_bytes());
        h.update(l.epoch.to_le_bytes());
        h.update([u8::from(l.state == OwnershipState::Online)]);
    }
    let mut changes = operation.changes.clone();
    changes.sort_by_key(|c| c.item);
    h.update((changes.len() as u64).to_le_bytes());
    for c in changes {
        h.update(c.item.to_le_bytes());
        place_hash(&mut h, c.expected);
        place_hash(&mut h, Some(c.destination));
    }
    let mut views = operation.storage_views.clone();
    views.sort_by_key(|v| v.house);
    h.update((views.len() as u64).to_le_bytes());
    for v in views {
        h.update(v.actor.to_le_bytes());
        h.update(v.house.to_le_bytes());
        h.update(v.generation.to_le_bytes());
        // Preserve fingerprints for previously issued storage operations.
        match v.purpose {
            StorageViewPurpose::Storage => {}
            StorageViewPurpose::StaffStorage { account } => {
                h.update(b"staff-storage");
                h.update(account.to_le_bytes());
            }
            StorageViewPurpose::HouseRecall => h.update(b"house-recall"),
            StorageViewPurpose::AllegianceRecall { monarch } => {
                h.update(b"allegiance-recall");
                h.update(monarch.to_le_bytes());
            }
        }
    }
    if let Some(v) = house {
        h.update([1]);
        h.update(v.house.to_le_bytes());
        h.update(v.house_id.to_le_bytes());
        h.update(v.expected_owner.unwrap_or(0).to_le_bytes());
        h.update(v.expected_generation.to_le_bytes());
        h.update(v.owner.unwrap_or(0).to_le_bytes());
        h.update(v.generation.to_le_bytes());
    } else {
        h.update([0]);
    }
    h.finalize().into()
}
pub(crate) fn execute(
    store: &mut Transaction<'_>,
    operation: &PlacementOperation,
    house: Option<HouseOwnershipChange>,
    workflow: Option<&bace_persistence::NpcWorkflowUpdate>,
    world_epoch: Option<u64>,
    allegiance: Option<&bace_persistence::AllegianceOperation>,
) -> Result<OperationOutcome, Error> {
    execute_inner(
        store,
        operation,
        house,
        workflow,
        world_epoch,
        allegiance,
        PlacementExtensions::default(),
    )
}

pub(crate) fn execute_vendor(
    store: &mut Transaction<'_>,
    operation: &PlacementOperation,
    world_epoch: u64,
    vendor_expected_version: i64,
    marker: &VendorStockWrite,
) -> Result<OperationOutcome, Error> {
    execute_inner(
        store,
        operation,
        None,
        None,
        Some(world_epoch),
        None,
        PlacementExtensions {
            vendor: Some((marker, vendor_expected_version)),
            promotion: None,
        },
    )
}

pub(crate) fn execute_constructed_promotion(
    store: &mut Transaction<'_>,
    operation: &PlacementOperation,
    world_epoch: u64,
    roots: &[u32],
) -> Result<OperationOutcome, Error> {
    execute_inner(
        store,
        operation,
        None,
        None,
        Some(world_epoch),
        None,
        PlacementExtensions {
            vendor: None,
            promotion: Some(roots),
        },
    )
}

fn execute_inner(
    store: &mut Transaction<'_>,
    operation: &PlacementOperation,
    house: Option<HouseOwnershipChange>,
    workflow: Option<&bace_persistence::NpcWorkflowUpdate>,
    world_epoch: Option<u64>,
    allegiance: Option<&bace_persistence::AllegianceOperation>,
    extensions: PlacementExtensions<'_>,
) -> Result<OperationOutcome, Error> {
    let vendor = extensions.vendor;
    let promotion = extensions.promotion;
    if world_epoch.is_some_and(|epoch| epoch == 0 || epoch > i64::MAX as u64)
        || world_epoch.is_some() && workflow.is_some()
        || vendor.is_some()
            && (world_epoch.is_none()
                || house.is_some()
                || workflow.is_some()
                || allegiance.is_some()
                || promotion.is_some())
        || promotion.is_some()
            && (world_epoch.is_none()
                || house.is_some()
                || workflow.is_some()
                || allegiance.is_some())
    {
        return Err(Error::Invalid("world placement epoch"));
    }
    if !operation.snapshots.is_empty() || workflow.is_none() && vendor.is_none() {
        super::saves::validate(&operation.snapshots)?;
    }
    if let Some(update) = workflow {
        let saved = super::npc_workflow::validate(update)?;
        if !operation.participants.contains(&saved.source)
            || operation
                .snapshots
                .iter()
                .map(|s| s.bytes.len())
                .sum::<usize>()
                .checked_add(update.checkpoint.len())
                .is_none_or(|n| n > 64 * 1024 * 1024)
        {
            return Err(Error::Invalid("NPC stage participant/byte bounds"));
        }
    }
    if operation.operation_id.is_empty()
        || operation.operation_id.len() > 128
        || operation.participants.is_empty()
        || operation.participants.len() > 1024
        || operation.leases.len() > 1024
        || operation.changes.len() > 1024
        || operation.storage_views.len() > 64
    {
        return Err(Error::Invalid("placement operation bounds"));
    }
    let participants: BTreeSet<_> = operation.participants.iter().copied().collect();
    if participants.len() != operation.participants.len()
        || participants.contains(&0)
        || operation
            .snapshots
            .iter()
            .any(|s| !participants.contains(&s.object_id))
    {
        return Err(Error::Invalid("placement participants"));
    }
    validate_death_receipt_marker(operation, world_epoch)?;
    let vendor_marker = vendor
        .map(|(write, version)| {
            if version <= 0 {
                return Err(Error::Invalid("vendor source version"));
            }
            super::vendor_stock::validate(write, operation)
        })
        .transpose()?;
    let fresh_creatures = super::constructed_promotion::fresh_roots(operation)?;
    match promotion {
        Some(roots) => {
            super::constructed_promotion::validate_request(operation, roots, &fresh_creatures)?;
        }
        None if !fresh_creatures.is_empty() => {
            return Err(Error::Invalid(
                "fresh constructed Creature/Cow requires promotion operation",
            ));
        }
        None => {}
    }
    let mut ids = BTreeSet::new();
    for c in &operation.changes {
        if !ids.insert(c.item)
            || !participants.contains(&c.item)
            || !operation.snapshots.iter().any(|s| s.object_id == c.item)
        {
            return Err(Error::Invalid("placement changed item"));
        }
        for p in c.expected.into_iter().chain(std::iter::once(c.destination)) {
            if let Place::Contained {
                container,
                pack_slot,
                equipped,
                ..
            } = p
                && (container == c.item
                    || !participants.contains(&container)
                    || pack_slot && equipped != 0)
            {
                return Err(Error::Invalid("placement container"));
            }
            if let Place::World { cell: 0 } = p {
                return Err(Error::Invalid("placement cell"));
            }
        }
    }
    let mut leased = BTreeSet::new();
    for l in &operation.leases {
        if !participants.contains(&l.character_id)
            || !leased.insert(l.character_id)
            || l.epoch < 0
            || !matches!(l.state, OwnershipState::Online | OwnershipState::Offline)
        {
            return Err(Error::OwnershipConflict);
        }
    }
    if let Some(h) = house {
        if !participants.contains(&h.house)
            || h.house_id == 0
            || h.generation == 0
            || h.generation > i64::MAX as u64
            || h.expected_generation > i64::MAX as u64
            || !operation.snapshots.iter().any(|s| s.object_id == h.house)
        {
            return Err(Error::Invalid("housing transition"));
        }
        for owner in [h.expected_owner, h.owner].into_iter().flatten() {
            if !participants.contains(&owner) || !leased.contains(&owner) {
                return Err(Error::OwnershipConflict);
            }
        }
        if h.expected_owner != h.owner
            && h.generation
                != h.expected_generation
                    .checked_add(1)
                    .ok_or(Error::OwnershipConflict)?
        {
            return Err(Error::OwnershipConflict);
        }
    }
    if let Some(patch) = allegiance {
        super::allegiance::validate_ledger(patch, true)?;
        if patch.operation_id != operation.operation_id
            || !patch.players.is_empty()
            || patch
                .leases
                .iter()
                .any(|lease| !operation.leases.contains(lease))
        {
            return Err(Error::Invalid("composite allegiance participants"));
        }
        let size = operation
            .snapshots
            .iter()
            .map(|s| s.bytes.len())
            .sum::<usize>()
            .checked_add(
                patch
                    .nodes
                    .iter()
                    .chain(&patch.metadata)
                    .map(|w| w.bytes.as_ref().map_or(0, Vec::len))
                    .sum(),
            )
            .and_then(|n| n.checked_add(workflow.map_or(0, |w| w.checkpoint.len())))
            .ok_or(Error::Invalid("composite allegiance bytes"))?;
        if size > 64 * 1024 * 1024 {
            return Err(Error::Invalid("composite allegiance bytes"));
        }
    }
    let base_hash = fingerprint(operation, house);
    let base_hash = if let Some(patch) = allegiance {
        let mut h = Sha256::new();
        h.update(b"betterace-allegiance-placement-v1");
        h.update(base_hash);
        h.update(super::allegiance::fingerprint(patch));
        <[u8; 32]>::from(h.finalize())
    } else {
        base_hash
    };
    let hash = if let Some(update) = workflow {
        let mut h = Sha256::new();
        h.update(b"betterace-npc-stage-v1");
        h.update(base_hash);
        h.update(update.invocation);
        h.update(update.world_epoch.to_le_bytes());
        h.update(update.expected_version.to_le_bytes());
        h.update((update.checkpoint.len() as u64).to_le_bytes());
        h.update(&update.checkpoint);
        <[u8; 32]>::from(h.finalize())
    } else if let Some(epoch) = world_epoch {
        let mut h = Sha256::new();
        h.update(b"betterace-world-placement-v1");
        h.update(base_hash);
        h.update(epoch.to_le_bytes());
        <[u8; 32]>::from(h.finalize())
    } else {
        base_hash
    };
    let hash = if let Some((write, vendor_expected_version)) = vendor {
        let mut h = Sha256::new();
        h.update(b"betterace-vendor-stock-placement-v1");
        h.update(hash);
        h.update(vendor_expected_version.to_le_bytes());
        h.update(write.marker_object_id.to_le_bytes());
        h.update(write.expected_version.to_le_bytes());
        h.update(write.expected_stock_revision.to_le_bytes());
        h.update(write.mutation_revision.to_le_bytes());
        h.update((write.bytes.len() as u64).to_le_bytes());
        h.update(&write.bytes);
        <[u8; 32]>::from(h.finalize())
    } else {
        hash
    };
    let hash = if let Some(roots) = promotion {
        let mut h = Sha256::new();
        h.update(b"betterace-constructed-creature-promotion-v1");
        h.update(hash);
        h.update((roots.len() as u64).to_le_bytes());
        for root in roots {
            h.update(root.to_le_bytes());
        }
        <[u8; 32]>::from(h.finalize())
    } else {
        hash
    };

    let tx = store;
    if tx.receipted(&operation.operation_id, hash)? {
        return Ok(OperationOutcome::AlreadyCommitted);
    }
    if let Some(expected) = world_epoch.or_else(|| workflow.map(|w| w.world_epoch))
        && tx.epoch()? != expected
    {
        return Err(Error::OwnershipConflict);
    }
    if vendor.is_none()
        && participants
            .iter()
            .any(|&id| tx.raw(&K::VendorMarker(id)).is_some())
    {
        return Err(Error::OwnershipConflict);
    }
    if let (Some((_, version)), Some(marker)) = (vendor, vendor_marker.as_ref())
        && tx.version(marker.vendor_object_id)? != version
    {
        return Err(Error::Conflict(marker.vendor_object_id));
    }
    tx.check_participants(&participants, &operation.leases)?;
    let mut storage_roots = BTreeSet::new();
    for v in &operation.storage_views {
        // A dwelling recall reads ownership under this transaction without
        // reserving the monarch's inventory or requiring their session lease.
        if participants.contains(&v.house) != v.purpose.is_storage()
            || !leased.contains(&v.actor)
            || v.generation > i64::MAX as u64
        {
            return Err(Error::Invalid("storage view participant"));
        }

        let (_, owner, generation): (u32, Option<u32>, u64) = tx.required(K::Dwelling(v.house))?;
        let owner = owner
            .filter(|_| generation == v.generation)
            .ok_or(Error::OwnershipConflict)?;
        let actor_account = tx.housing_owner_identity(v.actor)?.0;
        let same_account = tx.housing_owner_identity(owner)?.0 == actor_account;
        let state = bace_storage_codec::HouseSaveV3::decode_migrate(&tx.aggregate(v.house)?.bytes)
            .map_err(|_| Error::Corrupt("house"))?;
        if state.owner_id != Some(owner)
            || state.entity.object_id != v.house
            || state.access_generation != v.generation
        {
            return Err(Error::OwnershipConflict);
        }
        if !v.purpose.is_storage() {
            if house.is_some() || workflow.is_some() || allegiance.is_some() || vendor.is_some() {
                return Err(Error::Invalid("mixed dwelling operation"));
            }
            super::recalls::verify(tx, operation, v, &state, same_account)?;
            continue;
        }
        let allows_storage = |id| {
            state
                .access
                .iter()
                .any(|a| a.player_id == id && a.permissions & 2 != 0)
        };
        if let StorageViewPurpose::StaffStorage { account } = v.purpose {
            // Recheck rank and account ownership under the same transaction as
            // the move. The staff view cannot grant access or edit the house.
            if operation.storage_views.len() != 1
                || operation.leases.len() != 1
                || operation.changes.is_empty()
                || operation.snapshots.iter().any(|s| s.object_id == v.house)
                || operation.changes.iter().any(|c| c.item == v.house)
            {
                return Err(Error::Invalid("staff storage participants"));
            }
            if actor_account != account || !tx.staff_storage_allowed(account)? {
                return Err(Error::OwnershipConflict);
            }
        } else if !same_account && !allows_storage(v.actor) {
            let monarch = state
                .entity
                .state
                .properties
                .instance_ids
                .iter()
                .find(|p| p.id == 26 && allows_storage(p.value))
                .ok_or(Error::OwnershipConflict)?
                .value;
            if !super::recalls::is_member(tx, v.actor, monarch)? {
                return Err(Error::OwnershipConflict);
            }
        }
        // A guest can move contents without a lease for the owner. This
        // exception never allows a guest to write the dwelling itself.
        if house.is_none()
            && !operation.snapshots.iter().any(|s| s.object_id == v.house)
            && !operation.changes.iter().any(|c| c.item == v.house)
        {
            storage_roots.insert(v.house);
        }
    }

    let check =
        |tx: &Transaction<'_>| -> Result<(), Error> {
            for &id in &participants {
                let root = tx.root(id, &participants)?;
                if !storage_roots.contains(&root) {
                    tx.check_path(id, &participants)?;
                }
                if tx.raw(&K::Dwelling(root)).is_some() && operation.changes.iter().any(|c| {
                    c.item == id
                        || matches!(c.destination,Place::Contained{container,..} if container==id)
                }) && !storage_roots.contains(&root)
                {
                    return Err(Error::OwnershipConflict);
                }
            }
            Ok(())
        };
    check(tx)?;
    for c in &operation.changes {
        if leased.contains(&c.item) {
            return Err(Error::Invalid("character placement"));
        }
        if tx.item_place(c.item)? != c.expected {
            return Err(Error::Conflict(c.item));
        }
        let snapshot = operation
            .snapshots
            .iter()
            .find(|s| s.object_id == c.item)
            .expect("validated snapshot");
        let (id, placement) = decode_placed_snapshot(&snapshot.bytes)?;
        if id != c.item || dto_place(&placement) != c.destination {
            return Err(Error::Invalid("item placement payload mismatch"));
        }
    }

    if let Some(h) = house {
        tx.update_house(h)?
    }
    for c in &operation.changes {
        tx.detach(c.item)?;
    }
    for c in &operation.changes {
        tx.attach(c.item, c.destination)?;
        tx.put(K::ExplicitPlace(c.item), ())?;
    }
    for c in &operation.changes {
        if c.destination == Place::Removed && !tx.children(c.item, 1).is_empty() {
            return Err(Error::Invalid("cannot remove a nonempty container"));
        }
    }
    check(tx)?;
    if let Some(update) = workflow {
        super::npc_workflow::commit(tx, update)?;
    }
    if let Some(patch) = allegiance {
        super::allegiance::apply_patch(tx, patch)?;
    }
    let mut acks = tx.write_checked(&operation.snapshots, true)?;
    for c in &operation.changes {
        if let Place::Contained { container, .. } = c.destination
            && (tx.version(container)? == 0 || tx.item_place(container)? == Some(Place::Removed))
        {
            return Err(Error::OwnershipConflict);
        }
    }
    if let Some(roots) = promotion {
        super::constructed_promotion::validate_committed_forest(tx, operation, roots)?;
    }
    if let (Some((write, _)), Some(marker)) = (vendor, vendor_marker.as_ref()) {
        acks.push(super::vendor_stock::apply(tx, write, marker)?);
    }
    if let Some(update) = workflow {
        super::npc_workflow::validate_committed_inventory(tx, update)?;
    }
    Ok(OperationOutcome::Committed(acks))
}
fn validate_death_receipt_marker(
    operation: &PlacementOperation,
    world_epoch: Option<u64>,
) -> Result<(), Error> {
    let mut seen = false;
    for snapshot in &operation.snapshots {
        if snapshot.bytes.len() < 12
            || !snapshot.bytes.starts_with(b"ACERBIN\0")
            || u16::from_le_bytes([snapshot.bytes[10], snapshot.bytes[11]])
                != bace_storage_codec::PVE_DEATH_RECEIPT_KIND
        {
            continue;
        }
        if seen || snapshot.expected_version != 0 || snapshot.mutation_revision != 1 {
            return Err(Error::Invalid("PVE death marker CAS"));
        }
        seen = true;
        let marker = bace_storage_codec::PveDeathReceiptV1::decode(&snapshot.bytes)
            .map_err(|_| Error::Invalid("PVE death marker payload"))?;
        if world_epoch != Some(marker.world_epoch)
            || marker.marker_object_id != snapshot.object_id
            || operation
                .changes
                .iter()
                .any(|change| change.item == snapshot.object_id)
            || ![
                format!("native-death-{:032x}", u128::from_le_bytes(marker.event_id)),
                format!(
                    "native-no-corpse-{:032x}",
                    u128::from_le_bytes(marker.event_id)
                ),
            ]
            .contains(&operation.operation_id)
        {
            return Err(Error::Invalid("PVE death marker identity"));
        }
    }
    Ok(())
}
