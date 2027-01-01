//! A staff view is never a guest grant. The simulation owns the live
//! session toggle. Recheck the current account inside the placement write.
use super::*;
use bace_persistence::StorageViewFence;

pub(super) async fn verify(
    tx: &mut Transaction<'_, Sqlite>,
    operation: &PlacementOperation,
    view: &StorageViewFence,
    account: u64,
) -> Result<(), StoreError> {
    if operation.storage_views.len() != 1
        || operation.leases.len() != 1
        || operation.changes.is_empty()
        || operation
            .snapshots
            .iter()
            .any(|s| s.object_id == view.house)
        || operation.changes.iter().any(|c| c.item == view.house)
    {
        return Err(StoreError::Invalid("staff storage participants"));
    }
    let account = i64::try_from(account).map_err(|_| StoreError::OwnershipConflict)?;
    let allowed: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM players p JOIN accounts a ON a.id=p.account_id
         WHERE p.object_id=?1 AND a.id=?2 AND a.disabled=0 AND a.access_level BETWEEN ?3 AND ?4)",
    )
    .bind(i64::from(view.actor))
    .bind(account)
    .bind(bace_auth::AccessLevel::Sentinel as i64)
    .bind(bace_auth::AccessLevel::Admin as i64)
    .fetch_one(&mut **tx)
    .await?;
    allowed.then_some(()).ok_or(StoreError::OwnershipConflict)
}
