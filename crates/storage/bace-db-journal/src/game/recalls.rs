use super::*;
use bace_persistence::PlacementOperation;
use bace_persistence::{StorageViewFence, StorageViewPurpose};
use bace_storage_codec::HouseSaveV3;
pub(super) fn verify(
    tx: &mut Transaction<'_>,
    operation: &PlacementOperation,
    view: &StorageViewFence,
    state: &HouseSaveV3,
    same_account: bool,
) -> Result<(), Error> {
    if operation.storage_views.len() != 1
        || !operation.changes.is_empty()
        || operation.leases.len() != 1
        || !operation
            .snapshots
            .iter()
            .any(|s| s.object_id == view.actor)
        || operation
            .snapshots
            .iter()
            .any(|s| s.object_id == view.house)
    {
        return Err(Error::Invalid("dwelling recall participants"));
    }
    let allowed = match view.purpose {
        StorageViewPurpose::HouseRecall => same_account,
        StorageViewPurpose::AllegianceRecall { monarch } => {
            let props = &state.entity.state.properties;
            if state.owner_id != Some(monarch)
                || !state
                    .access
                    .iter()
                    .any(|a| a.player_id == monarch && a.permissions & 1 != 0)
                || !props
                    .ints
                    .iter()
                    .any(|p| p.id == 155 && matches!(p.value, 2 | 3))
                || !props
                    .instance_ids
                    .iter()
                    .any(|p| p.id == 26 && p.value == monarch)
            {
                return Err(Error::OwnershipConflict);
            }
            is_member(tx, view.actor, monarch)?
        }
        StorageViewPurpose::Storage | StorageViewPurpose::StaffStorage { .. } => false,
    };
    allowed.then_some(()).ok_or(Error::OwnershipConflict)
}

pub(super) fn is_member(tx: &mut Transaction<'_>, actor: u32, monarch: u32) -> Result<bool, Error> {
    Ok(tx.allegiance_monarch(actor)? == Some(monarch))
}
