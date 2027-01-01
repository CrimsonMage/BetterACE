//! Fenced routine aggregate writes share inventory's hierarchy sequencer without
//! a durable operation receipt per five-second save. Uncertain CAS commits must
//! be reconciled from stored revisions before retrying; they never clear dirtiness.
use crate::{SqliteStore, StoreError};
use bace_persistence::{CharacterLease, OwnedSaveBatch, OwnershipState, SaveAck};
use sqlx::Connection;
use std::collections::{BTreeMap, BTreeSet};
impl SqliteStore {
    pub fn supports_routine_groups(&self) -> bool {
        self.game.is_some()
    }

    pub async fn save_routine_group(
        &self,
        batches: Vec<OwnedSaveBatch>,
    ) -> Result<Vec<Result<Vec<SaveAck>, StoreError>>, StoreError> {
        let game = self
            .game
            .as_ref()
            .ok_or(StoreError::Invalid("routine groups require CP05"))?;
        Ok(game
            .save_routine_group(batches)
            .await?
            .into_iter()
            .map(|r| r.map_err(Into::into))
            .collect())
    }

    pub async fn save_owned_batch(
        &self,
        batch: &OwnedSaveBatch,
    ) -> Result<Vec<SaveAck>, StoreError> {
        if let Some(game) = &self.game {
            let batch = batch.to_owned();
            return game
                .call(move |tx| tx.save_owned_batch(&batch))
                .await
                .map_err(Into::into);
        }

        let guards = Guards::new(batch)?;
        let (_turn, mut connection) = self.player_writer().await?;
        let mut tx = connection.begin_with("BEGIN IMMEDIATE").await?;
        let acks = guards.write(&mut tx, batch).await?;
        tx.commit().await.map_err(crate::store::commit_error)?;
        Ok(acks)
    }
}

impl SqliteStore {
    /// Serialize behind the original writer before resolving an uncertain routine CAS.
    /// None is a confirmed unchanged version, never an unlocked observation of an in-flight write.
    pub async fn resolve_owned_routine(
        &self,
        lease: bace_persistence::CharacterLease,
        request: &bace_persistence::SaveSnapshot,
    ) -> Result<Option<SaveAck>, StoreError> {
        if let Some(game) = &self.game {
            let request = request.to_owned();
            return game
                .call(move |tx| tx.resolve_owned_routine(lease, &request))
                .await
                .map_err(Into::into);
        }

        use sqlx::Row;
        crate::writes::validate(std::slice::from_ref(request))?;
        if request.object_id != lease.character_id
            || request.expected_version <= 0
            || request.bytes.is_empty()
            || request.bytes.len() > 17 * 1024 * 1024
            || !matches!(
                lease.state,
                OwnershipState::Online | OwnershipState::Offline
            )
        {
            return Err(StoreError::Invalid("routine resolution identity"));
        }
        let (_turn, mut connection) = self.player_writer().await?;
        let mut tx = connection.begin_with("BEGIN IMMEDIATE").await?;
        crate::ownership::check_lease(&mut tx, lease).await?;
        let row = sqlx::query("SELECT version,payload FROM entity_snapshots WHERE object_id=?1")
            .bind(i64::from(request.object_id))
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(StoreError::Conflict(request.object_id))?;
        let version: i64 = row.try_get("version")?;
        let bytes: Vec<u8> = row.try_get("payload")?;
        let result = if version == request.expected_version {
            None
        } else if request.expected_version.checked_add(1) == Some(version) && bytes == request.bytes
        {
            Some(SaveAck {
                object_id: request.object_id,
                mutation_revision: request.mutation_revision,
                persisted_version: version,
            })
        } else {
            return Err(StoreError::Conflict(request.object_id));
        };
        tx.commit().await?;
        Ok(result)
    }
}
impl SqliteStore {
    /// Resolve an exact atomic owned batch under the original hierarchy sequencer.
    /// Mixed old/new rows or any differing payload are conflicts, never partial success.
    pub async fn resolve_owned_batch(
        &self,
        batch: &OwnedSaveBatch,
    ) -> Result<Option<Vec<SaveAck>>, StoreError> {
        if let Some(game) = &self.game {
            let batch = batch.to_owned();
            return game
                .call(move |tx| tx.resolve_owned_batch(&batch))
                .await
                .map_err(Into::into);
        }

        use sqlx::Row;
        crate::writes::validate(&batch.snapshots)?;
        let ids: BTreeSet<_> = batch.participants.iter().copied().collect();
        if ids.len() != batch.participants.len()
            || ids.is_empty()
            || ids.len() > 1024
            || ids.contains(&0)
            || batch.snapshots.iter().any(|s| {
                s.expected_version <= 0
                    || s.bytes.is_empty()
                    || s.bytes.len() > 17 * 1024 * 1024
                    || !ids.contains(&s.object_id)
            })
        {
            return Err(StoreError::Invalid("owned resolution bounds"));
        }
        let mut leases = BTreeSet::new();
        for lease in &batch.leases {
            if !ids.contains(&lease.character_id)
                || !leases.insert(lease.character_id)
                || !matches!(
                    lease.state,
                    OwnershipState::Online | OwnershipState::Offline
                )
            {
                return Err(StoreError::OwnershipConflict);
            }
        }
        let (_turn, mut connection) = self.player_writer().await?;
        let mut tx = connection.begin_with("BEGIN IMMEDIATE").await?;
        check_identities(&mut tx, batch, &ids, &leases).await?;
        check_leases(&mut tx, &ids, &batch.leases).await?;
        crate::inventory::check_ancestries(&mut tx, &ids).await?;
        let mut committed = None;
        let mut acks = Vec::with_capacity(batch.snapshots.len());
        for s in &batch.snapshots {
            let row =
                sqlx::query("SELECT version,payload FROM entity_snapshots WHERE object_id=?1")
                    .bind(i64::from(s.object_id))
                    .fetch_optional(&mut *tx)
                    .await?
                    .ok_or(StoreError::Conflict(s.object_id))?;
            let version: i64 = row.try_get("version")?;
            let bytes: Vec<u8> = row.try_get("payload")?;
            let wrote = if version == s.expected_version {
                false
            } else if Some(version) == s.expected_version.checked_add(1) && bytes == s.bytes {
                true
            } else {
                return Err(StoreError::Conflict(s.object_id));
            };
            if committed.is_some_and(|before| before != wrote) {
                return Err(StoreError::Conflict(s.object_id));
            }
            committed = Some(wrote);
            if wrote {
                acks.push(SaveAck {
                    object_id: s.object_id,
                    mutation_revision: s.mutation_revision,
                    persisted_version: version,
                });
            }
        }
        tx.commit().await?;
        Ok(committed.unwrap_or(false).then_some(acks))
    }
}

async fn check_leases(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    participants: &BTreeSet<u32>,
    leases: &[CharacterLease],
) -> Result<(), StoreError> {
    let ids: Vec<_> = participants.iter().map(|id| i64::from(*id)).collect();
    let rows: Vec<(i64, i64, String)> = sqlx::query_as(&format!(
        "SELECT character_id, epoch, state FROM character_ownership
         WHERE character_id IN ({})",
        crate::store::sql_ids(&ids),
    ))
    .persistent(false)
    .fetch_all(&mut **tx)
    .await?;
    // Every character participant needs its current lease, including lock-only ancestors.
    let expected: BTreeMap<_, _> = leases
        .iter()
        .map(|lease| {
            (
                i64::from(lease.character_id),
                (lease.epoch, lease.state.as_str()),
            )
        })
        .collect();
    if rows.len() != expected.len()
        || rows
            .iter()
            .any(|(id, epoch, state)| expected.get(id) != Some(&(*epoch, state.as_str())))
    {
        return Err(StoreError::OwnershipConflict);
    }
    Ok(())
}

/// Save and uncertain resolution must agree on both the logical object and
/// its current ownership epoch. One bounded query covers the whole guard set.
async fn check_identities(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    batch: &OwnedSaveBatch,
    participants: &BTreeSet<u32>,
    leased: &BTreeSet<u32>,
) -> Result<(), StoreError> {
    if batch.actor_identity.is_none() && batch.item_identities.is_empty() {
        return Ok(());
    }
    if batch.item_identities.len() > participants.len()
        || batch
            .actor_identity
            .is_some_and(|id| !leased.contains(&id.alias.0))
        || batch
            .item_identities
            .iter()
            .any(|id| leased.contains(&id.alias.0))
    {
        return Err(StoreError::OwnershipConflict);
    }
    let mut expected = BTreeMap::new();
    for identity in batch.actor_identity.iter().chain(&batch.item_identities) {
        if !identity.guid.is_durable()
            || !participants.contains(&identity.alias.0)
            || expected
                .insert(i64::from(identity.alias.0), identity.guid.0 as i64)
                .is_some()
        {
            return Err(StoreError::OwnershipConflict);
        }
    }
    let aliases: Vec<_> = expected.keys().copied().collect();
    let rows: Vec<(i64, i64)> = sqlx::query_as(&format!(
        "SELECT alias,guid FROM object_guids WHERE alias IN ({}) ORDER BY alias",
        crate::store::sql_ids(&aliases)
    ))
    .persistent(false)
    .fetch_all(&mut **tx)
    .await?;
    if !rows.into_iter().eq(expected) {
        return Err(StoreError::OwnershipConflict);
    }
    Ok(())
}

struct Guards {
    participants: BTreeSet<u32>,
    leased: BTreeSet<u32>,
}
impl Guards {
    fn new(batch: &OwnedSaveBatch) -> Result<Self, StoreError> {
        crate::writes::validate(&batch.snapshots)?;
        if batch.participants.is_empty()
            || batch.participants.len() > 1024
            || batch.leases.len() > 1024
        {
            return Err(StoreError::Invalid("owned batch bounds"));
        }
        let participants: BTreeSet<_> = batch.participants.iter().copied().collect();
        if participants.len() != batch.participants.len()
            || participants.contains(&0)
            || batch.snapshots.iter().any(|s| {
                s.expected_version == 0
                    || s.bytes.is_empty()
                    || s.bytes.len() > 17 * 1024 * 1024
                    || !participants.contains(&s.object_id)
            })
        {
            return Err(StoreError::Invalid(
                "owned batch participant or fresh aggregate",
            ));
        }
        let mut leased = BTreeSet::new();
        for lease in &batch.leases {
            if !participants.contains(&lease.character_id)
                || !leased.insert(lease.character_id)
                || lease.epoch < 0
                || !matches!(
                    lease.state,
                    OwnershipState::Online | OwnershipState::Offline
                )
            {
                return Err(StoreError::OwnershipConflict);
            }
        }
        Ok(Self {
            participants,
            leased,
        })
    }

    async fn write(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
        batch: &OwnedSaveBatch,
    ) -> Result<Vec<SaveAck>, StoreError> {
        let Self {
            participants,
            leased,
        } = self;
        check_identities(tx, batch, participants, leased).await?;
        check_leases(tx, participants, &batch.leases).await?;
        crate::inventory::check_ancestries(tx, participants).await?;
        crate::writes::write_all_unchecked(tx, &batch.snapshots).await
    }
}

#[cfg(test)]
mod comparison;
