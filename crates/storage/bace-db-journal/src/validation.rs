use crate::store::{Error, Index, MAX_BYTES, PAYLOAD, ROWS, read_for_decode};
use bace_persistence::{OwnedSaveBatch, SaveAck, SaveSnapshot};
use bace_storage_codec::{ItemSaveV5, PlayerSaveV6};
use std::{collections::BTreeSet, fs::File, sync::Arc};

pub(crate) fn ack(s: &SaveSnapshot) -> SaveAck {
    SaveAck {
        object_id: s.object_id,
        mutation_revision: s.mutation_revision,
        persisted_version: s.expected_version + 1,
    }
}
pub(crate) fn guards(index: &Index, b: &OwnedSaveBatch) -> Result<(), Error> {
    if b.participants.is_empty()
        || b.participants.len() > ROWS
        || b.leases.len() != 1
        || b.snapshots.is_empty()
        || b.snapshots.len() > ROWS
        || b.item_identities.len() > ROWS
    {
        return Err(Error::Invalid("owner bounds"));
    }
    let lease = b.leases[0];
    let id = lease.character_id;
    let actor = index.get(&id).ok_or(Error::Conflict(id))?;
    if actor.lease != Some(lease)
        || b.actor_identity
            .is_none_or(|i| i.alias.0 != id || i.guid != actor.guid)
    {
        return Err(Error::Conflict(id));
    }
    let participants: BTreeSet<_> = b.participants.iter().copied().collect();
    if participants.len() != b.participants.len() || !participants.contains(&id) {
        return Err(Error::Invalid("participant set"));
    }
    for &start in &participants {
        let mut cursor = start;
        for _ in 0..64 {
            if cursor == id {
                break;
            }
            let row = index.get(&cursor).ok_or(Error::Conflict(cursor))?;
            if row.parent == 0 || !participants.contains(&row.parent) {
                return Err(Error::Conflict(cursor));
            }
            cursor = row.parent;
        }
        if cursor != id {
            return Err(Error::Invalid("ancestry limit"));
        }
    }
    let mut identities = BTreeSet::new();
    for i in &b.item_identities {
        let alias = i.alias.0;
        if alias == id
            || !participants.contains(&alias)
            || index[&alias].guid != i.guid
            || !identities.insert(alias)
        {
            return Err(Error::Conflict(alias));
        }
    }
    let mut changed = BTreeSet::new();
    let mut bytes = 0;
    for s in &b.snapshots {
        if !(1..i64::MAX).contains(&s.expected_version)
            || s.bytes.is_empty()
            || s.bytes.len() > PAYLOAD
            || !changed.insert(s.object_id)
            || !participants.contains(&s.object_id)
        {
            return Err(Error::Invalid("snapshot bounds or identity"));
        }
        if s.object_id != id && !identities.contains(&s.object_id) {
            return Err(Error::Conflict(s.object_id));
        }
        bytes += s.bytes.len();
        if bytes > MAX_BYTES {
            return Err(Error::Invalid("owner byte limit"));
        }
    }
    Ok(())
}

pub(crate) fn validate(
    file: &Arc<File>,
    index: &Index,
    b: &OwnedSaveBatch,
) -> Result<Vec<SaveAck>, Error> {
    if !matches!(
        b.leases.first().map(|l| l.state),
        Some(bace_persistence::OwnershipState::Offline | bace_persistence::OwnershipState::Online)
    ) {
        return Err(Error::Invalid("routine save during transition"));
    }
    validate_rows(file, index, b)
}

pub(crate) fn validate_rows(
    file: &Arc<File>,
    index: &Index,
    b: &OwnedSaveBatch,
) -> Result<Vec<SaveAck>, Error> {
    guards(index, b)?;
    let mut acks = Vec::with_capacity(b.snapshots.len());
    for s in &b.snapshots {
        let id = s.object_id;
        let (file, row) = index.locate(file, id).ok_or(Error::Conflict(id))?;
        if row.version != s.expected_version {
            return Err(Error::Conflict(id));
        }
        let old = read_for_decode(file, row)?;
        if row.lease.is_some() {
            let before = PlayerSaveV6::decode(&old).map_err(|_| Error::Corrupt("prior player"))?;
            let after =
                PlayerSaveV6::decode(&s.bytes).map_err(|_| Error::Invalid("player schema"))?;
            if after.player.entity.object_id != id
                || after.player.account_id != before.player.account_id
                || after.player.name != before.player.name
                || after.rares.is_some()
                || after.player.entity.mutation_revision != s.mutation_revision
            {
                return Err(Error::Conflict(id));
            }
            bace_storage_codec::validate_recovery_transition(
                before.combat_recovery,
                after.combat_recovery,
            )
            .map_err(|_| Error::Invalid("combat recovery"))?;
            bace_storage_codec::validate_physical_recovery_transition(
                before.physical_recovery,
                after.physical_recovery,
                before.player.entity.mutation_revision != after.player.entity.mutation_revision,
            )
            .map_err(|_| Error::Invalid("physical recovery"))?;
        } else {
            let before = ItemSaveV5::decode(&old).map_err(|_| Error::Corrupt("prior item"))?;
            let after = ItemSaveV5::decode(&s.bytes).map_err(|_| Error::Invalid("item schema"))?;
            if after.placement != before.placement
                || after.entity.mutation_revision != s.mutation_revision
            {
                return Err(Error::Conflict(id));
            }
            bace_storage_codec::validate_item_source_destination_transition(&before, &after)
                .map_err(|_| Error::Invalid("item origin"))?;
        }
        acks.push(ack(s));
    }
    acks.sort_unstable_by_key(|a| a.object_id);
    Ok(acks)
}
