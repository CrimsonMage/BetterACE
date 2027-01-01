use super::{Error, Key as K, PlayerIdentityQuery, Transaction};
use bace_persistence::*;
use bace_storage_codec::{HouseSaveV1, HouseSaveV3};
use sha2::{Digest, Sha256};

type Title = (u32, Option<u32>, u64);
impl Transaction<'_> {
    pub fn occupied_house_ids(&self) -> Result<Vec<u32>, Error> {
        let mut ids = Vec::new();
        for k in self.keys(K::Owner(0), K::Owner(u32::MAX), 65537) {
            ids.push(self.required(k)?);
        }
        if ids.len() > 65536 {
            return Err(Error::Invalid("house finder limit"));
        }
        ids.sort_unstable();
        Ok(ids)
    }
    pub fn monarch_house(&self, monarch: u32) -> Result<Option<u32>, Error> {
        self.get(K::Owner(monarch))
    }
    pub fn account_house(&self, account: u64) -> Result<Option<u32>, Error> {
        for key in self.keys(K::Roster(account, 0), K::Roster(account, 99), 100) {
            if let Some(id) = self.monarch_house(self.required(key)?)? {
                return Ok(Some(id));
            }
        }
        Ok(None)
    }
    pub fn housing_owner_identity(&self, owner: u32) -> Result<(u64, String), Error> {
        let p = self
            .lookup_player_identity(&PlayerIdentityQuery::Character(owner))?
            .ok_or(Error::OwnershipConflict)?;
        Ok((p.account_id, p.name))
    }
    pub(super) fn validate_house(&self, s: &SaveSnapshot, prior: &[u8]) -> Result<(), Error> {
        let before = HouseSaveV3::decode_migrate(prior).map_err(|_| Error::Corrupt("house"))?;
        let after = HouseSaveV3::decode_migrate(&s.bytes).map_err(|_| Error::Invalid("house"))?;
        if after.entity.object_id != s.object_id
            || self.required::<Title>(K::Dwelling(s.object_id))?
                != (after.house_id, after.owner_id, after.access_generation)
        {
            return Err(Error::OwnershipConflict);
        }
        validate_access_transition(&before, &after)
    }
    pub fn house_maintenance_page(
        &self,
        after: u32,
        limit: u16,
    ) -> Result<Vec<HouseMaintenanceSnapshot>, Error> {
        if limit == 0 || limit > 128 {
            return Err(Error::Invalid("housing maintenance page"));
        }
        if after == u32::MAX {
            return Ok(Vec::new());
        }
        let mut bytes = 0;
        let mut page = Vec::new();
        for k in self.keys(
            K::Dwelling(after + 1),
            K::Dwelling(u32::MAX),
            limit as usize,
        ) {
            let K::Dwelling(id) = k else {
                return Err(Error::Corrupt("house key"));
            };
            let aggregate = self.aggregate(id)?;
            bytes += aggregate.bytes.len();
            if bytes > 64 << 20 || aggregate.bytes.len() > (2 << 20) + 52 {
                return Err(Error::Invalid("housing maintenance bytes"));
            }
            let h = HouseSaveV3::decode_migrate(&aggregate.bytes)
                .map_err(|_| Error::Corrupt("house"))?;
            if self.required::<Title>(k)? != (h.house_id, h.owner_id, h.access_generation) {
                return Err(Error::OwnershipConflict);
            }
            let owner = h
                .owner_id
                .map(|id| self.character_lease(id)?.ok_or(Error::OwnershipConflict))
                .transpose()?;
            page.push(HouseMaintenanceSnapshot { aggregate, owner })
        }
        Ok(page)
    }
    pub(super) fn update_house(&mut self, h: HouseOwnershipChange) -> Result<(), Error> {
        let key = K::Dwelling(h.house);
        match self.get::<Title>(key.clone())? {
            Some(old) if old == (h.house_id, h.expected_owner, h.expected_generation) => {}
            None if h.expected_owner.is_none() && h.expected_generation == 0 => {}
            _ => return Err(Error::OwnershipConflict),
        }
        if let Some(id) = h.expected_owner {
            self.remove(K::Owner(id))
        }
        if let Some(id) = h.owner {
            if h.expected_owner != Some(id)
                && self
                    .account_house(self.housing_owner_identity(id)?.0)?
                    .is_some()
            {
                return Err(Error::OwnershipConflict);
            }
            self.put(K::Owner(id), h.house)?;
        }
        self.put(key, (h.house_id, h.owner, h.generation))
    }
    pub fn save_house(
        &mut self,
        operation_id: &str,
        owner: CharacterLease,
        house: &HouseSaveV1,
        expected_version: i64,
    ) -> Result<OperationOutcome, Error> {
        self.stage(|tx| {
            if operation_id.is_empty()
                || operation_id.len() > 128
                || owner.character_id != house.owner_id
                || owner.epoch < 0
                || !matches!(
                    owner.state,
                    OwnershipState::Offline | OwnershipState::Online
                )
            {
                return Err(Error::OwnershipConflict);
            }
            let snapshot = SaveSnapshot {
                object_id: house.entity.object_id,
                mutation_revision: house.entity.mutation_revision,
                expected_version,
                bytes: house
                    .encode()
                    .map_err(|_| Error::Invalid("frozen housing save"))?,
            };
            super::saves::validate(std::slice::from_ref(&snapshot))?;
            let mut hash = Sha256::new();
            hash.update(b"betterace-housing-save-v1");
            hash.update(owner.epoch.to_le_bytes());
            hash.update([u8::from(owner.state == OwnershipState::Online)]);
            hash.update(expected_version.to_le_bytes());
            hash.update(&snapshot.bytes);
            let fingerprint: [u8; 32] = hash.finalize().into();

            if tx.receipted(operation_id, fingerprint)? {
                return Ok(OperationOutcome::AlreadyCommitted);
            }
            tx.check_lease(owner)?;
            let key = K::Dwelling(snapshot.object_id);
            let title: Title = (house.house_id, Some(owner.character_id), 1);
            match tx.get::<Title>(key.clone())? {
                Some(t) if t == title => {}
                None if expected_version == 0
                    && tx.monarch_house(owner.character_id)?.is_none() =>
                {
                    tx.put(key, title)?;
                    tx.put(K::Owner(owner.character_id), snapshot.object_id)?;
                }
                _ => return Err(Error::OwnershipConflict),
            }
            Ok(OperationOutcome::Committed(tx.write_rows(&[snapshot])?))
        })
    }
}
/// A change of title starts a new, empty permission list even if a caller
/// supplies a valid aggregate carrying the prior owner's entire access table.
pub(crate) fn validate_access_transition(
    before: &bace_storage_codec::HouseSaveV3,
    after: &bace_storage_codec::HouseSaveV3,
) -> Result<(), Error> {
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
        return Err(Error::OwnershipConflict);
    }
    Ok(())
}
