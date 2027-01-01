//! Independent CP04 owner. No SQL database, pool, file or metadata mirror.
use crate::{
    Error, Journal, Limits, Stats,
    catalog::Record,
    checkpoint::Format,
    frame,
    store::{MAX_BYTES, PAYLOAD, ROWS},
};
use bace_auth::{AccountName, AccountRecord, CreateAccountOutcome, NewAccount};
use bace_persistence::{
    CharacterLease, CharacterLoad, InventoryLoadLimits, ItemLocation, LoadedInventory,
    OnlineLoginReceipt, OwnedSaveBatch, OwnershipState, PlayerSummary, SaveAck, SaveSnapshot,
    StoredAggregate, StoredInventoryItem,
};
use bace_storage_codec::{ItemPlacementV2, ItemSaveV5, PlayerSaveV6};
use bace_types::{EntityId, ObjectGuid, ObjectIdentity};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, path::Path};

pub struct PlayerDatabase(pub(crate) Journal);
impl PlayerDatabase {
    pub fn create(dir: &Path, limits: Limits) -> Result<Self, Error> {
        Journal::create_segmented(dir, [], limits, Format::Database).map(Self)
    }
    pub fn open(dir: &Path, limits: Limits) -> Result<Self, Error> {
        let j = Journal::open(dir, limits)?;
        j.catalog_read(|_| ())?;
        j.fence_interrupted().map(Self)
    }
    pub fn stats(&self) -> Stats {
        self.0.stats()
    }
    pub fn checkpoint(&mut self) -> Result<(), Error> {
        self.0.checkpoint()
    }
    pub fn drain(&mut self) -> Result<(), Error> {
        self.0.finish_checkpoint()
    }
    pub fn find_account(&self, name: &AccountName) -> Result<Option<AccountRecord>, Error> {
        self.0.healthy()?;
        self.account_reader().find(name)
    }
    pub fn account_reader(&self) -> AccountReader {
        AccountReader(std::sync::Arc::downgrade(&self.0.index))
    }
    pub fn create_account(&mut self, new: NewAccount) -> Result<CreateAccountOutcome, Error> {
        if self.find_account(&new.name)?.is_some() {
            return Ok(CreateAccountOutcome::AlreadyExists);
        }
        self.0
            .record(Record::Account(new.name.clone(), new.password_hash), &[])?;
        self.find_account(&new.name)?
            .map(CreateAccountOutcome::Created)
            .ok_or(Error::Corrupt("account publication"))
    }
    pub fn allocate_player_id(&mut self) -> Result<u32, Error> {
        let id = self.0.catalog_read(|c| c.next)?;
        self.0.record(Record::Allocate(id), &[])?;
        Ok(id)
    }
    pub fn roster(&self, account: u64) -> Result<Vec<PlayerSummary>, Error> {
        self.0.catalog_read(|c| {
            let mut rows: Vec<_> = c
                .rosters
                .get(&account)
                .into_iter()
                .flatten()
                .map(|id| c.players[id].clone())
                .collect();
            rows.sort_by_key(|p| p.slot);
            rows
        })
    }
    pub fn account_owns_player(&self, account: u64, id: u32) -> Result<bool, Error> {
        self.0.catalog_read(|c| {
            c.players
                .get(&id)
                .is_some_and(|p| p.account_id == account && p.delete_at.is_none())
        })
    }
    pub fn change_deletion(
        &mut self,
        expected: &PlayerSummary,
        now: u64,
        delete: bool,
    ) -> Result<(), Error> {
        let id = expected.object_id;
        if self
            .character_lease(id)?
            .is_none_or(|l| l.state != OwnershipState::Offline)
            || !self
                .0
                .catalog_read(|c| c.players.get(&id) == Some(expected))?
            || expected.delete_at.is_some_and(|at| at <= now)
        {
            return Err(Error::Conflict(id));
        }
        let at = if delete {
            now.checked_add(3600)
                .ok_or(Error::Invalid("deletion time"))?
        } else {
            0
        };
        self.0.record(
            Record::Deletion(
                id,
                expected
                    .roster_revision
                    .checked_add(1)
                    .ok_or(Error::Conflict(id))?,
                at,
            ),
            &[],
        )
    }
    pub fn character_by_name(&self, name: &str) -> Result<Option<u32>, Error> {
        if name.is_empty() || name.len() > 100 {
            return Err(Error::Invalid("player name"));
        }
        let Some(id) = self.0.character_by_name(name)? else {
            return Ok(None);
        };
        self.0.catalog_read(|c| {
            c.players
                .get(&id)
                .filter(|p| p.delete_at.is_none())
                .map(|p| p.object_id)
        })
    }
    pub fn summary(&self, guid: ObjectGuid) -> Result<Option<(String, i64)>, Error> {
        self.0.healthy()?;
        self.summary_reader().summary(guid)
    }
    pub fn summary_reader(&self) -> SummaryReader {
        SummaryReader(std::sync::Arc::downgrade(&self.0.index))
    }
    pub fn identity(&self, id: u32) -> Result<ObjectIdentity, Error> {
        self.0.healthy()?;
        let i = self.0.index.read().map_err(|_| Error::Poisoned)?;
        let row = i.get(&id).ok_or(Error::Conflict(id))?;
        Ok(ObjectIdentity {
            alias: EntityId(id),
            guid: row.guid,
        })
    }
    pub fn receipt(&self, key: &str) -> Result<Option<[u8; 32]>, Error> {
        self.0.catalog_read(|c| c.receipts.get(key).copied())
    }
    /// Identity allocation precedes registration. The actor and contained items
    /// arrive in parent-first order. Exact retries return the original lease.
    pub fn register(
        &mut self,
        rows: &[(ObjectIdentity, Vec<u8>)],
        slot: Option<u16>,
        maximum: u16,
    ) -> Result<CharacterLease, Error> {
        if !(1..=100).contains(&maximum)
            || slot.is_some_and(|s| s >= maximum)
            || !(1..=ROWS).contains(&rows.len())
            || rows.iter().any(|(_, b)| b.len() > PAYLOAD)
            || rows.iter().map(|(_, b)| b.len()).sum::<usize>() > MAX_BYTES
        {
            return Err(Error::Invalid("registration bounds"));
        }
        let actor = PlayerSaveV6::decode(&rows[0].1).map_err(|_| Error::Invalid("actor"))?;
        let account = actor.player.account_id;
        let id = rows[0].0.alias.0;
        let mut frame = Vec::new();
        frame::encode_creation(&mut frame, 1, rows);
        let fingerprint = Sha256::new()
            .chain_update(b"registration-v1")
            .chain_update(maximum.to_le_bytes())
            .chain_update(slot.unwrap_or(u16::MAX).to_le_bytes())
            .chain_update(&frame)
            .finalize()
            .into();
        let initial = CharacterLease {
            character_id: id,
            epoch: 0,
            state: OwnershipState::Offline,
        };
        if let Some(previous) = self.receipt(&format!("register/{id}"))? {
            return if previous == fingerprint {
                Ok(initial)
            } else {
                Err(Error::Conflict(id))
            };
        }
        let roster = self.roster(account)?;
        let slot = slot
            .or_else(|| (0..maximum).find(|s| roster.iter().all(|p| p.slot != *s)))
            .ok_or(Error::Invalid("roster full"))?;
        let body = &frame[frame::HEADER..frame.len() - frame::FOOTER];
        crate::creation::Creation::parse(
            &*self.0.index.read().map_err(|_| Error::Poisoned)?,
            0,
            rows.len(),
            body,
        )?;
        let mut payload = Vec::with_capacity(4 + body.len());
        payload.extend((rows.len() as u32).to_le_bytes());
        payload.extend(body);
        self.0.record(
            Record::Register {
                account,
                id,
                slot,
                name: actor.player.name.clone(),
                guid: rows[0].0.guid,
                fingerprint,
            },
            &payload,
        )?;
        Ok(initial)
    }
    pub fn character_lease(&self, id: u32) -> Result<Option<CharacterLease>, Error> {
        self.0.character_lease(id)
    }
    pub fn begin_login(
        &mut self,
        account: u64,
        offline: CharacterLease,
    ) -> Result<CharacterLoad, Error> {
        let id = offline.character_id;
        if !self.account_owns_player(account, id)? {
            return Err(Error::Conflict(id));
        }
        let snapshot = self.0.load(id)?.ok_or(Error::Conflict(id))?;
        let actor =
            PlayerSaveV6::decode(&snapshot.bytes).map_err(|_| Error::Corrupt("login snapshot"))?;
        if actor.player.account_id != account || actor.player.entity.object_id != id {
            return Err(Error::Corrupt("player account"));
        }
        let identity = self.identity(id)?;
        let lease = self.0.begin_login(offline)?;
        Ok(CharacterLoad {
            lease,
            identity,
            snapshot,
            cached_xp: 0,
        })
    }
    pub fn inventory(
        &mut self,
        lease: CharacterLease,
        limits: InventoryLoadLimits,
    ) -> Result<LoadedInventory, Error> {
        let mut depths = HashMap::from([(lease.character_id, 0usize)]);
        let mut total = 0;
        let mut items = Vec::new();
        for aggregate in self.0.load_owner(lease)?.into_iter().skip(1) {
            total += aggregate.bytes.len();
            if total > limits.max_total_bytes || items.len() >= limits.max_items {
                return Err(Error::Invalid("inventory limits"));
            }
            let item =
                ItemSaveV5::decode(&aggregate.bytes).map_err(|_| Error::Corrupt("inventory"))?;
            let ItemPlacementV2::Contained {
                container,
                slot,
                pack_slot,
                equipped,
            } = item.placement
            else {
                return Err(Error::Corrupt("containment"));
            };
            let depth = depths.get(&container).ok_or(Error::Corrupt("parent"))? + 1;
            if depth > limits.max_depth || item.entity.object_id != aggregate.object_id {
                return Err(Error::Invalid("inventory depth or identity"));
            }
            depths.insert(aggregate.object_id, depth);
            items.push(StoredInventoryItem {
                identity: self.identity(aggregate.object_id)?,
                aggregate,
                depth: depth as u16,
                location: ItemLocation { container, slot },
                pack_slot,
                equipped,
            });
        }
        Ok(LoadedInventory { lease, items })
    }
    pub fn load(&mut self, id: u32) -> Result<Option<StoredAggregate>, Error> {
        self.0.load(id)
    }
    pub fn load_owner(&mut self, lease: CharacterLease) -> Result<Vec<StoredAggregate>, Error> {
        self.0.load_owner(lease)
    }
    pub fn finish_login(&mut self, l: CharacterLease) -> Result<OnlineLoginReceipt, Error> {
        self.0.finish_login_receipt(l)
    }
    pub fn abort_loading(&mut self, l: CharacterLease) -> Result<CharacterLease, Error> {
        self.0.abort_loading(l)
    }
    pub fn online_login_receipt(&self, l: CharacterLease) -> Result<OnlineLoginReceipt, Error> {
        self.0.online_login_receipt(l)
    }
    pub fn begin_logout(&mut self, l: CharacterLease) -> Result<CharacterLease, Error> {
        self.0.begin_logout(l)
    }
    pub fn finish_logout(
        &mut self,
        l: CharacterLease,
        s: SaveSnapshot,
    ) -> Result<(CharacterLease, SaveAck), Error> {
        self.0.finish_logout(l, s)
    }
    pub fn resolve_owned_batch(
        &mut self,
        b: &OwnedSaveBatch,
    ) -> Result<Option<Vec<SaveAck>>, Error> {
        self.0.resolve_owned_batch(b)
    }
    pub fn commit_group(
        &mut self,
        g: &[OwnedSaveBatch],
    ) -> Result<Vec<Result<Vec<SaveAck>, Error>>, Error> {
        self.0.commit_group(g)
    }
}

/// Authentication-only view. Never pass this capability to HTTP integrations.
/// It reads the last published account while the owner is syncing a new frame.
#[derive(Clone)]
pub struct AccountReader(std::sync::Weak<std::sync::RwLock<crate::index::Index>>);
impl AccountReader {
    pub fn find(&self, name: &AccountName) -> Result<Option<AccountRecord>, Error> {
        let shared = self.0.upgrade().ok_or(Error::Poisoned)?;
        let index = shared.read().map_err(|_| Error::Poisoned)?;
        if index.reader.is_none() {
            return Err(Error::Poisoned);
        }
        let catalog = index.catalog.as_ref().ok_or(Error::Corrupt("catalog"))?;
        Ok(catalog.accounts.get(name).cloned())
    }
}

#[derive(Clone)]
pub struct SummaryReader(std::sync::Weak<std::sync::RwLock<crate::index::Index>>);
impl SummaryReader {
    pub fn summary(&self, guid: ObjectGuid) -> Result<Option<(String, i64)>, Error> {
        let shared = self.0.upgrade().ok_or(Error::Poisoned)?;
        let i = shared.read().map_err(|_| Error::Poisoned)?;
        if i.reader.is_none() {
            return Err(Error::Poisoned);
        }
        let c = i.catalog.as_ref().ok_or(Error::Corrupt("catalog"))?;
        let Some(id) = c.guids.get(&guid) else {
            return Ok(None);
        };
        let p = c.players.get(id).ok_or(Error::Corrupt("roster"))?;
        let row = i.get(id).ok_or(Error::Corrupt("missing snapshot"))?;
        Ok(p.delete_at.is_none().then(|| (p.name.clone(), row.version)))
    }
}
