//! Indexed social identity lookups. No world decode or account credential projection.
use crate::{SqliteStore, StoreError};
pub use bace_db_journal::game::{PlayerIdentity, PlayerIdentityQuery};
use sqlx::Row;
impl SqliteStore {
    pub async fn lookup_player_identity(
        &self,
        query: &PlayerIdentityQuery,
    ) -> Result<Option<PlayerIdentity>, StoreError> {
        if let Some(game) = &self.game {
            let query = query.to_owned();
            return game
                .call(move |tx| tx.lookup_player_identity(&query))
                .await
                .map_err(Into::into);
        }

        let row = match query {
            PlayerIdentityQuery::Name(name) => {
                if name.is_empty() || name.len() > 100 || name.contains('\0') {
                    return Err(StoreError::Invalid("invalid social name"));
                }
                sqlx::query(
                    "SELECT object_id,account_id,name FROM players
                             WHERE canonical_name=?1 AND retired=0 AND delete_at IS NULL",
                )
                .bind(name.trim_start_matches('+').to_lowercase())
                .fetch_optional(&self.pool)
                .await?
            }
            PlayerIdentityQuery::Character(id) => {
                if !(0x50000001..=0x5fffffff).contains(id) {
                    return Err(StoreError::Invalid("invalid social character identity"));
                }
                sqlx::query("SELECT object_id,account_id,name FROM players WHERE object_id=?1")
                    .bind(i64::from(*id))
                    .fetch_optional(&self.pool)
                    .await?
            }
        };
        row.map(decode_identity).transpose()
    }
}

impl SqliteStore {
    /// Missing rows are omitted explicitly; callers must verify every required friend.
    pub async fn lookup_player_identities(
        &self,
        ids: &[u32],
    ) -> Result<Vec<PlayerIdentity>, StoreError> {
        if let Some(game) = &self.game {
            let ids = ids.to_owned();
            return game
                .call(move |tx| tx.lookup_player_identities(&ids))
                .await
                .map_err(Into::into);
        }

        if ids.len() > 1024 {
            return Err(StoreError::Invalid("social identity batch capacity"));
        }
        let unique: std::collections::BTreeSet<_> = ids.iter().copied().collect();
        if unique.len() != ids.len() || ids.iter().any(|id| !(0x50000001..=0x5fffffff).contains(id))
        {
            return Err(StoreError::Invalid("invalid social identity batch"));
        }
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let ids: Vec<i64> = ids.iter().map(|id| i64::from(*id)).collect();
        let rows=sqlx::query(&format!("SELECT object_id,account_id,name FROM players WHERE object_id IN ({ids1}) ORDER BY object_id", ids1 = crate::store::sql_ids(&ids))).persistent(false).fetch_all(&self.pool).await?;
        rows.into_iter().map(decode_identity).collect()
    }
}

fn decode_identity(row: sqlx::sqlite::SqliteRow) -> Result<PlayerIdentity, StoreError> {
    let object_id = u32::try_from(row.try_get::<i64, _>("object_id")?)
        .map_err(|_| StoreError::Invalid("invalid stored social identity"))?;
    let account_id = u64::try_from(row.try_get::<i64, _>("account_id")?)
        .ok()
        .filter(|v| *v != 0)
        .ok_or(StoreError::Invalid("invalid stored social account"))?;
    let name: String = row.try_get("name")?;
    if !(0x50000001..=0x5fffffff).contains(&object_id)
        || name.is_empty()
        || name.len() > 100
        || name.contains('\0')
    {
        return Err(StoreError::Invalid("invalid stored social identity"));
    }
    Ok(PlayerIdentity {
        object_id,
        account_id,
        name,
    })
}

/// Separate read capacity for the opt-in, read-only query service.
pub struct SummaryReader(sqlx::SqlitePool, Option<bace_db_journal::game::GameHandle>);
impl SqliteStore {
    pub async fn summary_reader(&self) -> Result<SummaryReader, StoreError> {
        if self.game.is_some() {
            return Ok(SummaryReader(self.pool.clone(), self.game.clone()));
        }
        let options = (*self.pool.connect_options())
            .clone()
            .create_if_missing(false)
            .read_only(true);
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .acquire_timeout(std::time::Duration::from_millis(200))
            .connect_with(options)
            .await?;
        Ok(SummaryReader(pool, None))
    }
}
impl SummaryReader {
    pub async fn summary(
        &self,
        guid: bace_types::ObjectGuid,
    ) -> Result<Option<(String, i64)>, StoreError> {
        if !guid.is_durable() {
            return Err(StoreError::Invalid("invalid GUID"));
        }
        if let Some(game) = &self.1 {
            return game
                .call(move |tx| tx.summary(guid))
                .await
                .map_err(Into::into);
        }
        let row:Option<(String,Option<i64>)>=sqlx::query_as(
        "SELECT p.name,s.version FROM object_guids g JOIN players p ON p.object_id=g.alias
         LEFT JOIN entity_snapshots s ON s.object_id=g.alias WHERE g.guid=?1 AND p.retired=0 AND p.delete_at IS NULL")
        .bind(guid.0 as i64).fetch_optional(&self.0).await?;
        match row {
            Some((name, Some(version))) if !name.is_empty() && name.len() <= 100 && version > 0 => {
                Ok(Some((name, version)))
            }
            Some(_) => Err(StoreError::Invalid("corrupt player summary")),
            None => Ok(None),
        }
    }
}
