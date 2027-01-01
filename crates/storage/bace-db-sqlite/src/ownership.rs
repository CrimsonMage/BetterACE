use crate::{SqliteStore, StoreError};
use bace_persistence::{
    CharacterLease, CharacterLoad, OwnershipState, SaveAck, SaveSnapshot, StoredAggregate,
};
use bace_types::{EntityId, ObjectGuid, ObjectIdentity};
use sqlx::Connection;
use sqlx::{Row, Sqlite, Transaction};

pub(crate) async fn check_lease(
    tx: &mut Transaction<'_, Sqlite>,
    lease: CharacterLease,
) -> Result<(), StoreError> {
    let row = sqlx::query("SELECT epoch,state FROM character_ownership WHERE character_id=?1")
        .bind(i64::from(lease.character_id))
        .fetch_optional(&mut **tx)
        .await?
        .ok_or(StoreError::OwnershipConflict)?;
    if row.get::<i64, _>("epoch") != lease.epoch
        || row.get::<String, _>("state") != lease.state.as_str()
    {
        return Err(StoreError::OwnershipConflict);
    }
    Ok(())
}
impl SqliteStore {
    /// Offline changes use the same epoch fence as login and online writes.
    /// A concurrent begin_login wins or loses atomically; it cannot load stale bytes.
    pub async fn save_offline(
        &self,
        lease: CharacterLease,
        snapshot: &SaveSnapshot,
    ) -> Result<SaveAck, StoreError> {
        if let Some(game) = &self.game {
            let snapshot = snapshot.to_owned();
            return game
                .call(move |tx| tx.save_offline(lease, &snapshot))
                .await
                .map_err(Into::into);
        }

        if lease.state != OwnershipState::Offline || snapshot.object_id != lease.character_id {
            return Err(StoreError::OwnershipConflict);
        }
        crate::writes::validate(std::slice::from_ref(snapshot))?;
        let (_turn, mut connection) = self.player_writer().await?;
        let mut tx = connection.begin_with("BEGIN IMMEDIATE").await?;
        check_lease(&mut tx, lease).await?;
        let ack = crate::writes::write_all_unchecked(&mut tx, std::slice::from_ref(snapshot))
            .await?
            .remove(0);
        tx.commit().await.map_err(crate::store::commit_error)?;
        Ok(ack)
    }
    /// Establishes a fresh character and its offline ownership atomically. No implicit takeover.
    pub async fn create_owned_character(
        &self,
        snapshot: &SaveSnapshot,
    ) -> Result<CharacterLease, StoreError> {
        if let Some(game) = &self.game {
            let snapshot = snapshot.to_owned();
            return game
                .call(move |tx| tx.create_owned_character(&snapshot))
                .await
                .map_err(Into::into);
        }

        if snapshot.expected_version != 0 {
            return Err(StoreError::Invalid("fresh character CAS must be zero"));
        }
        let (_turn, mut connection) = self.player_writer().await?;
        let mut tx = connection.begin_with("BEGIN IMMEDIATE").await?;
        crate::writes::validate(std::slice::from_ref(snapshot))?;
        crate::writes::write_all(&mut tx, std::slice::from_ref(snapshot)).await?;
        sqlx::query("INSERT INTO character_ownership(character_id) VALUES(?1)")
            .bind(i64::from(snapshot.object_id))
            .execute(&mut *tx)
            .await?;
        tx.commit().await.map_err(crate::store::commit_error)?;
        Ok(CharacterLease {
            character_id: snapshot.object_id,
            epoch: 0,
            state: OwnershipState::Offline,
        })
    }
    /// Fences offline writers before loading the snapshot; no read-before-fence race.
    pub async fn begin_login(&self, offline: CharacterLease) -> Result<CharacterLoad, StoreError> {
        if let Some(game) = &self.game {
            return game
                .call(move |tx| tx.begin_login(offline))
                .await
                .map_err(Into::into);
        }

        if offline.state != OwnershipState::Offline {
            return Err(StoreError::OwnershipConflict);
        }
        let epoch = offline
            .epoch
            .checked_add(1)
            .ok_or(StoreError::OwnershipConflict)?;
        let (_turn, mut connection) = self.player_writer().await?;
        let mut tx = connection.begin_with("BEGIN IMMEDIATE").await?;
        let changed = sqlx::query(
            "UPDATE character_ownership SET epoch=?2,state='loading'
             WHERE character_id=?1 AND epoch=?3 AND state='offline'
               AND NOT EXISTS (SELECT 1 FROM players WHERE object_id=?1 AND delete_at IS NOT NULL)",
        )
        .bind(i64::from(offline.character_id))
        .bind(epoch)
        .bind(offline.epoch)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if changed != 1 {
            return Err(StoreError::OwnershipConflict);
        }
        let row = sqlx::query(
            "SELECT e.version,e.payload,g.guid,CAST(o.cached_xp AS TEXT) AS cached
             FROM entity_snapshots e
             JOIN character_ownership o ON o.character_id=e.object_id
             JOIN object_guids g ON g.alias=e.object_id
             WHERE e.object_id=?1",
        )
        .bind(i64::from(offline.character_id))
        .fetch_one(&mut *tx)
        .await?;
        let load = CharacterLoad {
            lease: CharacterLease {
                epoch,
                state: OwnershipState::Loading,
                ..offline
            },
            snapshot: StoredAggregate {
                object_id: offline.character_id,
                persisted_version: row.get("version"),
                bytes: row.get("payload"),
            },
            identity: ObjectIdentity {
                alias: EntityId(offline.character_id),
                guid: ObjectGuid(row.try_get::<i64, _>("guid")? as u64),
            },
            cached_xp: row
                .get::<String, _>("cached")
                .parse()
                .map_err(|_| StoreError::Invalid("cached XP"))?,
        };
        tx.commit().await.map_err(crate::store::commit_error)?;
        Ok(load)
    }
    pub async fn finish_login(&self, lease: CharacterLease) -> Result<CharacterLease, StoreError> {
        self.finish_login_receipt(lease)
            .await
            .map(|receipt| receipt.lease)
    }
    pub async fn abort_loading(&self, lease: CharacterLease) -> Result<CharacterLease, StoreError> {
        if let Some(game) = &self.game {
            return game
                .call(move |tx| tx.abort_loading(lease))
                .await
                .map_err(Into::into);
        }

        self.transition(
            lease,
            OwnershipState::Loading,
            OwnershipState::Offline,
            true,
        )
        .await
    }
    pub async fn begin_logout(&self, lease: CharacterLease) -> Result<CharacterLease, StoreError> {
        if let Some(game) = &self.game {
            return game
                .call(move |tx| tx.begin_logout(lease))
                .await
                .map_err(Into::into);
        }

        self.transition(
            lease,
            OwnershipState::Online,
            OwnershipState::LoggingOut,
            true,
        )
        .await
    }
    async fn transition(
        &self,
        lease: CharacterLease,
        from: OwnershipState,
        to: OwnershipState,
        increment: bool,
    ) -> Result<CharacterLease, StoreError> {
        if lease.state != from {
            return Err(StoreError::OwnershipConflict);
        }
        let (_turn, mut connection) = self.player_writer().await?;
        let mut tx = connection.begin_with("BEGIN IMMEDIATE").await?;
        check_lease(&mut tx, lease).await?;
        let epoch = lease
            .epoch
            .checked_add(i64::from(increment))
            .ok_or(StoreError::OwnershipConflict)?;
        sqlx::query("UPDATE character_ownership SET epoch=?2,state=?3 WHERE character_id=?1")
            .bind(i64::from(lease.character_id))
            .bind(epoch)
            .bind(to.as_str())
            .execute(&mut *tx)
            .await?;
        tx.commit().await.map_err(crate::store::commit_error)?;
        Ok(CharacterLease {
            epoch,
            state: to,
            ..lease
        })
    }
    pub async fn save_owned(
        &self,
        lease: CharacterLease,
        snapshot: &SaveSnapshot,
    ) -> Result<SaveAck, StoreError> {
        if let Some(game) = &self.game {
            let snapshot = snapshot.to_owned();
            return game
                .call(move |tx| tx.save_owned(lease, &snapshot))
                .await
                .map_err(Into::into);
        }

        if lease.state != OwnershipState::Online || snapshot.object_id != lease.character_id {
            return Err(StoreError::OwnershipConflict);
        }
        crate::writes::validate(std::slice::from_ref(snapshot))?;
        let (_turn, mut connection) = self.player_writer().await?;
        let mut tx = connection.begin_with("BEGIN IMMEDIATE").await?;
        check_lease(&mut tx, lease).await?;
        let ack = crate::writes::write_all_unchecked(&mut tx, std::slice::from_ref(snapshot))
            .await?
            .remove(0);
        tx.commit().await.map_err(crate::store::commit_error)?;
        Ok(ack)
    }
    /// Snapshot MUST include logout skill values. Failed commits retain LoggingOut ownership.
    pub async fn finish_logout(
        &self,
        lease: CharacterLease,
        snapshot: &SaveSnapshot,
    ) -> Result<(CharacterLease, SaveAck), StoreError> {
        if let Some(game) = &self.game {
            let snapshot = snapshot.to_owned();
            return game
                .call(move |tx| tx.finish_logout(lease, &snapshot))
                .await
                .map_err(Into::into);
        }

        if lease.state != OwnershipState::LoggingOut || snapshot.object_id != lease.character_id {
            return Err(StoreError::OwnershipConflict);
        }
        crate::writes::validate(std::slice::from_ref(snapshot))?;
        let (_turn, mut connection) = self.player_writer().await?;
        let mut tx = connection.begin_with("BEGIN IMMEDIATE").await?;
        check_lease(&mut tx, lease).await?;
        let ack = crate::writes::write_all_unchecked(&mut tx, std::slice::from_ref(snapshot))
            .await?
            .remove(0);
        sqlx::query("UPDATE character_ownership SET state='offline' WHERE character_id=?1")
            .bind(i64::from(lease.character_id))
            .execute(&mut *tx)
            .await?;
        tx.commit().await.map_err(crate::store::commit_error)?;
        Ok((
            CharacterLease {
                state: OwnershipState::Offline,
                ..lease
            },
            ack,
        ))
    }
    /// Reconcile uncertain transitions without changing state. Restart takeover requires explicit orchestration.
    pub async fn character_lease(&self, id: u32) -> Result<Option<CharacterLease>, StoreError> {
        if let Some(game) = &self.game {
            return game
                .call(move |tx| tx.character_lease(id))
                .await
                .map_err(Into::into);
        }

        let row = sqlx::query("SELECT epoch,state FROM character_ownership WHERE character_id=?1")
            .bind(i64::from(id))
            .fetch_optional(&self.pool)
            .await?;
        row.map(|r| {
            Ok(CharacterLease {
                character_id: id,
                epoch: r.get("epoch"),
                state: match r.get::<String, _>("state").as_str() {
                    "offline" => OwnershipState::Offline,
                    "loading" => OwnershipState::Loading,
                    "online" => OwnershipState::Online,
                    "logging_out" => OwnershipState::LoggingOut,
                    _ => return Err(StoreError::OwnershipConflict),
                },
            })
        })
        .transpose()
    }
}
