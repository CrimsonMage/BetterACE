//! Durable server keys and pinned retail aliases. Allocation occurs in the
//! snapshot insertion transaction, including owned and world placement writes.
use crate::{SqliteStore, StoreError};
use bace_persistence::{SaveAck, SaveSnapshot, StoredAggregate};
use bace_types::{EntityId, ObjectGuid, ObjectIdentity};
use sqlx::Row;

fn durable_key(guid: ObjectGuid) -> Result<i64, StoreError> {
    if !guid.is_durable() {
        return Err(StoreError::Invalid("expected durable object GUID"));
    }
    Ok(guid.0 as i64)
}

impl SqliteStore {
    pub async fn identity_for_alias(
        &self,
        alias: EntityId,
    ) -> Result<Option<ObjectIdentity>, StoreError> {
        if let Some(game) = &self.game {
            return game
                .call(move |tx| tx.identity_for_alias(alias))
                .await
                .map_err(Into::into);
        }

        let key: Option<i64> = sqlx::query_scalar("SELECT guid FROM object_guids WHERE alias=?1")
            .bind(i64::from(alias.0))
            .fetch_optional(&self.pool)
            .await?;
        Ok(key.map(|key| ObjectIdentity {
            guid: ObjectGuid(key as u64),
            alias,
        }))
    }

    pub async fn identity_for_guid(
        &self,
        guid: ObjectGuid,
    ) -> Result<Option<ObjectIdentity>, StoreError> {
        if let Some(game) = &self.game {
            return game
                .call(move |tx| tx.identity_for_guid(guid))
                .await
                .map_err(Into::into);
        }

        let alias: Option<u32> = sqlx::query_scalar("SELECT alias FROM object_guids WHERE guid=?1")
            .bind(durable_key(guid)?)
            .fetch_optional(&self.pool)
            .await?;
        Ok(alias.map(|id| ObjectIdentity {
            guid,
            alias: EntityId(id),
        }))
    }

    pub async fn load_identity(
        &self,
        identity: ObjectIdentity,
    ) -> Result<Option<StoredAggregate>, StoreError> {
        if let Some(game) = &self.game {
            return game
                .call(move |tx| tx.load_identity(identity))
                .await
                .map_err(Into::into);
        }

        let row = sqlx::query(
            "SELECT version,payload FROM object_guids g
            JOIN entity_snapshots s ON s.object_id=g.alias WHERE g.guid=?1 AND g.alias=?2",
        )
        .bind(durable_key(identity.guid)?)
        .bind(i64::from(identity.alias.0))
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|row| StoredAggregate {
            object_id: identity.alias.0,
            persisted_version: row.get("version"),
            bytes: row.get("payload"),
        }))
    }

    /// Guard an existing unowned object's routine CAS with the exact mapping.
    /// Character, inventory and placement ownership checks remain in force.
    pub async fn save_identity(
        &self,
        identity: ObjectIdentity,
        snapshot: &SaveSnapshot,
    ) -> Result<SaveAck, StoreError> {
        if let Some(game) = &self.game {
            let snapshot = snapshot.to_owned();
            return game
                .call(move |tx| tx.save_identity(identity, &snapshot))
                .await
                .map_err(Into::into);
        }

        if snapshot.object_id != identity.alias.0 || snapshot.expected_version == 0 {
            return Err(StoreError::OwnershipConflict);
        }
        let snapshots = std::slice::from_ref(snapshot);
        crate::writes::validate(snapshots)?;
        let key = durable_key(identity.guid)?;
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let current: Option<i64> =
            sqlx::query_scalar("SELECT guid FROM object_guids WHERE alias=?1")
                .bind(i64::from(identity.alias.0))
                .fetch_optional(&mut *tx)
                .await?;
        if current != Some(key) {
            return Err(StoreError::OwnershipConflict);
        }
        let ack = crate::writes::write_all(&mut tx, snapshots)
            .await?
            .pop()
            .ok_or(StoreError::Invalid("missing object save acknowledgment"))?;
        tx.commit().await.map_err(crate::store::commit_error)?;
        Ok(ack)
    }
}

impl SqliteStore {
    /// Resolve an entire login forest with one indexed query. Missing aliases
    /// or duplicate inputs invalidate the whole translation.
    pub async fn identities_for_aliases(
        &self,
        aliases: &[EntityId],
    ) -> Result<Vec<ObjectIdentity>, StoreError> {
        if let Some(game) = &self.game {
            let aliases = aliases.to_owned();
            return game
                .call(move |tx| tx.identities_for_aliases(&aliases))
                .await
                .map_err(Into::into);
        }

        if aliases.len() > 4096 {
            return Err(StoreError::Invalid("object identity batch capacity"));
        }
        if aliases.is_empty() {
            return Ok(Vec::new());
        }
        let keys: Vec<i64> = aliases.iter().map(|id| i64::from(id.0)).collect();
        let rows = sqlx::query(&format!(
            "SELECT alias,guid FROM object_guids WHERE alias IN ({})",
            crate::store::sql_ids(&keys)
        ))
        .persistent(false)
        .fetch_all(&self.pool)
        .await?;
        if rows.len() != aliases.len() {
            return Err(StoreError::OwnershipConflict);
        }
        let by_alias: std::collections::BTreeMap<_, _> = rows
            .into_iter()
            .map(|row| {
                (
                    EntityId(row.get("alias")),
                    ObjectGuid(row.get::<i64, _>("guid") as u64),
                )
            })
            .collect();
        aliases
            .iter()
            .map(|&alias| {
                let guid = by_alias
                    .get(&alias)
                    .copied()
                    .ok_or(StoreError::OwnershipConflict)?;
                Ok(ObjectIdentity { guid, alias })
            })
            .collect()
    }
}
