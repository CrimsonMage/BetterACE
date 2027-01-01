use super::{Error, Key as K, Transaction};
use bace_persistence::{DurableItemPlace, LocatedSnapshot};
use bace_persistence::{NpcStageOperation, NpcWorkflowUpdate, OperationOutcome, StoredNpcWorkflow};
use bace_storage_codec::ItemSaveV5;
use bace_storage_codec::NpcWorkflowSaveV3;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredNpcSourceHead {
    pub source: u32,
    pub source_version: u64,
    pub source_template: u32,
    pub invocation: [u8; 16],
    pub workflow_version: i64,
    pub completed: bool,
    pub checkpoint: Vec<u8>,
}
impl Transaction<'_> {
    pub fn npc_stage(&mut self, operation: &NpcStageOperation) -> Result<OperationOutcome, Error> {
        self.stage(|tx| {
            super::placements::execute(
                tx,
                &operation.inventory,
                None,
                Some(&operation.workflow),
                None,
                None,
            )
        })
    }
    /// Keyset page for restart recovery; no query loads the whole world's scripts.
    pub fn pending_npc_workflows(
        &mut self,
        source: u32,
        after: Option<[u8; 16]>,
        limit: u32,
    ) -> Result<Vec<StoredNpcWorkflow>, Error> {
        self.stage(|tx| {
            if source == 0 || !(1..=16).contains(&limit) {
                return Err(Error::Invalid("NPC workflow page"));
            }
            let Some(head) = tx.npc_source_head(source)? else {
                return Ok(vec![]);
            };
            if head.completed || after.is_some_and(|after| head.invocation <= after) {
                return Ok(vec![]);
            }
            Ok(vec![StoredNpcWorkflow {
                invocation: head.invocation,
                version: head.workflow_version,
                checkpoint: head.checkpoint,
            }])
        })
    }
}
pub(crate) fn validate(update: &NpcWorkflowUpdate) -> Result<NpcWorkflowSaveV3, Error> {
    if update.world_epoch == 0
        || update.world_epoch > i64::MAX as u64
        || update.expected_version < 0
        || update.expected_version == i64::MAX
    {
        return Err(Error::Invalid("NPC checkpoint version"));
    }
    let value = NpcWorkflowSaveV3::decode_or_migrate(&update.checkpoint)
        .map_err(|_| Error::Invalid("NPC checkpoint payload"))?;
    if value.invocation != update.invocation || value.stage > i64::MAX as u64 {
        return Err(Error::Invalid("NPC checkpoint identity"));
    }
    Ok(value)
}
pub(crate) fn commit(tx: &mut Transaction<'_>, update: &NpcWorkflowUpdate) -> Result<(), Error> {
    let value = validate(update)?;

    let source_version = prepare(tx, update, &value)?;
    let key = K::Workflow(update.invocation);
    match tx.get::<(i64, Vec<u8>)>(key.clone())? {
        None if update.expected_version == 0 && value.stage == 0 => {}
        Some((version, bytes)) if version == update.expected_version => {
            let previous = NpcWorkflowSaveV3::decode_or_migrate(&bytes)
                .map_err(|_| Error::Corrupt("NPC checkpoint"))?;
            if previous.completed
                || previous.source != value.source
                || previous.program_hash != value.program_hash
                || previous.content_generation != value.content_generation
                || previous.key_version != value.key_version
                || previous.active_operation > value.active_operation
                || previous.stage.checked_add(1) != Some(value.stage)
                || previous.logical_now > value.logical_now
                || previous.next_order > value.next_order
                || previous.remaining_instructions < value.remaining_instructions
            {
                return Err(Error::Invalid("NPC checkpoint identity change or rewind"));
            }
            for old in &previous.invocations {
                if let Some(new) = value
                    .invocations
                    .iter()
                    .find(|i| i.operation == old.operation)
                    && (old.event_id != new.event_id
                        || old.key_version != new.key_version
                        || old.random_position > new.random_position)
                {
                    return Err(Error::Invalid("NPC invocation identity or RNG rewind"));
                }
            }
        }
        _ => return Err(Error::Conflict(value.source)),
    }
    let id = value.source;
    if let Some(old) = tx.npc_source_head(id)? {
        let prior = NpcWorkflowSaveV3::decode_or_migrate(&old.checkpoint)
            .map_err(|_| Error::Corrupt("prior NPC"))?;
        if let Some(loc) = prior.location {
            tx.remove(K::NpcCell(loc.cell >> 16, id))
        }
    }
    for (flag, visible) in [
        value.archive.is_some(),
        !value.completed || value.archive.is_some(),
        !value.completed,
    ]
    .into_iter()
    .enumerate()
    {
        let key = K::NpcList(flag as u8, id);
        if visible {
            tx.put(key, ())?
        } else {
            tx.remove(key)
        }
    }
    if value.archive.is_none()
        && let Some(loc) = value.location.as_ref()
    {
        tx.put(K::NpcCell(loc.cell >> 16, id), ())?;
    }
    tx.put(key, (update.expected_version + 1, &update.checkpoint))?;
    tx.put(K::NpcHead(id), (source_version, update.invocation))
}
pub(super) fn prepare(
    tx: &mut Transaction<'_>,
    update: &NpcWorkflowUpdate,
    value: &NpcWorkflowSaveV3,
) -> Result<u64, Error> {
    let source = value.source;

    let head = tx.npc_source_head(source)?;
    let version = head
        .as_ref()
        .map_or(0, |h| h.source_version)
        .checked_add(1)
        .filter(|v| *v <= i64::MAX as u64)
        .ok_or(Error::Invalid("NPC source version overflow"))?;
    if value.source_version != 0 && value.source_version != version {
        return Err(Error::Conflict(source));
    }
    if let Some(head) = head {
        let old = NpcWorkflowSaveV3::decode_or_migrate(&head.checkpoint)
            .map_err(|_| Error::Invalid("prior NPC source head"))?;
        if value.source_version == 0
            && (old.source_version != 0 || head.invocation != update.invocation && !head.completed)
        {
            return Err(Error::Invalid(
                "legacy NPC source writer cannot replace canonical head",
            ));
        }
        if !old.completed {
            if old.source_template != 0 && old.source_template != value.source_template {
                return Err(Error::Invalid("NPC active source template change"));
            }
            if old.program_hash != value.program_hash
                || old.content_generation != value.content_generation
                || old.key_version != value.key_version
                || old.logical_now > value.logical_now
                || old.next_order > value.next_order
                || old.remaining_instructions < value.remaining_instructions
                || old.active_operation > value.active_operation
            {
                return Err(Error::Invalid(
                    "NPC source head rewind or definition change",
                ));
            }
            for old in &old.invocations {
                if let Some(new) = value
                    .invocations
                    .iter()
                    .find(|i| i.operation == old.operation)
                    && (old.event_id != new.event_id
                        || old.key_version != new.key_version
                        || old.random_position > new.random_position)
                {
                    return Err(Error::Invalid("NPC source invocation rewind"));
                }
            }
        }
    }
    Ok(version)
}

impl Transaction<'_> {
    pub fn npc_source_head(&mut self, source: u32) -> Result<Option<StoredNpcSourceHead>, Error> {
        self.stage(|tx| {
            if source == 0 {
                return Err(Error::Invalid("NPC id"));
            }
            let Some((source_version, invocation)) =
                tx.get::<(u64, [u8; 16])>(K::NpcHead(source))?
            else {
                return Ok(None);
            };
            let (workflow_version, checkpoint): (i64, Vec<u8>) =
                tx.required(K::Workflow(invocation))?;
            let v = NpcWorkflowSaveV3::decode_or_migrate(&checkpoint)
                .map_err(|_| Error::Corrupt("NPC checkpoint"))?;
            if v.source != source || v.invocation != invocation {
                return Err(Error::Corrupt("NPC identity"));
            }
            Ok(Some(StoredNpcSourceHead {
                source,
                source_version,
                source_template: v.source_template,
                invocation,
                workflow_version,
                completed: v.completed,
                checkpoint,
            }))
        })
    }
    pub fn npc_sources_outside_region(
        &mut self,
        ids: &[u32],
        landblock: u16,
    ) -> Result<Vec<u32>, Error> {
        self.stage(|tx| {
            if ids.len() > 4096 || ids.contains(&0) {
                return Err(Error::Invalid("NPC regional source identity bounds"));
            }

            let mut result = Vec::new();
            for &id in ids {
                if let Some(h) = tx.npc_source_head(id)? {
                    let v = NpcWorkflowSaveV3::decode_or_migrate(&h.checkpoint)
                        .map_err(|_| Error::Corrupt("NPC checkpoint"))?;
                    if v.archive.is_some()
                        || v.location
                            .is_some_and(|l| l.cell >> 16 != u32::from(landblock))
                    {
                        result.push(id)
                    }
                }
            }
            result.sort_unstable();
            result.dedup();
            Ok(result)
        })
    }
    pub fn npc_source_heads_in_region(
        &mut self,
        landblock: u16,
        after: Option<u32>,
        limit: u32,
    ) -> Result<Vec<StoredNpcSourceHead>, Error> {
        self.stage(|tx| {
            if !(1..=16).contains(&limit) {
                return Err(Error::Invalid("NPC regional source page"));
            }

            let r = u32::from(landblock);
            let Some(start) = after.unwrap_or(0).checked_add(1) else {
                return Ok(Vec::new());
            };
            let mut result = Vec::new();
            for key in tx.keys(
                K::NpcCell(r, start),
                K::NpcCell(r, u32::MAX),
                limit as usize,
            ) {
                if let K::NpcCell(_, id) = key {
                    result.push(tx.npc_source_head(id)?.ok_or(Error::Corrupt("NPC cell"))?)
                }
            }
            Ok(result)
        })
    }
    fn page(&mut self, flag: u8, after: Option<u32>, limit: u32) -> Result<Vec<u32>, Error> {
        if !(1..=256).contains(&limit) {
            return Err(Error::Invalid("page limit"));
        }
        let Some(start) = after.unwrap_or(0).checked_add(1) else {
            return Ok(Vec::new());
        };
        Ok(self
            .keys(
                K::NpcList(flag, start),
                K::NpcList(flag, u32::MAX),
                limit as usize,
            )
            .into_iter()
            .filter_map(|k| match k {
                K::NpcList(_, id) => Some(id),
                _ => None,
            })
            .collect())
    }
    pub fn archived_npc_source_ids(
        &mut self,
        after: Option<u32>,
        limit: u32,
    ) -> Result<Vec<u32>, Error> {
        self.stage(|tx| tx.page(0, after, limit))
    }
    pub fn suppressed_npc_source_ids(
        &mut self,
        after: Option<u32>,
        limit: u32,
    ) -> Result<Vec<u32>, Error> {
        self.stage(|tx| tx.page(1, after, limit))
    }
    pub fn pending_npc_source_ids(
        &mut self,
        after: Option<u32>,
        limit: u32,
    ) -> Result<Vec<u32>, Error> {
        self.stage(|tx| tx.page(2, after, limit))
    }

    fn npc_inventory(&mut self, id: u32) -> Result<Vec<LocatedSnapshot>, Error> {
        let mut rows = self.forest(self.children(id, 1025), 1, Default::default(), true)?;
        rows.sort_by_key(|r| r.aggregate.object_id);
        for r in &rows {
            let (id, p) = super::inventory::decode_placed_snapshot(&r.aggregate.bytes)?;
            if id != r.aggregate.object_id || super::inventory::dto_place(&p) != r.placement {
                return Err(Error::OwnershipConflict);
            }
        }
        Ok(rows)
    }
    pub fn load_npc_source_inventory(
        &mut self,
        source: u32,
        source_version: u64,
    ) -> Result<Vec<LocatedSnapshot>, Error> {
        self.stage(|tx| {
            if source == 0 || source_version == 0 || source_version > i64::MAX as u64 {
                return Err(Error::Invalid("NPC source inventory head"));
            }

            let h = tx
                .npc_source_head(source)?
                .filter(|h| h.source_version == source_version)
                .ok_or(Error::Conflict(source))?;
            let value = NpcWorkflowSaveV3::decode(&h.checkpoint)
                .map_err(|_| Error::Corrupt("NPC checkpoint"))?;
            let proof = value
                .inventory
                .ok_or(Error::Invalid("NPC inventory proof"))?;
            for item in proof.items {
                if item.persisted_version <= 0 || tx.version(item.id)? < item.persisted_version {
                    return Err(Error::Conflict(item.id));
                }
            }
            tx.npc_inventory(source)
        })
    }
}
pub(super) fn validate_committed_inventory(
    tx: &mut Transaction<'_>,
    update: &NpcWorkflowUpdate,
) -> Result<(), Error> {
    let value = validate(update)?;
    let Some(proof) = &value.inventory else {
        return Ok(());
    };
    if proof.source_persisted_version <= 0 {
        return Err(Error::Invalid("NPC source aggregate fence"));
    }

    let root = tx.aggregate(value.source)?;
    if root.persisted_version != proof.source_persisted_version {
        return Err(Error::Conflict(value.source));
    }
    let bytes = root.bytes;
    let entity = if let Ok(saved) = bace_storage_codec::EntitySaveV1::decode_item(&bytes) {
        saved
    } else {
        ItemSaveV5::decode_or_migrate(&bytes, None)
            .map_err(|_| Error::Invalid("NPC root aggregate kind"))?
            .previous
            .previous
            .previous
            .entity
    };
    if entity.object_id != value.source
        || entity.mutation_revision != proof.source_mutation_revision
    {
        return Err(Error::Conflict(value.source));
    }
    let current = tx.npc_inventory(value.source)?;
    if current.len() != proof.items.len() {
        return Err(Error::Invalid("NPC source inventory incomplete journal"));
    }
    for item in &proof.items {
        let row = current
            .iter()
            .find(|r| r.aggregate.object_id == item.id)
            .ok_or(Error::Conflict(item.id))?;
        if item.persisted_version <= 0
            || row.aggregate.persisted_version != item.persisted_version
            || row.placement
                != (DurableItemPlace::Contained {
                    container: item.container,
                    slot: item.slot,
                    pack_slot: item.pack_slot,
                    equipped: item.equipped,
                })
        {
            return Err(Error::Conflict(item.id));
        }
        let decoded = ItemSaveV5::decode_or_migrate(&row.aggregate.bytes, None)
            .map_err(|_| Error::Invalid("NPC source item payload"))?;
        if decoded.entity.mutation_revision != item.revision {
            return Err(Error::Conflict(item.id));
        }
    }
    Ok(())
}
