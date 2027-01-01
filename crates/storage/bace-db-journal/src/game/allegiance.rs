use super::{Error, Key as K, Transaction};
use bace_persistence::{
    AllegianceCommit, AllegianceOperation, AllegianceWrite, OwnershipState, SaveAck,
    StoredAllegiance,
};
use bace_storage_codec::{AllegianceMetadataV1, AllegianceNodeV1};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

impl Transaction<'_> {
    pub fn load_allegiance_nodes(&mut self, ids: &[u32]) -> Result<Vec<StoredAllegiance>, Error> {
        self.stage(|tx| load(tx, ids, false))
    }
    pub fn load_allegiance_metadata(
        &mut self,
        ids: &[u32],
    ) -> Result<Vec<StoredAllegiance>, Error> {
        self.stage(|tx| load(tx, ids, true))
    }
    pub fn allegiance_operation(
        &mut self,
        op: &AllegianceOperation,
    ) -> Result<AllegianceCommit, Error> {
        self.stage(|tx| {
            validate(op)?;

            let hash = fingerprint(op);
            if tx.receipted(&op.operation_id, hash)? {
                return Ok(AllegianceCommit::AlreadyCommitted);
            }
            for &l in &op.leases {
                tx.check_lease(l)?;
            }
            let (node_acks, metadata_acks) = apply_patch(tx, op)?;
            let players = tx.write_rows(&op.players)?;
            Ok(AllegianceCommit::Committed {
                nodes: node_acks,
                metadata: metadata_acks,
                players,
            })
        })
    }
}
pub(crate) fn validate(op: &AllegianceOperation) -> Result<(), Error> {
    validate_ledger(op, false)
}
pub(crate) fn validate_ledger(op: &AllegianceOperation, allow_empty: bool) -> Result<(), Error> {
    if op.operation_id.is_empty()
        || op.operation_id.len() > 128
        || op.nodes.len() + op.metadata.len() > 1024
        || !allow_empty && op.nodes.is_empty() && op.metadata.is_empty() && op.players.is_empty()
        || op.leases.len() > 1024
    {
        return Err(Error::Invalid("allegiance operation bounds"));
    }
    let mut bytes = 0usize;
    for (metadata, rows) in [(false, &op.nodes), (true, &op.metadata)] {
        let mut ids = BTreeSet::new();
        for write in rows {
            if write.character == 0
                || !ids.insert(write.character)
                || write.expected_version < 0
                || write.expected_version == i64::MAX
                || write.mutation_revision == 0
                || write.mutation_revision > i64::MAX as u64
                || write.bytes.is_none() && write.expected_version == 0
            {
                return Err(Error::Invalid("allegiance write identity"));
            }
            if let Some(payload) = &write.bytes {
                bytes = bytes
                    .checked_add(payload.len())
                    .ok_or(Error::Invalid("allegiance bytes"))?;
                let identity = if metadata {
                    AllegianceMetadataV1::decode(payload).map(|n| n.monarch)
                } else {
                    AllegianceNodeV1::decode(payload).map(|n| n.character)
                }
                .map_err(|_| Error::Invalid("allegiance payload"))?;
                if identity != write.character {
                    return Err(Error::Invalid("allegiance embedded identity"));
                }
            }
        }
    }
    if !op.players.is_empty() {
        super::saves::validate(&op.players)?;
    }
    bytes = bytes
        .checked_add(op.players.iter().map(|p| p.bytes.len()).sum())
        .ok_or(Error::Invalid("allegiance bytes"))?;
    if bytes > 64 * 1024 * 1024 {
        return Err(Error::Invalid("allegiance bytes"));
    }
    let mut leases = BTreeSet::new();
    for lease in &op.leases {
        if !leases.insert(lease.character_id)
            || lease.epoch < 0
            || !matches!(
                lease.state,
                OwnershipState::Online | OwnershipState::Offline
            )
        {
            return Err(Error::OwnershipConflict);
        }
    }
    if op.players.iter().any(|p| !leases.contains(&p.object_id))
        || op.nodes.iter().any(|p| !leases.contains(&p.character))
        || op.metadata.iter().any(|p| !leases.contains(&p.character))
    {
        return Err(Error::OwnershipConflict);
    }
    Ok(())
}
fn ack(w: &AllegianceWrite, n: u64) -> Result<SaveAck, Error> {
    if n != 1 {
        return Err(Error::Conflict(w.character));
    }
    Ok(SaveAck {
        object_id: w.character,
        mutation_revision: w.mutation_revision,
        persisted_version: w.expected_version + 1,
    })
}
pub(crate) fn fingerprint(op: &AllegianceOperation) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(b"betterace-allegiance-v1");
    for rows in [&op.nodes, &op.metadata] {
        hash.update((rows.len() as u64).to_le_bytes());
        for w in rows {
            hash.update(w.character.to_le_bytes());
            hash.update(w.mutation_revision.to_le_bytes());
            hash.update(w.expected_version.to_le_bytes());
            hash.update([u8::from(w.bytes.is_some())]);
            if let Some(bytes) = &w.bytes {
                hash.update((bytes.len() as u64).to_le_bytes());
                hash.update(bytes);
            }
        }
    }
    hash.update((op.players.len() as u64).to_le_bytes());
    for p in &op.players {
        hash.update(p.object_id.to_le_bytes());
        hash.update(p.mutation_revision.to_le_bytes());
        hash.update(p.expected_version.to_le_bytes());
        hash.update((p.bytes.len() as u64).to_le_bytes());
        hash.update(&p.bytes);
    }
    hash.update((op.leases.len() as u64).to_le_bytes());
    for l in &op.leases {
        hash.update(l.character_id.to_le_bytes());
        hash.update(l.epoch.to_le_bytes());
        hash.update([u8::from(l.state == OwnershipState::Online)]);
    }
    hash.finalize().into()
}

type Stored = (i64, u64, Vec<u8>);
fn load(tx: &mut Transaction<'_>, ids: &[u32], meta: bool) -> Result<Vec<StoredAllegiance>, Error> {
    if ids.len() > 1024 {
        return Err(Error::Invalid("allegiance read count"));
    }
    let ids: BTreeSet<_> = ids.iter().copied().collect();
    let keys = ids
        .into_iter()
        .map(|id| if meta { K::Metadata(id) } else { K::Node(id) });
    tx.ledger_rows(keys, &mut (64 << 20))
}
impl Transaction<'_> {
    fn ledger_rows(
        &mut self,
        keys: impl IntoIterator<Item = K>,
        budget: &mut usize,
    ) -> Result<Vec<StoredAllegiance>, Error> {
        let mut rows = Vec::new();
        for key in keys {
            let character = match key {
                K::Node(id) | K::Metadata(id) => id,
                _ => return Err(Error::Corrupt("allegiance key")),
            };
            if let Some((persisted_version, mutation_revision, bytes)) = self.get::<Stored>(key)? {
                *budget = budget
                    .checked_sub(bytes.len())
                    .ok_or(Error::Invalid("forest budget"))?;
                rows.push(StoredAllegiance {
                    character,
                    persisted_version,
                    mutation_revision,
                    bytes,
                });
            }
        }
        Ok(rows)
    }
    fn node(&mut self, id: u32) -> Result<Option<AllegianceNodeV1>, Error> {
        self.get::<Stored>(K::Node(id))?
            .map(|(_, _, v)| AllegianceNodeV1::decode(&v).map_err(|_| Error::Corrupt("node")))
            .transpose()
    }
    pub(super) fn allegiance_monarch(&mut self, id: u32) -> Result<Option<u32>, Error> {
        Ok(self.node(id)?.map(|n| n.monarch))
    }
    fn ledger_change(&mut self, w: &AllegianceWrite, key: K) -> Result<SaveAck, Error> {
        let old = self.get::<Stored>(key.clone())?;
        if old.as_ref().map_or(0, |s| s.0) != w.expected_version
            || old.as_ref().is_some_and(|s| s.1 >= w.mutation_revision)
            || w.expected_version == i64::MAX
        {
            return Err(Error::Conflict(w.character));
        }
        if matches!(key, K::Metadata(_)) {
            if let Some((_, _, bytes)) = &old {
                let m =
                    AllegianceMetadataV1::decode(bytes).map_err(|_| Error::Corrupt("metadata"))?;
                self.remove(K::Chat(m.chat_room))
            }
            if let Some(bytes) = &w.bytes {
                let m =
                    AllegianceMetadataV1::decode(bytes).map_err(|_| Error::Invalid("metadata"))?;
                if self.raw(&K::Chat(m.chat_room)).is_some() {
                    return Err(Error::OwnershipConflict);
                }
                self.put(K::Chat(m.chat_room), w.character)?;
            }
        }
        if let Some(bytes) = &w.bytes {
            self.put(key, (w.expected_version + 1, w.mutation_revision, bytes))?
        } else if old.is_some() {
            self.remove(key)
        } else {
            return Err(Error::Conflict(w.character));
        }
        ack(w, 1)
    }
    pub fn load_allegiance_forest(
        &mut self,
        maximum_nodes: usize,
        maximum_bytes: usize,
    ) -> Result<(Vec<StoredAllegiance>, Vec<StoredAllegiance>), Error> {
        self.stage(|tx| {
            if maximum_nodes == 0
                || maximum_nodes > 65536
                || maximum_bytes == 0
                || maximum_bytes > 64 * 1024 * 1024
            {
                return Err(Error::Invalid("allegiance forest budget"));
            }

            let nodes = tx.keys(K::Node(0), K::Node(u32::MAX), maximum_nodes + 1);
            let meta = tx.keys(K::Metadata(0), K::Metadata(u32::MAX), maximum_nodes + 1);
            if nodes.len() > maximum_nodes || meta.len() > nodes.len() {
                return Err(Error::Invalid("forest capacity"));
            }
            let mut budget = maximum_bytes;
            Ok((
                tx.ledger_rows(nodes, &mut budget)?,
                tx.ledger_rows(meta, &mut budget)?,
            ))
        })
    }
    pub fn allegiance_placement_operation(
        &mut self,
        op: &bace_persistence::AllegiancePlacementOperation,
    ) -> Result<bace_persistence::OperationOutcome, Error> {
        self.stage(|tx| {
            if op.world_epoch == 0
                || op.world_epoch > i64::MAX as u64
                || op
                    .workflow
                    .as_ref()
                    .is_some_and(|w| w.world_epoch != op.world_epoch)
            {
                return Err(Error::Invalid("allegiance placement epoch"));
            }
            super::placements::execute(
                tx,
                &op.placement,
                None,
                op.workflow.as_ref(),
                op.workflow.is_none().then_some(op.world_epoch),
                Some(&op.allegiance),
            )
        })
    }
}

pub(super) fn apply_patch(
    tx: &mut Transaction<'_>,
    op: &AllegianceOperation,
) -> Result<(Vec<SaveAck>, Vec<SaveAck>), Error> {
    let mut check = BTreeSet::new();
    let mut nodes = Vec::new();
    let mut meta = Vec::new();
    for w in &op.nodes {
        let id = w.character;
        check.insert(id);
        if let Some(p) = tx.node(id)?.and_then(|n| n.patron) {
            tx.remove(K::Vassal(p, id));
            check.insert(p);
        }
        nodes.push(tx.ledger_change(w, K::Node(id))?);
        if let Some(n) = tx.node(id)? {
            if tx.housing_owner_identity(id)? != (n.account, n.name) {
                return Err(Error::OwnershipConflict);
            }
            if let Some(p) = n.patron {
                tx.put(K::Vassal(p, id), ())?;
                check.insert(p);
            }
        }
    }
    for w in &op.metadata {
        meta.push(tx.ledger_change(w, K::Metadata(w.character))?);
        check.insert(w.character);
    }
    for id in check {
        let children = tx.keys(K::Vassal(id, 0), K::Vassal(id, u32::MAX), 12);
        let Some(node) = tx.node(id)? else {
            if !children.is_empty() {
                return Err(Error::OwnershipConflict);
            }
            continue;
        };
        let mut expected: Vec<_> = node.vassals.iter().map(|&c| K::Vassal(id, c)).collect();
        expected.sort();
        if children != expected || node.patron.is_some() && tx.raw(&K::Metadata(id)).is_some() {
            return Err(Error::OwnershipConflict);
        }
        for &child in &node.vassals {
            if tx.allegiance_monarch(child)? != Some(node.monarch) {
                return Err(Error::OwnershipConflict);
            }
        }
        let mut cursor = node;
        for _ in 0..1024 {
            let Some(p) = cursor.patron else { break };
            let parent = tx.node(p)?.ok_or(Error::OwnershipConflict)?;
            if parent.monarch != cursor.monarch {
                return Err(Error::OwnershipConflict);
            }
            cursor = parent;
        }
        if cursor.patron.is_some() || cursor.character != cursor.monarch {
            return Err(Error::OwnershipConflict);
        }
    }
    Ok((nodes, meta))
}
