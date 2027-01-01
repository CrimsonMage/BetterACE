//! Bounded off-simulation preparation of region content from immutable packs.
//! Prepared content is not a geometry admission token and cannot install a pose.
use bace_content::{EncounterRowV1, LandblockInstanceRowV1, WeenieTemplate, WorldRecordV1};
use bace_storage_codec::{PackGeneration, PackKey, PackLookup};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, mpsc},
    thread,
};

#[derive(Clone)]
pub struct PreparedInstance {
    pub source: LandblockInstanceRowV1,
    pub template: Arc<WeenieTemplate>,
    pub links: Vec<bace_content::InstanceLinkTargetV1>,
}
#[derive(Clone)]
pub struct PreparedEncounter {
    pub source: EncounterRowV1,
    pub template: Arc<WeenieTemplate>,
}
pub struct PreparedRegion {
    /// Bounded immutable generator/create-list template closure, including roots.
    pub templates: BTreeMap<u32, Arc<WeenieTemplate>>,
    pub content_generation: u64,
    pub landblock: u16,
    pub instances: Vec<PreparedInstance>,
    /// Preserve generator profile order even if the factory has no such WCID.
    pub(crate) missing_generator_links: BTreeMap<u32, LandblockInstanceRowV1>,
    pub(crate) missing_generator_templates: BTreeSet<u32>,
    pub encounters: Vec<PreparedEncounter>,
}
#[derive(Clone, Copy, Debug)]
pub struct RegionRequest {
    pub token: u64,
    pub landblock: u16,
}
pub struct RegionCompletion {
    pub request: RegionRequest,
    pub result: Result<PreparedRegion, String>,
}

/// Separate bounded capacity from pack writes, persistence and network DDD.
pub struct WorldContentWorker {
    jobs: mpsc::SyncSender<RegionRequest>,
    results: mpsc::Receiver<RegionCompletion>,
    thread: thread::JoinHandle<()>,
}
impl WorldContentWorker {
    pub fn start(generation: Arc<PackGeneration>, capacity: usize) -> Result<Self, String> {
        if !(1..=4).contains(&capacity) {
            return Err("world preparation capacity must be 1..=4".into());
        }
        let (jobs, inbox) = mpsc::sync_channel::<RegionRequest>(capacity);
        let (outbox, results) = mpsc::sync_channel(capacity);
        let thread = thread::Builder::new()
            .name("bace-world-assets".into())
            .spawn(move || {
                while let Ok(request) = inbox.recv() {
                    let result = prepare(&generation, request.landblock);
                    if outbox.send(RegionCompletion { request, result }).is_err() {
                        break;
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            jobs,
            results,
            thread,
        })
    }
    pub fn try_submit(&self, request: RegionRequest) -> Result<(), RegionRequest> {
        self.jobs.try_send(request).map_err(|e| match e {
            mpsc::TrySendError::Full(request) | mpsc::TrySendError::Disconnected(request) => {
                request
            }
        })
    }
    pub fn try_recv(&self) -> Result<RegionCompletion, mpsc::TryRecvError> {
        self.results.try_recv()
    }
    pub fn shutdown(self) -> Result<Vec<RegionCompletion>, String> {
        let Self {
            jobs,
            results,
            thread,
        } = self;
        drop(jobs);
        let completions = results.into_iter().collect();
        thread
            .join()
            .map_err(|_| "world preparation worker panicked".to_string())?;
        Ok(completions)
    }
}

pub(crate) fn prepare(
    generation: &PackGeneration,
    landblock: u16,
) -> Result<PreparedRegion, String> {
    let mut budget = 32 * 1024 * 1024;
    let index = match generation
        .lookup(PackKey {
            namespace: 2,
            id: u64::from(landblock),
        })
        .map_err(|e| e.to_string())?
    {
        PackLookup::Record(record) => bace_content_tools::decode_landblock_index(record.bytes())?,
        PackLookup::Missing | PackLookup::Tombstone => {
            return Ok(PreparedRegion {
                templates: BTreeMap::new(),
                content_generation: generation.revision(),
                landblock,
                missing_generator_links: BTreeMap::new(),
                missing_generator_templates: BTreeSet::new(),
                instances: Vec::new(),
                encounters: Vec::new(),
            });
        }
    };
    if index.landblock != landblock
        || index.instance_ids.len() + index.encounter_ids.len() > 4096
        || index.instance_ids.windows(2).any(|p| p[0] >= p[1])
        || index.encounter_ids.windows(2).any(|p| p[0] >= p[1])
    {
        return Err("region identity/count limit".into());
    }
    let mut templates = BTreeMap::new();
    let mut region = PreparedRegion {
        templates: BTreeMap::new(),
        content_generation: generation.revision(),
        landblock,
        missing_generator_links: BTreeMap::new(),
        missing_generator_templates: BTreeSet::new(),
        instances: Vec::with_capacity(index.instance_ids.len()),
        encounters: Vec::with_capacity(index.encounter_ids.len()),
    };
    for id in index.instance_ids {
        let record = row(
            generation,
            PackKey {
                namespace: 20,
                id: u64::from(id),
            },
            &mut budget,
        )?;
        let WorldRecordV1::LandblockInstance(source) = record else {
            return Err("instance index points to wrong kind".into());
        };
        if source.guid != id || source.obj_cell_id >> 16 != u32::from(landblock) {
            return Err("instance regional identity mismatch".into());
        }
        let links = match generation
            .lookup(PackKey {
                namespace: 3,
                id: u64::from(id),
            })
            .map_err(|e| e.to_string())?
        {
            PackLookup::Record(record) => {
                budget = budget
                    .checked_sub(record.bytes().len())
                    .ok_or("region link byte budget")?;
                let links = bace_content_tools::decode_instance_link_index(record.bytes())?;
                if links.parent_guid != id || links.children.len() > 4096 {
                    return Err("instance link identity/count limit".into());
                }
                links.children
            }
            PackLookup::Missing | PackLookup::Tombstone => Vec::new(),
        };
        if source.is_link_child
            && links.is_empty()
            && source.obj_cell_id & 0xffff != 0
            && !templates.contains_key(&source.weenie_class_id)
            && missing_template(generation, source.weenie_class_id)?
        {
            region.missing_generator_links.insert(id, source);
            continue;
        }
        let template = template(
            generation,
            source.weenie_class_id,
            &mut templates,
            &mut budget,
        )?;
        region.instances.push(PreparedInstance {
            source,
            template,
            links,
        });
    }
    validate_missing_links(&mut region)?;
    for id in index.encounter_ids {
        let record = row(
            generation,
            PackKey {
                namespace: 17,
                id: u64::from(id),
            },
            &mut budget,
        )?;
        let WorldRecordV1::Encounter(source) = record else {
            return Err("encounter index points to wrong kind".into());
        };
        if source.id != id || source.landblock != i32::from(landblock) {
            return Err("encounter regional identity mismatch".into());
        }
        let template = template(
            generation,
            source.weenie_class_id,
            &mut templates,
            &mut budget,
        )?;
        region
            .encounters
            .push(PreparedEncounter { source, template });
    }
    let mut checked = std::collections::BTreeSet::new();
    while let Some((&id, value)) = templates.iter().find(|(id, _)| !checked.contains(*id)) {
        checked.insert(id);
        let mut children = Vec::new();
        for row in &value.properties.generators {
            let child = row.weenie_class_id;
            if row.where_create & 0x40 != 0 || matches!(child, 0 | 3666) {
                continue;
            }
            if !templates.contains_key(&child) && missing_template(generation, child)? {
                region.missing_generator_templates.insert(child);
                if region.missing_generator_templates.len() > 4096 {
                    return Err("absent generator template limit".into());
                }
            } else {
                children.push(child);
            }
        }
        create_dependencies(generation, value, &mut children)?;
        for child in children.into_iter().filter(|id| *id != 0 && *id != 3666) {
            template(generation, child, &mut templates, &mut budget)?;
        }
        if templates.len() > 4096 {
            return Err("generator template closure limit".into());
        }
    }
    region.templates = templates;
    Ok(region)
}

// ACE WorldObject_Links.ActivateLinks and WorldObject_Generators.AddGeneratorLinks
// turn child rows into profiles before attempting the WCID factory lookup.
fn validate_missing_links(region: &mut PreparedRegion) -> Result<(), String> {
    if region.missing_generator_links.is_empty() {
        return Ok(());
    }
    let mut seen = BTreeSet::new();
    for parent in &region.instances {
        for link in &parent.links {
            let Some(child) = region.missing_generator_links.get(&link.child_guid) else {
                continue;
            };
            if parent.source.is_link_child
                || parent
                    .template
                    .properties
                    .generators
                    .first()
                    .is_none_or(|profile| profile.where_create & 0x40 != 0)
            {
                return Err(format!(
                    "missing required linked template {}",
                    child.weenie_class_id
                ));
            }
            seen.insert(child.guid);
            region
                .missing_generator_templates
                .insert(child.weenie_class_id);
        }
    }
    if seen.len() != region.missing_generator_links.len() {
        return Err("missing template for unowned link child".into());
    }
    Ok(())
}

/// Only a genuine factory miss can produce an empty spawn. An explicit
/// tombstone or a corrupt record must still fail preparation.
pub(crate) fn missing_template(generation: &PackGeneration, id: u32) -> Result<bool, String> {
    match generation
        .lookup(PackKey {
            namespace: 1,
            id: u64::from(id),
        })
        .map_err(|e| e.to_string())?
    {
        PackLookup::Missing => Ok(true),
        PackLookup::Record(_) => Ok(false),
        PackLookup::Tombstone => Err(format!("removed generator template {id}")),
    }
}

/// ACE 47edade3 Vendor.LoadInventoryItem and Creature.GenerateWieldList
/// continue after a null factory result. Skip only absent Shop and plain
/// Wield dependencies here. The actual source retains every row in order.
/// A second use of the same WCID can still be a required dependency.
pub(crate) fn create_dependencies(
    generation: &PackGeneration,
    source: &Arc<WeenieTemplate>,
    children: &mut impl Extend<u32>,
) -> Result<(), String> {
    let prepared = prepared_death_source(generation, source)?;
    for entry in &prepared.properties.create_list {
        let id = entry.weenie_class_id;
        if matches!(
            (source.weenie_type, entry.destination_type),
            (12, 4) | (10, 2)
        ) {
            match generation
                .lookup(PackKey {
                    namespace: 1,
                    id: u64::from(id),
                })
                .map_err(|e| e.to_string())?
            {
                PackLookup::Missing => continue,
                PackLookup::Tombstone => return Err(format!("removed create-list template {id}")),
                PackLookup::Record(_) => {}
            }
        }
        children.extend([id]);
    }
    Ok(())
}

/// ACE Creature_Death.GenerateTreasure selects before calling WorldObjectFactory.
/// A selected absent trophy produces nothing. Use the selector's existing empty
/// WCID in the death policy only, preserving weights, ordering and group boundaries.
/// Keep the pack template and its revision intact for all other consumers.
pub(crate) fn prepared_death_source(
    generation: &PackGeneration,
    source: &Arc<WeenieTemplate>,
) -> Result<Arc<WeenieTemplate>, String> {
    let mut prepared = source.clone();
    if source.weenie_type != 10 {
        return Ok(prepared);
    }
    for (index, row) in source.properties.create_list.iter().enumerate() {
        // Only probabilistic ContainTreasure rows on creatures. Unconditional
        // drops, equipment, container contents and generator roots remain strict.
        if row.destination_type != 9
            || row.weenie_class_id == 0
            || !(row.shade > 0.0 && row.shade < 1.0)
        {
            continue;
        }
        let key = PackKey {
            namespace: 1,
            id: u64::from(row.weenie_class_id),
        };
        match generation.lookup(key).map_err(|e| e.to_string())? {
            PackLookup::Record(_) => {}
            PackLookup::Missing => {
                Arc::make_mut(&mut prepared).properties.create_list[index].weenie_class_id = 0;
            }
            PackLookup::Tombstone => {
                return Err(format!("removed creature trophy template {}", key.id));
            }
        }
    }
    Ok(prepared)
}

fn row(
    generation: &PackGeneration,
    key: PackKey,
    budget: &mut usize,
) -> Result<WorldRecordV1, String> {
    let PackLookup::Record(record) = generation.lookup(key).map_err(|e| e.to_string())? else {
        return Err("missing regional world record".into());
    };
    *budget = budget
        .checked_sub(record.bytes().len())
        .ok_or("region byte budget")?;
    bace_content_tools::decode_world_record(record.bytes())
}
fn template(
    generation: &PackGeneration,
    id: u32,
    cache: &mut BTreeMap<u32, Arc<WeenieTemplate>>,
    budget: &mut usize,
) -> Result<Arc<WeenieTemplate>, String> {
    if let Some(template) = cache.get(&id) {
        return Ok(template.clone());
    }
    let PackLookup::Record(record) = generation
        .lookup(PackKey {
            namespace: 1,
            id: u64::from(id),
        })
        .map_err(|e| e.to_string())?
    else {
        return Err(format!(
            "missing required template {id}; region admission blocked"
        ));
    };
    *budget = budget
        .checked_sub(record.bytes().len())
        .ok_or("region byte budget")?;
    let value = bace_content_tools::decode(record.bytes()).map_err(|e| e.to_string())?;
    if value.weenie_id != id {
        return Err("template index identity mismatch".into());
    }
    let value = Arc::new(value);
    cache.insert(id, value.clone());
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bace_content::CreateListEntry;
    use bace_loot::{TreasureAssets, TreasureError, TreasureRandom};
    use std::sync::atomic::AtomicBool;

    #[derive(Clone)]
    struct Rolls(Vec<f64>);
    impl TreasureRandom for Rolls {
        fn unit(&mut self) -> Result<f64, TreasureError> {
            Ok(self.0.remove(0))
        }
        fn inclusive(&mut self, _: i32, _: i32) -> Result<i32, TreasureError> {
            panic!("unexpected integer draw")
        }
    }

    fn row(id: u32, destination_type: i32, shade: f32) -> CreateListEntry {
        CreateListEntry {
            database_record_id: id,
            destination_type,
            weenie_class_id: id,
            stack_size: 1,
            palette: 0,
            shade,
            try_to_bond: false,
        }
    }

    fn object(id: u32, weenie_type: u32) -> WeenieTemplate {
        WeenieTemplate {
            schema_version: 1,
            weenie_id: id,
            class_name: format!("test{id}"),
            weenie_type,
            last_modified: None,
            properties: Default::default(),
        }
    }

    #[test]
    fn absent_death_trophy_keeps_ace_probability_groups_and_required_dependencies() {
        let dir = tempfile::tempdir().unwrap();
        let pack = bace_content_tools::build_world_pack(
            &[object(2, 1), object(3, 1)],
            &[],
            dir.path(),
            &AtomicBool::new(false),
        )
        .unwrap();
        let generation = bace_storage_codec::load_manifest(&pack.manifest, Default::default())
            .unwrap()
            .open(dir.path(), Default::default())
            .unwrap();
        let mut creature = object(100, 10);
        creature.properties.create_list = vec![row(1, 9, 0.4), row(2, 9, 0.6), row(3, 9, 0.5)];
        let source = Arc::new(creature);
        let prepared = prepared_death_source(&generation, &source).unwrap();
        assert_eq!(source.properties.create_list[0].weenie_class_id, 1);
        let rows = &prepared.properties.create_list;
        assert_eq!(rows[0].weenie_class_id, 0);
        assert_eq!(rows[0].shade, 0.4);
        let catalog = |source: Arc<WeenieTemplate>| {
            crate::generator_catalog::prepare_generator_catalog(
                &generation,
                &BTreeMap::from([(source.weenie_id, source)]),
                Arc::new(TreasureAssets::default()),
                1.0,
            )
        };
        let templates = catalog(source.clone()).unwrap().templates;
        assert!(templates.contains_key(&2) && templates.contains_key(&3));
        // ACE Creature_Equipment.CreateListSelect groups by cumulative probability.
        // Creature_Death.GenerateTreasure skips null factory output after selection.
        let mut rng = Rolls(vec![0.25, 0.35]);
        let selected = bace_loot::generate_create_list_selection(rows, &mut rng).unwrap();
        assert_eq!(selected, [0, 2]);
        assert!(rng.0.is_empty());
        assert!(
            bace_loot::materialize_create_list_tree(&rows[0], &templates)
                .unwrap()
                .is_empty()
        );
        let mut rng = Rolls(vec![0.55, 0.8]);
        assert_eq!(
            bace_loot::generate_create_list_selection(rows, &mut rng).unwrap(),
            [1]
        );
        assert!(rng.0.is_empty());

        for (kind, destination) in [(10, 2), (12, 4)] {
            let mut optional = object(101, kind);
            optional.properties.create_list =
                vec![row(1, destination, 0.), row(2, destination, 0.)];
            let accepted = catalog(Arc::new(optional.clone())).unwrap();
            assert!(!accepted.templates.contains_key(&1));
            assert!(accepted.templates.contains_key(&2));
            assert_eq!(&*accepted.templates[&101], &optional);
            optional.properties.create_list.push(row(1, 1, 0.));
            assert!(catalog(Arc::new(optional)).is_err());
        }

        // A required reference to the same absent WCID must still reject admission.
        for (kind, destination, shade) in [
            (10, 9, 0.),
            (10, 9, 1.),
            (10, 4, 0.),
            (10, 10, 0.4),
            (12, 2, 0.),
            (20, 9, 0.4),
        ] {
            let mut required = (*source).clone();
            required.weenie_type = kind;
            required
                .properties
                .create_list
                .push(row(1, destination, shade));
            assert!(
                matches!(catalog(Arc::new(required)), Err(e) if e.contains("missing generator dependency template 1"))
            );
        }
    }

    #[test]
    #[ignore = "requires accepted native world pack"]
    fn harvest_reaper_encounters_keep_their_source_and_skip_only_absent_trophies() {
        let path = std::path::PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
        let generation = bace_storage_codec::load_manifest(&path, Default::default())
            .unwrap()
            .open(path.parent().unwrap(), Default::default())
            .unwrap();
        let region = prepare(&generation, 0x0972).unwrap();
        assert_eq!(region.encounters.len(), 6);
        let source = &region.templates[&36443];
        let prepared = prepared_death_source(&generation, source).unwrap();
        assert_eq!(prepared.properties.create_list.len(), 27);
        let mut changed = Vec::new();
        for (old, new) in source
            .properties
            .create_list
            .iter()
            .zip(&prepared.properties.create_list)
        {
            if old != new {
                changed.push(old.weenie_class_id);
                let mut expected = old.clone();
                expected.weenie_class_id = 0;
                assert_eq!(&expected, new);
            }
        }
        assert_eq!(changed, [39107, 39109, 34198, 34081]);
        let catalog = crate::generator_catalog::prepare_generator_catalog(
            &generation,
            &region.templates,
            Arc::new(TreasureAssets::default()),
            1.0,
        )
        .unwrap();
        assert!(Arc::ptr_eq(source, &catalog.templates[&36443]));
        assert!(catalog.templates.contains_key(&39108));
        // The linked generator exception cannot authorize a direct root.
        let required = template(&generation, 39896, &mut BTreeMap::new(), &mut 1024);
        assert!(matches!(required, Err(e) if e.contains("missing required template 39896")));
    }

    #[test]
    #[ignore = "requires accepted native world pack"]
    fn missing_factory_rows_in_the_eleven_flagged_landblocks() {
        let path = std::path::PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
        let generation = bace_storage_codec::load_manifest(&path, Default::default())
            .unwrap()
            .open(path.parent().unwrap(), Default::default())
            .unwrap();
        for (block, source, missing) in [
            (0x00a3, 36085, &[36576][..]),
            (0x00d5, 36085, &[36576]),
            (0x00db, 36085, &[36576]),
            (0x00e9, 36085, &[36576]),
            (
                0x1a73,
                35780,
                &[47238, 47257, 47276, 47314, 47333, 47352, 47371, 47409],
            ),
            (0xc6a9, 45501, &[45498, 45499, 45500]),
        ] {
            let region = prepare(&generation, block).unwrap_or_else(|e| panic!("{block:x}: {e}"));
            let catalog = crate::generator_catalog::prepare_generator_catalog(
                &generation,
                &region.templates,
                Arc::new(TreasureAssets::default()),
                1.0,
            )
            .unwrap_or_else(|e| panic!("{block:x}: {e}"));
            let original = &region.templates[&source];
            assert!(Arc::ptr_eq(original, &catalog.templates[&source]));
            let mut actual: Vec<_> = original
                .properties
                .create_list
                .iter()
                .filter(|row| {
                    !catalog.templates.contains_key(&row.weenie_class_id)
                        && row.weenie_class_id != 0
                })
                .map(|row| row.weenie_class_id)
                .collect();
            actual.sort_unstable();
            assert_eq!(actual, missing, "{block:x}");
            if source == 45501 {
                let stock =
                    bace_loot::materialize_vendor_shop_create_list(original, &catalog.templates)
                        .unwrap();
                let ids: Vec<_> = stock
                    .iter()
                    .map(|tree| tree.items[0].source.weenie_id)
                    .collect();
                let expected: Vec<_> = original
                    .properties
                    .create_list
                    .iter()
                    .filter(|r| r.destination_type == 4 && !missing.contains(&r.weenie_class_id))
                    .map(|r| r.weenie_class_id)
                    .collect();
                assert_eq!(ids, expected);
            }
        }
        for (block, parent, absent) in [
            (0x00b7, 0x700b704f, &[39896][..]),
            (0x00b8, 0x700b804d, &[39897]),
            (0x00b9, 0x700b9046, &[39895]),
            (0x8765, 0, &[71372, 71375]),
            (0x8966, 0, &[71372, 71375]),
        ] {
            let mut region =
                prepare(&generation, block).unwrap_or_else(|e| panic!("{block:x}: {e}"));
            let catalog = crate::generator_catalog::prepare_generator_catalog(
                &generation,
                &region.templates,
                Arc::new(TreasureAssets::default()),
                1.0,
            )
            .unwrap_or_else(|e| panic!("{block:x}: {e}"));
            assert_eq!(
                region
                    .missing_generator_templates
                    .iter()
                    .copied()
                    .collect::<Vec<_>>(),
                absent,
                "{block:x}"
            );
            assert!(absent.iter().all(|id| !catalog.templates.contains_key(id)));
            if parent != 0 {
                let original = region
                    .instances
                    .iter()
                    .find(|i| i.source.guid == parent)
                    .unwrap();
                let links =
                    crate::generator_preparation::region_generator_links(&region, parent).unwrap();
                assert_eq!(original.template.weenie_id, 1154);
                assert_eq!(links.len(), original.links.len());
                assert!(links.len() > 1);
                assert!(
                    links
                        .iter()
                        .zip(&original.links)
                        .all(|(g, l)| g.profile_id == l.child_guid)
                );
                assert_eq!(
                    links
                        .iter()
                        .filter(|g| g.weenie_class_id == absent[0])
                        .count(),
                    1
                );
                assert!(
                    links
                        .iter()
                        .filter(|g| g.weenie_class_id != absent[0])
                        .all(|g| catalog.templates.contains_key(&g.weenie_class_id))
                );
                // A non-generator parent cannot omit the same child.
                let owner = region
                    .instances
                    .iter_mut()
                    .find(|i| i.source.guid == parent)
                    .unwrap();
                owner.template = Arc::new(object(1154, 1));
                assert!(validate_missing_links(&mut region).is_err());
            }
        }
    }
}
