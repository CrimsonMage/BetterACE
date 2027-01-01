use super::{Error, Key as K, Transaction};
use bace_persistence::*;
use bace_storage_codec::{CorpseSaveV5, ItemSaveV5, PlayerSaveV6};
use bace_types::{EntityId, ObjectGuid, ObjectIdentity};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, sync::Arc};
pub(crate) fn validate(snapshots: &[SaveSnapshot]) -> Result<(), Error> {
    if snapshots.is_empty() || snapshots.len() > 1024 {
        return Err(Error::Invalid("snapshot batch count"));
    }
    let total_bytes = snapshots
        .iter()
        .try_fold(0_usize, |sum, s| sum.checked_add(s.bytes.len()));
    if total_bytes.is_none_or(|sum| sum > 64 * 1024 * 1024) {
        return Err(Error::Invalid("snapshot batch exceeds 64 MiB"));
    }
    let mut ids = std::collections::BTreeSet::new();
    for snapshot in snapshots {
        if !ids.insert(snapshot.object_id)
            || snapshot.expected_version < 0
            || snapshot.expected_version == i64::MAX
        {
            return Err(Error::Invalid("duplicate object or invalid CAS version"));
        }
    }
    Ok(())
}
fn request_fingerprint(snapshots: &[SaveSnapshot]) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(b"ace-valuable-v1");
    let mut sorted: Vec<_> = snapshots.iter().collect();
    sorted.sort_by_key(|s| s.object_id);
    for snapshot in sorted {
        hash.update(snapshot.object_id.to_le_bytes());
        hash.update(snapshot.mutation_revision.to_le_bytes());
        hash.update(snapshot.expected_version.to_le_bytes());
        hash.update((snapshot.bytes.len() as u64).to_le_bytes());
        hash.update(&snapshot.bytes);
    }
    hash.finalize().into()
}
struct Guards {
    participants: BTreeSet<u32>,
    leased: BTreeSet<u32>,
}
impl Guards {
    fn new(batch: &OwnedSaveBatch) -> Result<Self, Error> {
        validate(&batch.snapshots)?;
        if batch.participants.is_empty()
            || batch.participants.len() > 1024
            || batch.leases.len() > 1024
        {
            return Err(Error::Invalid("owned batch bounds"));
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
            return Err(Error::Invalid("owned batch participant or fresh aggregate"));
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
                return Err(Error::OwnershipConflict);
            }
        }
        Ok(Self {
            participants,
            leased,
        })
    }
}

impl Transaction<'_> {
    fn validate_player(
        &self,
        snapshot: &SaveSnapshot,
        prior: &[u8],
        decode: fn(&[u8]) -> Result<PlayerSaveV6, bace_storage_codec::SaveCodecError>,
    ) -> Result<(), Error> {
        let id = snapshot.object_id;
        let player = decode(&snapshot.bytes).map_err(|_| Error::Invalid("player payload"))?;
        let old = decode(prior).map_err(|_| Error::Corrupt("prior player"))?;
        if player.player.entity.object_id != id
            || player.player.name != old.player.name
            || player.player.account_id != old.player.account_id
        {
            return Err(Error::OwnershipConflict);
        }
        bace_storage_codec::validate_recovery_transition(
            old.combat_recovery,
            player.combat_recovery,
        )
        .map_err(|_| Error::Invalid("cast recovery was cleared or rewound"))?;
        bace_storage_codec::validate_physical_recovery_transition(
            old.physical_recovery,
            player.physical_recovery,
            old.player.entity.mutation_revision != player.player.entity.mutation_revision,
        )
        .map_err(|_| Error::Invalid("physical recovery was cleared or rewound"))?;
        if let Some(before) = old.rares {
            let after = player
                .rares
                .ok_or(Error::Invalid("cannot erase character rare state"))?;
            if before.character != after.character
                || before.random_identity != after.random_identity
                || before.key_version != after.key_version
                || after.attempt_ordinal < before.attempt_ordinal
                || after.timer_ordinal < before.timer_ordinal
                || after.last_effective_time < before.last_effective_time
            {
                return Err(Error::Invalid("character rare identity or ordinal rewind"));
            }
        }

        if player
            .rares
            .is_some_and(|r| self.raw(&K::Random(r.key_version)).is_none())
        {
            return Err(Error::Invalid("rare key"));
        }
        Ok(())
    }

    pub fn resolve_operation(&self, id: &str) -> Result<Option<Vec<u8>>, Error> {
        Ok(self
            .get::<[u8; 32]>(K::Receipt(id.into()))?
            .map(|v| v.to_vec()))
    }
    pub(super) fn receipted(&mut self, id: &str, hash: [u8; 32]) -> Result<bool, Error> {
        if id.is_empty() || id.len() > 128 {
            return Err(Error::Invalid("operation ID"));
        }
        let key = K::Receipt(id.into());
        if let Some(old) = self.get::<[u8; 32]>(key.clone())? {
            if old != hash {
                return Err(Error::OperationMismatch);
            }
            return Ok(true);
        }
        self.put(key, hash)?;
        Ok(false)
    }
    pub fn load(&self, id: u32) -> Result<Option<StoredAggregate>, Error> {
        self.raw(&K::Row(id))
            .map(|bytes| {
                let (ver, data) = bytes
                    .split_first_chunk::<8>()
                    .ok_or(Error::Corrupt("aggregate"))?;
                Ok(StoredAggregate {
                    object_id: id,
                    persisted_version: i64::from_le_bytes(*ver),
                    bytes: data.to_vec(),
                })
            })
            .transpose()
    }
    pub(super) fn aggregate(&self, id: u32) -> Result<StoredAggregate, Error> {
        self.load(id)?.ok_or(Error::Conflict(id))
    }
    pub(super) fn version(&self, id: u32) -> Result<i64, Error> {
        self.raw(&K::Row(id)).map_or(Ok(0), |v| {
            v.first_chunk::<8>()
                .map(|n| i64::from_le_bytes(*n))
                .ok_or(Error::Corrupt("row version"))
        })
    }
    pub fn identity_for_alias(&self, alias: EntityId) -> Result<Option<ObjectIdentity>, Error> {
        Ok(self.get::<u64>(K::Guid(alias.0))?.map(|g| ObjectIdentity {
            alias,
            guid: ObjectGuid(g),
        }))
    }
    pub fn identity_for_guid(&self, guid: ObjectGuid) -> Result<Option<ObjectIdentity>, Error> {
        if !guid.is_durable() {
            return Err(Error::Invalid("GUID"));
        }
        Ok(self.get::<u32>(K::Alias(guid.0))?.map(|id| ObjectIdentity {
            alias: EntityId(id),
            guid,
        }))
    }
    pub(super) fn identity(&self, id: u32) -> Result<ObjectIdentity, Error> {
        self.identity_for_alias(EntityId(id))?
            .ok_or(Error::OwnershipConflict)
    }
    pub fn identities_for_aliases(
        &self,
        aliases: &[EntityId],
    ) -> Result<Vec<ObjectIdentity>, Error> {
        if aliases.len() > 4096 {
            return Err(Error::Invalid("identity count"));
        }
        let ids: BTreeSet<_> = aliases.iter().map(|a| a.0).collect();
        if ids.len() != aliases.len() || ids.contains(&0) {
            return Err(Error::Invalid("identity batch"));
        }
        ids.into_iter()
            .filter_map(|id| self.identity_for_alias(EntityId(id)).transpose())
            .collect()
    }
    pub fn load_identity(
        &self,
        identity: ObjectIdentity,
    ) -> Result<Option<StoredAggregate>, Error> {
        if self.identity_for_alias(identity.alias)? != Some(identity) {
            return Ok(None);
        }
        self.load(identity.alias.0)
    }
    pub fn save_identity(
        &mut self,
        identity: ObjectIdentity,
        s: &SaveSnapshot,
    ) -> Result<SaveAck, Error> {
        self.stage(|tx| {
            if s.expected_version == 0 || tx.identity(s.object_id)? != identity {
                return Err(Error::OwnershipConflict);
            }
            tx.save_batch(std::slice::from_ref(s))?
                .pop()
                .ok_or(Error::Conflict(s.object_id))
        })
    }
    fn validate_replacement(&self, s: &SaveSnapshot) -> Result<(), Error> {
        let id = s.object_id;
        let Some(row) = self.raw(&K::Row(id)) else {
            return Ok(());
        };
        let prior = row.get(8..).ok_or(Error::Corrupt("record"))?;
        let limits = bace_storage_codec::CodecLimits {
            max_payload_bytes: 17 << 20,
        };
        if self.raw(&K::Player(id)).is_none()
            && self.raw(&K::Place(id)).is_none()
            && self.raw(&K::Dwelling(id)).is_none()
        {
            return Ok(());
        }
        if !prior.starts_with(b"ACERBIN\0")
            && self.raw(&K::Player(id)).is_none()
            && self.raw(&K::Dwelling(id)).is_none()
        {
            return Ok(());
        }
        // The hint selects a decoder only. The V6 decoder verifies
        // both envelopes, kind, schema, bounds and domain invariants once.
        const PLAYER_V6: &[u8] = &[100, 0, 6, 0];
        if prior.get(10..14) == Some(PLAYER_V6) && s.bytes.get(10..14) == Some(PLAYER_V6) {
            return self.validate_player(s, prior, PlayerSaveV6::decode);
        }
        let prev = bace_storage_codec::inspect(prior, limits)
            .map_err(|_| Error::Corrupt("prior envelope"))?;
        let next = bace_storage_codec::inspect(&s.bytes, limits)
            .map_err(|_| Error::Invalid("envelope"))?;
        if next.kind != prev.kind || next.schema_version < prev.schema_version {
            return Err(Error::Invalid("snapshot schema downgrade"));
        }
        match next.kind {
            100 => self.validate_player(s, prior, PlayerSaveV6::decode_or_migrate)?,
            101 if next.schema_version == 1 => {
                let entity = bace_storage_codec::EntitySaveV1::decode_item(&s.bytes)
                    .map_err(|_| Error::Invalid("legacy item"))?;
                if entity.object_id != id {
                    return Err(Error::OwnershipConflict);
                }
            }
            101 | 102 => {
                let (alias, dto) = super::inventory::decode_placed_snapshot(&s.bytes)?;
                if alias != id || self.item_place(id)? != Some(super::inventory::dto_place(&dto)) {
                    return Err(Error::OwnershipConflict);
                }
                if next.kind == 101 {
                    let after = ItemSaveV5::decode_or_migrate(&s.bytes, None)
                        .map_err(|_| Error::Invalid("item payload"))?;
                    if prev.schema_version == 1 {
                        if after.source_destination.is_some() || after.construction.is_some() {
                            return Err(Error::Invalid("legacy item origin"));
                        }
                    } else {
                        let before = ItemSaveV5::decode_or_migrate(prior, None)
                            .map_err(|_| Error::Corrupt("prior item"))?;
                        bace_storage_codec::validate_item_source_destination_transition(
                            &before, &after,
                        )
                        .map_err(|_| Error::Invalid("item origin"))?;
                    }
                } else {
                    let before = CorpseSaveV5::decode_or_migrate(prior, None)
                        .map_err(|_| Error::Corrupt("prior corpse"))?;
                    let after = CorpseSaveV5::decode_or_migrate(&s.bytes, None)
                        .map_err(|_| Error::Invalid("corpse payload"))?;
                    bace_storage_codec::validate_corpse_transition_v5(&before, &after)
                        .map_err(|_| Error::Invalid("corpse transition"))?;
                }
            }
            103 => self.validate_house(s, prior)?,
            _ => return Err(Error::Invalid("registered kind")),
        }
        Ok(())
    }
    pub(super) fn write_rows(&mut self, snapshots: &[SaveSnapshot]) -> Result<Vec<SaveAck>, Error> {
        self.write_checked(snapshots, false)
    }
    pub(super) fn write_checked(
        &mut self,
        snapshots: &[SaveSnapshot],
        placement: bool,
    ) -> Result<Vec<SaveAck>, Error> {
        if snapshots.is_empty() {
            return Ok(Vec::new());
        }
        validate(snapshots)?;
        let mut acks = Vec::with_capacity(snapshots.len());
        for s in snapshots {
            let id = s.object_id;
            if id == 0
                || s.bytes.is_empty()
                || s.bytes.len() > 17 << 20
                || self.raw(&K::Projectile(id)).is_some()
            {
                return Err(Error::Invalid("row bounds"));
            }
            if self.raw(&K::VendorMarker(id)).is_some() {
                return Err(Error::OwnershipConflict);
            }
            if s.bytes.starts_with(b"ACERBIN\0")
                && s.bytes.get(10..12)
                    == Some(&bace_storage_codec::PVE_DEATH_RECEIPT_KIND.to_le_bytes())
            {
                if !placement {
                    return Err(Error::Invalid("PVE marker needs world death operation"));
                }
                if [K::NpcHead(id), K::Lease(id), K::Dwelling(id), K::Place(id)]
                    .iter()
                    .any(|k| self.raw(k).is_some())
                {
                    return Err(Error::OwnershipConflict);
                }
            }
            if self.version(id)? != s.expected_version {
                return Err(Error::Conflict(id));
            }
            if s.expected_version == 0 {
                if self.raw(&K::Dwelling(id)).is_some() {
                    self.validate_house(s, &s.bytes)?;
                }
                let guid = self.get::<u64>(K::NextGuid)?.unwrap_or(1 << 32);
                if guid >= i64::MAX as u64 {
                    return Err(Error::Full);
                }
                self.put(K::NextGuid, guid + 1)?;
                self.put(K::Guid(id), guid)?;
                self.put(K::Alias(guid), id)?;
            } else {
                self.validate_replacement(s)?;
            }
            let mut bytes = Vec::with_capacity(8 + s.bytes.len());
            bytes.extend((s.expected_version + 1).to_le_bytes());
            bytes.extend(&s.bytes);
            self.changes.insert(K::Row(id), Some(Arc::from(bytes)));
            acks.push(crate::validation::ack(s));
        }
        acks.sort_unstable_by_key(|a| a.object_id);
        Ok(acks)
    }
    pub fn save_batch(&mut self, snapshots: &[SaveSnapshot]) -> Result<Vec<SaveAck>, Error> {
        self.stage(|tx| {
            validate(snapshots)?;
            for s in snapshots {
                let id = s.object_id;
                if [
                    K::Lease(id),
                    K::Place(id),
                    K::Dwelling(id),
                    K::VendorMarker(id),
                ]
                .iter()
                .any(|k| tx.raw(k).is_some())
                    || !tx.children(id, 1).is_empty()
                {
                    return Err(Error::OwnershipConflict);
                }
            }
            tx.write_rows(snapshots)
        })
    }
    pub fn valuable(
        &mut self,
        id: &str,
        snapshots: &[SaveSnapshot],
    ) -> Result<OperationOutcome, Error> {
        self.stage(|tx| {
            validate(snapshots)?;
            if tx.receipted(id, request_fingerprint(snapshots))? {
                return Ok(OperationOutcome::AlreadyCommitted);
            }
            tx.save_batch(snapshots).map(OperationOutcome::Committed)
        })
    }
    fn guards(&self, b: &OwnedSaveBatch) -> Result<(), Error> {
        let Guards {
            participants,
            leased,
        } = Guards::new(b)?;
        let mut ids = BTreeSet::new();
        if b.actor_identity
            .is_some_and(|i| !leased.contains(&i.alias.0))
            || b.item_identities
                .iter()
                .any(|i| leased.contains(&i.alias.0))
        {
            return Err(Error::OwnershipConflict);
        }
        for i in b.actor_identity.iter().chain(&b.item_identities) {
            if !ids.insert(i.alias.0)
                || !participants.contains(&i.alias.0)
                || self.identity(i.alias.0)? != *i
            {
                return Err(Error::OwnershipConflict);
            }
        }
        self.check_participants(&participants, &b.leases)?;
        for id in participants.iter().copied() {
            self.check_path(id, &participants)?;
        }
        Ok(())
    }
    pub fn save_owned_batch(&mut self, b: &OwnedSaveBatch) -> Result<Vec<SaveAck>, Error> {
        self.stage(|tx| {
            tx.guards(b)?;
            tx.write_rows(&b.snapshots)
        })
    }
    pub fn resolve_owned_batch(&self, b: &OwnedSaveBatch) -> Result<Option<Vec<SaveAck>>, Error> {
        self.guards(b)?;
        let mut applied = None;
        let mut acks = Vec::new();
        for s in &b.snapshots {
            let row = self.aggregate(s.object_id)?;
            let wrote = row.persisted_version == s.expected_version + 1 && row.bytes == s.bytes;
            if (!wrote && row.persisted_version != s.expected_version)
                || applied.replace(wrote).is_some_and(|p| p != wrote)
            {
                return Err(Error::Conflict(s.object_id));
            }
            acks.push(crate::validation::ack(s));
        }
        acks.sort_by_key(|a| a.object_id);
        Ok(applied.unwrap_or(false).then_some(acks))
    }
    pub fn resolve_owned_routine(
        &self,
        l: CharacterLease,
        s: &SaveSnapshot,
    ) -> Result<Option<SaveAck>, Error> {
        let b = OwnedSaveBatch {
            actor_identity: None,
            participants: vec![l.character_id],
            leases: vec![l],
            item_identities: vec![],
            snapshots: vec![s.clone()],
        };
        Ok(self.resolve_owned_batch(&b)?.and_then(|mut a| a.pop()))
    }
}
