//! The same transaction that commits a command recall checks the housing
//! permission generation. A recall can never authorize an inventory change.
use super::*;
use bace_persistence::{StorageViewFence, StorageViewPurpose};
use bace_storage_codec::HouseSaveV3;

impl SqliteStore {
    /// ACE Allegiance.GetHouse uses the monarch's character, not account alts.
    pub async fn monarch_house(&self, monarch: u32) -> Result<Option<u32>, StoreError> {
        if let Some(game) = &self.game {
            return game
                .call(move |tx| tx.monarch_house(monarch))
                .await
                .map_err(Into::into);
        }

        let row: Option<i64> = sqlx::query_scalar(
            "SELECT object_id FROM house_ownership WHERE owner_id=?1 ORDER BY object_id LIMIT 1",
        )
        .bind(i64::from(monarch))
        .fetch_optional(&self.pool)
        .await?;
        row.map(|id| u32::try_from(id).map_err(|_| StoreError::OwnershipConflict))
            .transpose()
    }
}

pub(super) async fn verify(
    tx: &mut Transaction<'_, Sqlite>,
    operation: &PlacementOperation,
    view: &StorageViewFence,
    state: &HouseSaveV3,
    same_account: bool,
) -> Result<(), StoreError> {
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
        return Err(StoreError::Invalid("dwelling recall participants"));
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
                return Err(StoreError::OwnershipConflict);
            }
            is_member(tx, view.actor, monarch).await?
        }
        StorageViewPurpose::Storage | StorageViewPurpose::StaffStorage { .. } => false,
    };
    allowed.then_some(()).ok_or(StoreError::OwnershipConflict)
}

pub(super) async fn is_member(
    tx: &mut Transaction<'_, Sqlite>,
    actor: u32,
    monarch: u32,
) -> Result<bool, StoreError> {
    Ok(sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM allegiance_nodes WHERE character_id=?1 AND monarch_id=?2)",
    )
    .bind(i64::from(actor))
    .bind(i64::from(monarch))
    .fetch_one(&mut **tx)
    .await?)
}
