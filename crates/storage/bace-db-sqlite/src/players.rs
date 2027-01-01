use crate::{SqliteStore, StoreError};
use bace_persistence::{CharacterLease, OwnershipState, PlayerSummary, SaveSnapshot};
use bace_storage_codec::{EntitySaveV1, PlayerSaveV1};
use sha2::{Digest, Sha256};
use sqlx::Row;

impl SqliteStore {
    /// Bounded durable reservation for starting gear, spawns, corpses and loot.
    /// Sequence values are never rolled back or recycled after cancellation.
    pub async fn allocate_dynamic_ids(&self, count: u16) -> Result<Vec<u32>, StoreError> {
        if let Some(game) = &self.game {
            return game
                .call(move |tx| tx.try_allocate_dynamic_ids(count))
                .await?
                .ok_or(StoreError::Invalid(
                    "dense imported dynamic IDs; retry allocation",
                ));
        }

        if count == 0 || count > 1024 {
            return Err(StoreError::Invalid("dynamic ID allocation count"));
        }
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let ids = reserve_dynamic_ids(&mut tx, usize::from(count)..=usize::from(count)).await?;
        tx.commit().await.map_err(crate::store::commit_error)?;
        ids.ok_or(StoreError::Invalid(
            "dense imported dynamic IDs; retry allocation",
        ))
    }
    /// Server-only identity allocation. A failed creation may leave a harmless gap.
    pub async fn allocate_player_id(&self) -> Result<u32, StoreError> {
        if let Some(game) = &self.game {
            return game
                .call(move |tx| tx.allocate_player_id())
                .await
                .map_err(Into::into);
        }

        let id: i64 = sqlx::query_scalar("UPDATE object_ids SET next_id=next_id+1 WHERE kind='player' AND next_id<=1610612735 RETURNING next_id-1")
            .fetch_one(&self.pool)
            .await?;
        u32::try_from(id).map_err(|_| StoreError::Invalid("player ID exhausted"))
    }

    /// Atomic account/name/slot reservation, frozen character and starting items.
    /// Creation rules, appearance and starting-gear eligibility are checked by gameplay.
    /// The server-allocated ID also names the durable creation receipt. An exact
    /// retry confirms creation without another write; the returned initial lease
    /// is historical, and login must acquire the current stored ownership epoch.
    pub async fn create_player(
        &self,
        player: &PlayerSaveV1,
        slot: impl Into<Option<u16>>,
        maximum_slots: u16,
        items: &[(EntitySaveV1, u32)],
    ) -> Result<CharacterLease, StoreError> {
        if let Some(game) = &self.game {
            let player = player.to_owned();
            let slot = slot.into();
            let items = items.to_owned();
            return game
                .call(move |tx| tx.create_player(&player, slot, maximum_slots, &items))
                .await
                .map_err(Into::into);
        }

        self.create_player_inner(player, slot.into(), maximum_slots, items, false)
            .await
    }

    /// Frozen starter templates use one-based ordinals, never live identities.
    /// Only this transaction can see the chosen GUIDs before commit. Rolling it
    /// back also rolls back the reservation, including on connection loss.
    pub async fn create_player_with_starters(
        &self,
        player: &PlayerSaveV1,
        slot: Option<u16>,
        maximum_slots: u16,
        templates: &[(EntitySaveV1, u32)],
    ) -> Result<CharacterLease, StoreError> {
        if let Some(game) = &self.game {
            let player = player.to_owned();
            let templates = templates.to_owned();
            return game
                .call(move |tx| {
                    tx.create_player_with_starters(&player, slot, maximum_slots, &templates)
                })
                .await
                .map_err(Into::into);
        }

        self.create_player_inner(player, slot, maximum_slots, templates, true)
            .await
    }

    async fn create_player_inner(
        &self,
        player: &PlayerSaveV1,
        slot: Option<u16>,
        maximum_slots: u16,
        items: &[(EntitySaveV1, u32)],
        assign_starters: bool,
    ) -> Result<CharacterLease, StoreError> {
        if maximum_slots == 0
            || maximum_slots > 100
            || slot.is_some_and(|slot| slot >= maximum_slots)
            || items.len() > 1023
        {
            return Err(StoreError::Invalid(
                "player slot or starting inventory limit",
            ));
        }
        let bytes = player
            .encode()
            .map_err(|_| StoreError::Invalid("frozen player save"))?;
        let mut snapshots = Vec::with_capacity(items.len() + 1);
        snapshots.push(SaveSnapshot {
            object_id: player.entity.object_id,
            mutation_revision: player.entity.mutation_revision,
            expected_version: 0,
            bytes,
        });
        let mut slots = std::collections::BTreeSet::new();
        for (item, item_slot) in items {
            let _ = creation_equipped(item, player.entity.object_id)?;
            let valid_id = if assign_starters {
                item.object_id == snapshots.len() as u32 && *item_slot == item.object_id - 1
            } else {
                (0x8000_0000..=0xffff_fffe).contains(&item.object_id)
            };
            if !slots.insert(*item_slot) || !valid_id {
                return Err(StoreError::Invalid("starting item ID or duplicate slot"));
            }
            snapshots.push(SaveSnapshot {
                object_id: item.object_id,
                mutation_revision: item.mutation_revision,
                expected_version: 0,
                bytes: item
                    .encode_item()
                    .map_err(|_| StoreError::Invalid("frozen item save"))?,
            });
        }
        crate::writes::validate(&snapshots)?;
        let mut hash = Sha256::new();
        if assign_starters {
            // Receipt identifies the immutable request before assignment. A
            // replay must work even when the gear has been moved or consumed.
            hash.update(b"betterace-character-starters-v1");
            hash.update(maximum_slots.to_le_bytes());
        } else {
            hash.update(b"betterace-character-create-v1");
        }
        hash.update(slot.unwrap_or(u16::MAX).to_le_bytes());
        let mut ordered: Vec<_> = snapshots.iter().collect();
        ordered.sort_by_key(|snapshot| snapshot.object_id);
        for snapshot in ordered {
            hash.update(snapshot.object_id.to_le_bytes());
            hash.update((snapshot.bytes.len() as u64).to_le_bytes());
            hash.update(&snapshot.bytes);
            if let Some((_, item_slot)) = items
                .iter()
                .find(|(item, _)| item.object_id == snapshot.object_id)
            {
                hash.update(item_slot.to_le_bytes());
            }
        }
        let fingerprint: [u8; 32] = hash.finalize().into();
        let operation_id = format!("character-create:{}", player.entity.object_id);
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let inserted = sqlx::query("INSERT INTO durable_operations(operation_id,request_fingerprint) VALUES(?1,?2) ON CONFLICT DO NOTHING")
            .bind(&operation_id).bind(fingerprint.as_slice()).execute(&mut *tx).await?.rows_affected();
        if inserted == 0 {
            let old: Vec<u8> = sqlx::query_scalar(
                "SELECT request_fingerprint FROM durable_operations WHERE operation_id=?1",
            )
            .bind(&operation_id)
            .fetch_one(&mut *tx)
            .await?;
            if old != fingerprint {
                return Err(StoreError::OperationMismatch);
            }
            tx.commit().await.map_err(crate::store::commit_error)?;
            return Ok(CharacterLease {
                character_id: player.entity.object_id,
                epoch: 0,
                state: OwnershipState::Offline,
            });
        }
        let canonical_name = player.name.to_lowercase();
        sqlx::query(
            "UPDATE players SET retired=1 WHERE retired=0 AND delete_at<=unixepoch()
              AND (account_id=?1 OR canonical_name=?2)",
        )
        .bind(player.account_id as i64)
        .bind(&canonical_name)
        .execute(&mut *tx)
        .await?;
        let enabled: Option<bool> =
            sqlx::query_scalar("SELECT NOT disabled FROM accounts WHERE id=?1")
                .bind(player.account_id as i64)
                .fetch_optional(&mut *tx)
                .await?;
        if enabled != Some(true) {
            return Err(StoreError::Invalid("account missing or disabled"));
        }
        let slot = match slot {
            Some(slot) => i64::from(slot),
            None => sqlx::query_scalar(
                "WITH RECURSIVE slots(slot) AS (
                    SELECT 0 UNION ALL SELECT slot + 1 FROM slots WHERE slot + 1 < ?1
                )
                SELECT slots.slot FROM slots
                WHERE NOT EXISTS (SELECT 1 FROM players
                    WHERE account_id=?2 AND slot=slots.slot AND retired=0)
                ORDER BY slots.slot LIMIT 1",
            )
            .bind(i64::from(maximum_slots))
            .bind(player.account_id as i64)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(StoreError::CharacterSlotsFull)?,
        };
        if assign_starters && !items.is_empty() {
            let ids = reserve_dynamic_ids(&mut tx, items.len()..=items.len())
                .await?
                .ok_or(StoreError::Invalid("too many imported starter IDs"))?;
            for (((template, _), snapshot), id) in items.iter().zip(&mut snapshots[1..]).zip(ids) {
                let mut item = template.clone();
                item.object_id = id;
                snapshot.object_id = id;
                snapshot.bytes = item
                    .encode_item()
                    .map_err(|_| StoreError::Invalid("assigned starter item"))?;
            }
            crate::writes::validate(&snapshots)?;
        }
        crate::writes::write_all(&mut tx, &snapshots).await?;
        sqlx::query("INSERT INTO character_ownership(character_id) VALUES(?1)")
            .bind(i64::from(player.entity.object_id))
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO players(object_id,account_id,name,canonical_name,slot) VALUES(?1,?2,?3,?4,?5)")
            .bind(i64::from(player.entity.object_id)).bind(player.account_id as i64)
            .bind(&player.name).bind(canonical_name).bind(slot).execute(&mut *tx).await?;
        let mut main_slot = 0u32;
        let mut pack_slot = 0u32;
        for ((item, _), snapshot) in items.iter().zip(&snapshots[1..]) {
            let equipped = creation_equipped(item, player.entity.object_id)?;
            let pack = equipped == 0 && creation_pack_slot(item);
            let slot = if pack {
                let slot = pack_slot;
                pack_slot = pack_slot
                    .checked_add(1)
                    .ok_or(StoreError::Invalid("starting pack slots"))?;
                slot
            } else {
                let slot = main_slot;
                main_slot = main_slot
                    .checked_add(1)
                    .ok_or(StoreError::Invalid("starting inventory slots"))?;
                slot
            };
            sqlx::query("INSERT INTO item_ownership(item_id,container_id,slot,pack_slot,equipped) VALUES(?1,?2,?3,?4,?5)")
                .bind(i64::from(snapshot.object_id))
                .bind(i64::from(player.entity.object_id))
                .bind(i64::from(slot))
                .bind(pack)
                .bind(i64::from(equipped))
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await.map_err(crate::store::commit_error)?;
        Ok(CharacterLease {
            character_id: player.entity.object_id,
            epoch: 0,
            state: OwnershipState::Offline,
        })
    }

    pub async fn players_for_account(
        &self,
        account_id: u64,
    ) -> Result<Vec<PlayerSummary>, StoreError> {
        self.players_for_account_time(account_id, None).await
    }

    pub async fn players_for_account_time(
        &self,
        account_id: u64,
        now: Option<i64>,
    ) -> Result<Vec<PlayerSummary>, StoreError> {
        if let Some(game) = &self.game {
            return game
                .call(move |tx| tx.players_for_account_time(account_id, now))
                .await
                .map_err(Into::into);
        }

        let account = i64::try_from(account_id).map_err(|_| StoreError::Invalid("account ID"))?;
        let expired: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM players WHERE account_id=?1 AND retired=0
                           AND delete_at<=coalesce(?2,unixepoch()))",
        )
        .bind(account)
        .bind(now)
        .fetch_one(&self.pool)
        .await?;
        if expired {
            sqlx::query(
                "UPDATE players SET retired=1 WHERE account_id=?1 AND retired=0
                   AND delete_at<=coalesce(?2,unixepoch())",
            )
            .bind(account)
            .bind(now)
            .execute(&self.pool)
            .await?;
        }
        let rows = sqlx::query(
            "SELECT object_id,name,slot,is_plussed,delete_at,roster_revision FROM players
             WHERE account_id=?1 AND retired=0 AND (delete_at IS NULL OR delete_at>coalesce(?2,unixepoch()))
             ORDER BY slot LIMIT 100",
        )
        .bind(account).bind(now).fetch_all(&self.pool).await?;
        rows.into_iter()
            .map(|r| {
                Ok(PlayerSummary {
                    is_plussed: r.get("is_plussed"),
                    object_id: u32::try_from(r.get::<i64, _>("object_id"))
                        .map_err(|_| StoreError::Invalid("player ID"))?,
                    account_id,
                    name: r.get("name"),
                    slot: r.get::<i16, _>("slot") as u16,
                    delete_at: r.get::<Option<i64>, _>("delete_at").map(|time| time as u64),
                    roster_revision: r.get("roster_revision"),
                })
            })
            .collect()
    }

    /// Compare the exact roster identity and revision that the session displayed.
    /// An ambiguous commit can retry the same request and observe its exact next state.
    pub async fn change_character_deletion(
        &self,
        expected: &PlayerSummary,
        now: u64,
        delete: bool,
    ) -> Result<(), StoreError> {
        if let Some(game) = &self.game {
            let expected = expected.to_owned();
            return game
                .call(move |tx| tx.change_character_deletion(&expected, now, delete))
                .await
                .map_err(Into::into);
        }

        let account =
            i64::try_from(expected.account_id).map_err(|_| StoreError::Invalid("account ID"))?;
        let now = i64::try_from(now).map_err(|_| StoreError::Invalid("roster clock"))?;
        let previous = expected
            .delete_at
            .map(i64::try_from)
            .transpose()
            .map_err(|_| StoreError::Invalid("character deletion deadline"))?;
        let next = if delete && previous.is_none() {
            Some(
                now.checked_add(3600)
                    .ok_or(StoreError::Invalid("character deletion deadline"))?,
            )
        } else if !delete && previous.is_some_and(|deadline| deadline > now) {
            None
        } else {
            return Err(StoreError::OwnershipConflict);
        };
        let revision = expected
            .roster_revision
            .checked_add(1)
            .ok_or(StoreError::Invalid("character roster revision"))?;
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let changed = sqlx::query(
            "UPDATE players SET delete_at=?1,roster_revision=?2
             WHERE object_id=?3 AND account_id=?4 AND retired=0
               AND roster_revision=?5 AND delete_at IS ?6
               AND EXISTS (SELECT 1 FROM character_ownership
                           WHERE character_id=?3 AND state='offline')",
        )
        .bind(next)
        .bind(revision)
        .bind(i64::from(expected.object_id))
        .bind(account)
        .bind(expected.roster_revision)
        .bind(previous)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if changed == 0 {
            let applied: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM players WHERE object_id=?1 AND account_id=?2
                               AND retired=0 AND roster_revision=?3 AND delete_at IS ?4)",
            )
            .bind(i64::from(expected.object_id))
            .bind(account)
            .bind(revision)
            .bind(next)
            .fetch_one(&mut *tx)
            .await?;
            if !applied {
                return Err(StoreError::OwnershipConflict);
            }
        }
        tx.commit().await.map_err(crate::store::commit_error)
    }

    /// Identity check for authenticated character selection, before acquiring a lease.
    pub async fn account_owns_player(
        &self,
        account_id: u64,
        character_id: u32,
    ) -> Result<bool, StoreError> {
        if let Some(game) = &self.game {
            return game
                .call(move |tx| tx.account_owns_player(account_id, character_id))
                .await
                .map_err(Into::into);
        }

        let account = i64::try_from(account_id).map_err(|_| StoreError::Invalid("account ID"))?;
        Ok(sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM players WHERE account_id=?1 AND object_id=?2
                          AND retired=0 AND delete_at IS NULL)",
        )
        .bind(account)
        .bind(i64::from(character_id))
        .fetch_one(&self.pool)
        .await?)
    }
}

/// ACE WeenieExtensions.RequiresBackpackSlotOrIsContainer: containers occupy
/// the side pack, as do items with PropertyBool.RequiresBackpackSlot (81).
pub(crate) fn creation_pack_slot(item: &EntitySaveV1) -> bool {
    item.state.weenie_type == 21
        || item
            .state
            .properties
            .bools
            .iter()
            .any(|property| property.id == 81 && property.value)
}

/// Creation snapshots are frozen V1 items. Only an explicit player Wielder
/// identity makes an item equipped; template ValidLocations alone never does.
pub(crate) fn creation_equipped(item: &EntitySaveV1, player: u32) -> Result<u32, StoreError> {
    let holder = item
        .state
        .properties
        .instance_ids
        .iter()
        .find(|p| p.id == 3);
    let container = item
        .state
        .properties
        .instance_ids
        .iter()
        .find(|p| p.id == 2);
    let location = item.state.properties.ints.iter().find(|p| p.id == 10);
    match holder {
        Some(holder) if holder.value == player && container.is_none() => {
            let value = location
                .and_then(|p| u32::try_from(p.value).ok())
                .filter(|value| *value != 0)
                .ok_or(StoreError::Invalid("starting equipment location"))?;
            Ok(value)
        }
        Some(_) => Err(StoreError::Invalid("starting equipment owner")),
        None => Ok(0),
    }
}

impl SqliteStore {
    /// Read the display flag only under the exact loading/online ownership fence.
    /// This flag does not authorize any staff command or grant an access level.
    pub async fn player_is_plussed(
        &self,
        lease: CharacterLease,
        account_id: u64,
    ) -> Result<bool, StoreError> {
        if let Some(game) = &self.game {
            return game
                .call(move |tx| tx.player_is_plussed(lease, account_id))
                .await
                .map_err(Into::into);
        }

        if !matches!(
            lease.state,
            OwnershipState::Loading | OwnershipState::Online
        ) {
            return Err(StoreError::OwnershipConflict);
        }
        let account = i64::try_from(account_id).map_err(|_| StoreError::Invalid("account ID"))?;
        sqlx::query_scalar(
            "SELECT p.is_plussed
             FROM players p JOIN character_ownership o ON o.character_id=p.object_id
             WHERE p.object_id=?1 AND p.account_id=?2 AND o.epoch=?3 AND o.state=?4",
        )
        .bind(i64::from(lease.character_id))
        .bind(account)
        .bind(lease.epoch)
        .bind(lease.state.as_str())
        .fetch_optional(&self.pool)
        .await?
        .ok_or(StoreError::OwnershipConflict)
    }
}

/// Caller holds BEGIN IMMEDIATE. Only projectile refills accept a short batch.
/// Only advance from the current high-water mark. Never infer a recyclable
/// hole below it. Bound extra probes for imported objects to one block.
pub(crate) async fn reserve_dynamic_ids(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    requested: std::ops::RangeInclusive<usize>,
) -> Result<Option<Vec<u32>>, StoreError> {
    let count = *requested.end();
    let first: i64 = sqlx::query_scalar(
        "SELECT next_id FROM object_ids WHERE kind='dynamic' AND next_id BETWEEN 2147483648 AND 4294967294",
    )
    .fetch_optional(&mut **tx)
    .await?
    .ok_or(StoreError::Invalid("dynamic ID exhausted"))?;
    let limit = (first + count as i64 + 1024).min(i64::from(u32::MAX));
    let occupied: Vec<i64> = sqlx::query_scalar(
        "SELECT object_id FROM entity_snapshots WHERE object_id>=?1 AND object_id<?2 ORDER BY object_id",
    )
    .bind(first).bind(limit).fetch_all(&mut **tx).await?;
    // On an unusually dense import, standalone reservations must still make
    // forward progress. Keep any free suffix for the retry. A creation rolls
    // the entire transaction back instead.
    let last_import = occupied.last().copied();
    let mut occupied = occupied.into_iter().peekable();
    let ids: Vec<_> = (first..limit)
        .filter(|id| occupied.next_if_eq(id).is_none())
        .take(count)
        .map(|id| id as u32)
        .collect();
    let (next, result) = match ids.last() {
        Some(last) if requested.contains(&ids.len()) => (i64::from(*last) + 1, Some(ids)),
        _ if limit == i64::from(u32::MAX) => {
            return Err(StoreError::Invalid("dynamic ID exhausted"));
        }
        _ => (
            last_import.ok_or(StoreError::Invalid("dynamic ID range"))? + 1,
            None,
        ),
    };
    sqlx::query("UPDATE object_ids SET next_id=?1 WHERE kind='dynamic'")
        .bind(next)
        .execute(&mut **tx)
        .await?;
    Ok(result)
}
