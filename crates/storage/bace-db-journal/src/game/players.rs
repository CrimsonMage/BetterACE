use super::{Error, Key as K, Transaction, unix_time};
use bace_persistence::*;
use bace_storage_codec::{EntitySaveV1, PlayerSaveV1};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerIdentity {
    pub object_id: u32,
    pub account_id: u64,
    pub name: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlayerIdentityQuery {
    Name(String),
    Character(u32),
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
pub(crate) fn creation_equipped(item: &EntitySaveV1, player: u32) -> Result<u32, Error> {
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
                .ok_or(Error::Invalid("starting equipment location"))?;
            Ok(value)
        }
        Some(_) => Err(Error::Invalid("starting equipment owner")),
        None => Ok(0),
    }
}

#[derive(Serialize, Deserialize)]
struct PlayerV1 {
    account: u64,
    name: String,
    slot: u16,
    revision: i64,
    delete: Option<u64>,
    retired: bool,
    plussed: bool,
}
impl PlayerV1 {
    fn summary(&self, id: u32) -> PlayerSummary {
        PlayerSummary {
            account_id: self.account,
            name: self.name.clone(),
            slot: self.slot,
            object_id: id,
            roster_revision: self.revision,
            delete_at: self.delete,
            is_plussed: self.plussed,
        }
    }
}
impl Transaction<'_> {
    pub fn allocate_player_id(&mut self) -> Result<u32, Error> {
        self.stage(|tx| {
            let id = tx.get::<u32>(K::NextAlias)?.unwrap_or(0x5000_0001);
            if id > 0x5fff_ffff {
                return Err(Error::Full);
            }
            tx.put(K::NextAlias, id + 1)?;
            Ok(id)
        })
    }
    pub fn allocate_dynamic_ids(&mut self, count: u16) -> Result<Vec<u32>, Error> {
        self.stage(|tx| tx.try_allocate_dynamic_ids(count)?.ok_or(Error::Full))
    }
    pub fn try_allocate_dynamic_ids(&mut self, count: u16) -> Result<Option<Vec<u32>>, Error> {
        self.stage(|tx| {
            if !(1..=1024).contains(&count) {
                return Err(Error::Invalid("dynamic count"));
            }
            let mut next = tx.get::<u32>(K::NextDynamic)?.unwrap_or(0x8000_0000);
            let mut out = Vec::with_capacity(count.into());
            for _ in 0..usize::from(count) + 1024 {
                if next == u32::MAX {
                    break;
                }
                if tx.raw(&K::Row(next)).is_none()
                    && tx.raw(&K::Projectile(next)).is_none()
                    && tx.raw(&K::VendorMarker(next)).is_none()
                {
                    out.push(next);
                }
                next += 1;
                if out.len() == usize::from(count) {
                    tx.put(K::NextDynamic, next)?;
                    return Ok(Some(out));
                }
            }
            tx.put(K::NextDynamic, out.first().copied().unwrap_or(next))?;
            Ok(None)
        })
    }
    pub fn create_player(
        &mut self,
        player: &PlayerSaveV1,
        slot: Option<u16>,
        maximum_slots: u16,
        items: &[(EntitySaveV1, u32)],
    ) -> Result<CharacterLease, Error> {
        self.stage(|tx| tx.create_player_inner(player, slot, maximum_slots, items, false))
    }
    pub fn create_player_with_starters(
        &mut self,
        player: &PlayerSaveV1,
        slot: Option<u16>,
        maximum_slots: u16,
        items: &[(EntitySaveV1, u32)],
    ) -> Result<CharacterLease, Error> {
        self.stage(|tx| tx.create_player_inner(player, slot, maximum_slots, items, true))
    }
    fn create_player_inner(
        &mut self,
        player: &PlayerSaveV1,
        slot: Option<u16>,
        maximum_slots: u16,
        items: &[(EntitySaveV1, u32)],
        assign_starters: bool,
    ) -> Result<CharacterLease, Error> {
        if maximum_slots == 0
            || maximum_slots > 100
            || slot.is_some_and(|slot| slot >= maximum_slots)
            || items.len() > 1023
        {
            return Err(Error::Invalid("player slot or starting inventory limit"));
        }
        let bytes = player
            .encode()
            .map_err(|_| Error::Invalid("frozen player save"))?;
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
                return Err(Error::Invalid("starting item ID or duplicate slot"));
            }
            snapshots.push(SaveSnapshot {
                object_id: item.object_id,
                mutation_revision: item.mutation_revision,
                expected_version: 0,
                bytes: item
                    .encode_item()
                    .map_err(|_| Error::Invalid("frozen item save"))?,
            });
        }
        super::saves::validate(&snapshots)?;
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

        let id = player.entity.object_id;
        let lease = CharacterLease {
            character_id: id,
            epoch: 0,
            state: OwnershipState::Offline,
        };
        if self.receipted(&operation_id, fingerprint)? {
            return Ok(lease);
        }
        if !(0x50000001..=0x5fff_ffff).contains(&id)
            || player.name.is_empty()
            || player.name.len() > 100
            || player.name.contains('\0')
            || !self.enabled(player.account_id)?
        {
            return Err(Error::Invalid("player identity"));
        }
        if id >= self.get::<u32>(K::NextAlias)?.unwrap_or(0x50000001) {
            self.put(K::NextAlias, id + 1)?;
        }
        let name = K::Name(player.name.to_lowercase());
        let now = unix_time()?;
        if let Some(existing) = self.get::<u32>(name.clone())?
            && !self.retire_if_due(existing, now)?
        {
            return Err(Error::NameConflict);
        }
        let roster = self.players_for_account_time(player.account_id, Some(now))?;
        let slot = slot
            .or_else(|| (0..maximum_slots).find(|s| roster.iter().all(|p| p.slot != *s)))
            .ok_or(Error::CharacterSlotsFull)?;
        if roster.iter().any(|p| p.slot == slot) {
            return Err(Error::CharacterSlotsFull);
        }
        if assign_starters && !items.is_empty() {
            let ids = self.allocate_dynamic_ids(items.len() as u16)?;
            for ((s, (template, _)), assigned) in snapshots[1..].iter_mut().zip(items).zip(ids) {
                let mut item = template.clone();
                item.object_id = assigned;
                s.object_id = assigned;
                s.bytes = item
                    .encode_item()
                    .map_err(|_| Error::Invalid("starting template"))?;
            }
        }
        super::saves::validate(&snapshots)?;
        self.write_rows(&snapshots)?;
        self.set_lease(lease)?;
        self.put(name, id)?;
        self.put(
            K::Player(id),
            PlayerV1 {
                account: player.account_id,
                name: player.name.clone(),
                slot,
                revision: 1,
                delete: None,
                retired: false,
                plussed: false,
            },
        )?;
        self.put(K::Roster(player.account_id, slot), id)?;
        let mut slots = [0u32; 2];
        for ((item, _), s) in items.iter().zip(&snapshots[1..]) {
            let equipped = creation_equipped(item, id)?;
            let pack_slot = equipped == 0 && creation_pack_slot(item);
            let slot = &mut slots[usize::from(pack_slot)];
            self.attach(
                s.object_id,
                DurableItemPlace::Contained {
                    container: id,
                    slot: *slot,
                    pack_slot,
                    equipped,
                },
            )?;
            *slot += 1;
        }
        Ok(lease)
    }
    fn retire_if_due(&mut self, id: u32, now: i64) -> Result<bool, Error> {
        let mut p: PlayerV1 = self.required(K::Player(id))?;
        if p.retired {
            return Ok(true);
        }
        if p.delete.is_none_or(|d| i128::from(d) > i128::from(now)) {
            return Ok(false);
        }
        p.retired = true;
        self.remove(K::Name(p.name.to_lowercase()));
        self.remove(K::Roster(p.account, p.slot));
        self.put(K::Player(id), p)?;
        Ok(true)
    }
    pub fn players_for_account_time(
        &mut self,
        id: u64,
        now: Option<i64>,
    ) -> Result<Vec<PlayerSummary>, Error> {
        self.stage(|tx| {
            let now = now.unwrap_or(unix_time()?);
            let mut players = Vec::new();
            for k in tx.keys(K::Roster(id, 0), K::Roster(id, 99), 100) {
                let alias = tx.required(k)?;
                if !tx.retire_if_due(alias, now)? {
                    players.push(tx.required::<PlayerV1>(K::Player(alias))?.summary(alias));
                }
            }
            Ok(players)
        })
    }
    pub fn change_character_deletion(
        &mut self,
        expected: &PlayerSummary,
        now: u64,
        delete: bool,
    ) -> Result<(), Error> {
        self.stage(|tx| {
            let id = expected.object_id;
            let mut p: PlayerV1 = tx.required(K::Player(id))?;
            let next = if delete && expected.delete_at.is_none() {
                Some(
                    now.checked_add(3600)
                        .filter(|t| *t <= i64::MAX as u64)
                        .ok_or(Error::Invalid("deletion time"))?,
                )
            } else if !delete && expected.delete_at.is_some_and(|d| d > now) {
                None
            } else {
                return Err(Error::OwnershipConflict);
            };
            let revision = expected
                .roster_revision
                .checked_add(1)
                .ok_or(Error::OwnershipConflict)?;
            if p.retired || p.account != expected.account_id {
                return Err(Error::OwnershipConflict);
            }
            if p.revision == revision && p.delete == next {
                return Ok(());
            }
            if p.summary(id) != *expected
                || tx
                    .character_lease(id)?
                    .is_none_or(|l| l.state != OwnershipState::Offline)
            {
                return Err(Error::OwnershipConflict);
            }
            p.delete = next;
            p.revision = revision;
            tx.put(K::Player(id), p)
        })
    }
    pub fn account_owns_player(&self, account: u64, id: u32) -> Result<bool, Error> {
        Ok(self
            .get::<PlayerV1>(K::Player(id))?
            .is_some_and(|p| !p.retired && p.account == account && p.delete.is_none()))
    }
    pub fn player_is_plussed(&self, l: CharacterLease, account: u64) -> Result<bool, Error> {
        self.check_lease(l)?;
        let p: PlayerV1 = self.required(K::Player(l.character_id))?;
        if account != p.account
            || !matches!(l.state, OwnershipState::Loading | OwnershipState::Online)
        {
            return Err(Error::OwnershipConflict);
        }
        Ok(p.plussed)
    }
    pub fn lookup_player_identity(
        &self,
        q: &PlayerIdentityQuery,
    ) -> Result<Option<PlayerIdentity>, Error> {
        let id = match q {
            PlayerIdentityQuery::Name(s) => {
                if s.is_empty() || s.len() > 100 || s.contains('\0') {
                    return Err(Error::Invalid("name"));
                }
                let Some(id) = self.get(K::Name(s.trim_start_matches('+').to_lowercase()))? else {
                    return Ok(None);
                };
                id
            }
            PlayerIdentityQuery::Character(id) => *id,
        };
        if !(0x5000_0001..=0x5fff_ffff).contains(&id) {
            return Err(Error::Invalid("player ID"));
        }
        Ok(self
            .get::<PlayerV1>(K::Player(id))?
            .filter(|p| {
                matches!(q, PlayerIdentityQuery::Character(_)) || (!p.retired && p.delete.is_none())
            })
            .map(|p| PlayerIdentity {
                object_id: id,
                account_id: p.account,
                name: p.name,
            }))
    }
    pub fn lookup_player_identities(&self, ids: &[u32]) -> Result<Vec<PlayerIdentity>, Error> {
        let sorted: BTreeSet<_> = ids.iter().copied().collect();
        if ids.len() > 1024 || sorted.len() != ids.len() {
            return Err(Error::Invalid("social batch"));
        }
        sorted
            .into_iter()
            .filter_map(|id| {
                self.lookup_player_identity(&PlayerIdentityQuery::Character(id))
                    .transpose()
            })
            .collect()
    }
    pub fn summary(&self, guid: bace_types::ObjectGuid) -> Result<Option<(String, i64)>, Error> {
        let Some(identity) = self.identity_for_guid(guid)? else {
            return Ok(None);
        };
        let id = identity.alias.0;
        let Some(p) = self
            .get::<PlayerV1>(K::Player(id))?
            .filter(|p| !p.retired && p.delete.is_none())
        else {
            return Ok(None);
        };
        Ok(Some((p.name, self.version(id)?)))
    }
}
impl Transaction<'_> {
    pub(super) fn active_player(&self, id: u32) -> Result<bool, Error> {
        Ok(self
            .get::<PlayerV1>(K::Player(id))?
            .is_some_and(|p| !p.retired && p.delete.is_none()))
    }
}
