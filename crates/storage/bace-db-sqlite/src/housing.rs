use crate::{SqliteStore, StoreError};
use bace_persistence::{CharacterLease, OperationOutcome, OwnershipState, SaveSnapshot};
use bace_storage_codec::HouseSaveV1;
use sha2::{Digest, Sha256};
use sqlx::Row;

impl SqliteStore {
    /// One read snapshot of occupied dwelling roots for the available-house
    /// list. Unowned rows survive abandonment and eviction and remain findable.
    pub async fn occupied_house_ids(&self) -> Result<Vec<u32>, StoreError> {
        if let Some(game) = &self.game {
            return game
                .call(move |tx| tx.occupied_house_ids())
                .await
                .map_err(Into::into);
        }

        let ids:Vec<i64>=sqlx::query_scalar("SELECT object_id FROM house_ownership WHERE owner_id IS NOT NULL ORDER BY object_id LIMIT 65537").fetch_all(&self.pool).await?;
        if ids.len() > 65536 {
            return Err(StoreError::Invalid("house finder limit"));
        }
        ids.into_iter()
            .map(|id| u32::try_from(id).map_err(|_| StoreError::OwnershipConflict))
            .collect()
    }

    /// Indexed account ownership lookup used by purchases and the house panel.
    pub async fn account_house(&self, account: u64) -> Result<Option<u32>, StoreError> {
        if let Some(game) = &self.game {
            return game
                .call(move |tx| tx.account_house(account))
                .await
                .map_err(Into::into);
        }

        let account = i64::try_from(account).map_err(|_| StoreError::OwnershipConflict)?;
        let row: Option<i64> = sqlx::query_scalar(
            "SELECT h.object_id FROM players p JOIN house_ownership h ON h.owner_id=p.object_id WHERE p.account_id=?1 ORDER BY h.object_id LIMIT 1",
        )
        .bind(account)
        .fetch_optional(&self.pool)
        .await?;
        row.map(|id| u32::try_from(id).map_err(|_| StoreError::OwnershipConflict))
            .transpose()
    }

    pub async fn housing_owner_identity(&self, owner: u32) -> Result<(u64, String), StoreError> {
        if let Some(game) = &self.game {
            return game
                .call(move |tx| tx.housing_owner_identity(owner))
                .await
                .map_err(Into::into);
        }

        let row = sqlx::query("SELECT account_id,name FROM players WHERE object_id=?1")
            .bind(i64::from(owner))
            .fetch_optional(&self.pool)
            .await?
            .ok_or(StoreError::OwnershipConflict)?;
        let account = u64::try_from(row.get::<i64, _>("account_id"))
            .map_err(|_| StoreError::OwnershipConflict)?;
        Ok((account, row.get("name")))
    }

    /// Save/create housing state under its owner's current online or offline fence.
    /// Ownership transfer requires a separate multi-participant operation; this
    /// method cannot silently change the owner of an existing house.
    pub async fn save_house(
        &self,
        operation_id: &str,
        owner: CharacterLease,
        house: &HouseSaveV1,
        expected_version: i64,
    ) -> Result<OperationOutcome, StoreError> {
        if let Some(game) = &self.game {
            let operation_id = operation_id.to_owned();
            let house = house.to_owned();
            return game
                .call(move |tx| tx.save_house(&operation_id, owner, &house, expected_version))
                .await
                .map_err(Into::into);
        }

        if operation_id.is_empty()
            || operation_id.len() > 128
            || owner.character_id != house.owner_id
            || owner.epoch < 0
            || !matches!(
                owner.state,
                OwnershipState::Offline | OwnershipState::Online
            )
        {
            return Err(StoreError::OwnershipConflict);
        }
        let snapshot = SaveSnapshot {
            object_id: house.entity.object_id,
            mutation_revision: house.entity.mutation_revision,
            expected_version,
            bytes: house
                .encode()
                .map_err(|_| StoreError::Invalid("frozen housing save"))?,
        };
        crate::writes::validate(std::slice::from_ref(&snapshot))?;
        let mut hash = Sha256::new();
        hash.update(b"betterace-housing-save-v1");
        hash.update(owner.epoch.to_le_bytes());
        hash.update([u8::from(owner.state == OwnershipState::Online)]);
        hash.update(expected_version.to_le_bytes());
        hash.update(&snapshot.bytes);
        let fingerprint: [u8; 32] = hash.finalize().into();
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let inserted = sqlx::query("INSERT INTO durable_operations(operation_id,request_fingerprint) VALUES(?1,?2) ON CONFLICT DO NOTHING")
            .bind(operation_id).bind(fingerprint.as_slice()).execute(&mut *tx).await?.rows_affected();
        if inserted == 0 {
            let old: Vec<u8> = sqlx::query_scalar(
                "SELECT request_fingerprint FROM durable_operations WHERE operation_id=?1",
            )
            .bind(operation_id)
            .fetch_one(&mut *tx)
            .await?;
            if old != fingerprint {
                return Err(StoreError::OperationMismatch);
            }
            tx.commit().await.map_err(crate::store::commit_error)?;
            return Ok(OperationOutcome::AlreadyCommitted);
        }
        crate::ownership::check_lease(&mut tx, owner).await?;
        let old = sqlx::query("SELECT owner_id,house_id FROM house_ownership WHERE object_id=?1")
            .bind(i64::from(house.entity.object_id))
            .fetch_optional(&mut *tx)
            .await?;
        match old {
            Some(old)
                if old.get::<Option<i64>, _>("owner_id") == Some(i64::from(owner.character_id))
                    && old.get::<i64, _>("house_id") == i64::from(house.house_id) => {}
            None if expected_version == 0 => {}
            _ => return Err(StoreError::OwnershipConflict),
        }
        let acks =
            crate::writes::write_all_unchecked(&mut tx, std::slice::from_ref(&snapshot)).await?;
        sqlx::query("INSERT INTO house_ownership(object_id,house_id,owner_id) VALUES(?1,?2,?3) ON CONFLICT(object_id) DO NOTHING")
            .bind(i64::from(house.entity.object_id)).bind(i64::from(house.house_id)).bind(i64::from(owner.character_id))
            .execute(&mut *tx).await?;
        tx.commit().await.map_err(crate::store::commit_error)?;
        Ok(OperationOutcome::Committed(acks))
    }
}

/// A change of title starts a new, empty permission list even if a caller
/// supplies a valid aggregate carrying the prior owner's entire access table.
pub(crate) fn validate_access_transition(
    before: &bace_storage_codec::HouseSaveV3,
    after: &bace_storage_codec::HouseSaveV3,
) -> Result<(), StoreError> {
    use bace_storage_codec::HouseSaveV3;
    fn monarch(house: &HouseSaveV3) -> Option<u32> {
        house
            .entity
            .state
            .properties
            .instance_ids
            .iter()
            .find(|p| p.id == 26)
            .map(|p| p.value)
    }
    let changed_owner = before.owner_id != after.owner_id;
    let changed_access = changed_owner
        || before.access != after.access
        || before.open_to_all != after.open_to_all
        || before.storage_open != after.storage_open
        || before.hooks_visible != after.hooks_visible
        || monarch(before) != monarch(after);
    if before.house_id != after.house_id
        || before.entity.object_id != after.entity.object_id
        || !(before.access_generation..=before.access_generation + 1)
            .contains(&after.access_generation)
        || changed_access && after.access_generation == before.access_generation
        || (changed_owner || after.owner_id.is_none())
            && (!after.access.is_empty()
                || after.open_to_all
                || after.storage_open
                || monarch(after).is_some())
    {
        return Err(StoreError::OwnershipConflict);
    }
    Ok(())
}
