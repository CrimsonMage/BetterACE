//! Startup reads indexed spell rows and the pinned treasure dependency closure,
//! never all world templates. Run exclusively on bounded cold preparation capacity.
use super::*;
use bace_storage_codec::{PackKey, PackLookup};
#[cfg(test)]
mod events;
#[cfg(test)]
mod quests;

pub(crate) struct StartupWorldIndex {
    pub classes: bace_content::TemplateClassIndexV1,
    pub corpse_template: u32,
    pub quest_reports: std::collections::BTreeMap<String, bace_content::QuestRowV1>,
    pub quests: Vec<(String, bace_quests::QuestDefinition)>,
    pub events: Vec<bace_content::EventRowV1>,
}

/// Global accepted indexes. Region templates stay mapped and lazy.
pub(crate) fn load_startup_world_index(
    generation: &PackGeneration,
    treasure_table_set_id: u32,
) -> Result<StartupWorldIndex, String> {
    let PackLookup::Record(table_record) = generation
        .lookup(PackKey {
            namespace: 52,
            id: u64::from(treasure_table_set_id),
        })
        .map_err(|e| e.to_string())?
    else {
        return Err("accepted treasure table set missing".into());
    };
    if table_record.schema() != 1 {
        return Err("unsupported treasure table set schema".into());
    }
    let table_set = bace_content_tools::decode_treasure_table_set(table_record.bytes())?;
    if table_set.id != treasure_table_set_id {
        return Err("treasure table set identity mismatch".into());
    }
    #[cfg(not(test))]
    bace_loot::ace_tables::install(table_set)?;
    #[cfg(test)]
    {
        // Independent world fixtures share one process-wide treasure profile.
        // Reuse only an identical record. Matching the numeric ID is insufficient.
        static PROFILE: std::sync::OnceLock<Result<Vec<u8>, String>> = std::sync::OnceLock::new();
        let installed = PROFILE
            .get_or_init(|| {
                bace_loot::ace_tables::install(table_set)?;
                Ok(table_record.bytes().to_vec())
            })
            .as_ref()
            .map_err(Clone::clone)?;
        if installed.as_slice() != table_record.bytes() {
            return Err("test worlds require different treasure profiles".into());
        }
    }
    let PackLookup::Record(classes) = generation
        .lookup(PackKey {
            namespace: 49,
            id: 1,
        })
        .map_err(|e| e.to_string())?
    else {
        return Err("startup requires accepted class-name index".into());
    };
    let classes = bace_content_tools::decode_template_classes(classes.bytes())?;
    let corpse_template = classes
        .entries
        .iter()
        .find(|entry| entry.class_name == "corpse")
        .ok_or("accepted corpse class missing")?
        .template;
    let mut quest_reports = std::collections::BTreeMap::new();
    let quests = load_quest_definitions(generation, &mut quest_reports)?;
    Ok(StartupWorldIndex {
        classes,
        corpse_template,
        quests,
        quest_reports,
        events: load_event_definitions(generation)?,
    })
}

fn load_quest_definitions(
    generation: &PackGeneration,
    quest_reports: &mut std::collections::BTreeMap<String, bace_content::QuestRowV1>,
) -> Result<Vec<(String, bace_quests::QuestDefinition)>, String> {
    load_catalog(generation, 23, |record| {
        let bace_content::WorldRecordV1::Quest(row) = record else {
            return Err("startup quest namespace mismatch".into());
        };
        let definition =
            bace_quests::QuestDefinition::new(&row.name, row.min_delta, row.max_solves);
        let key = row.name.to_ascii_lowercase();
        let entry = (row.id, (row.name.clone(), definition));
        quest_reports.insert(key, row);
        Ok(entry)
    })
}

fn load_event_definitions(
    generation: &PackGeneration,
) -> Result<Vec<bace_content::EventRowV1>, String> {
    load_catalog(generation, 18, |record| {
        let bace_content::WorldRecordV1::Event(row) = record else {
            return Err("startup event namespace mismatch".into());
        };
        Ok((row.id, row))
    })
}

fn load_catalog<T>(
    generation: &PackGeneration,
    namespace: u16,
    mut adapt: impl FnMut(bace_content::WorldRecordV1) -> Result<(u32, T), String>,
) -> Result<Vec<T>, String> {
    let mut cursor = Some(PackKey {
        namespace: namespace - 1,
        id: u64::MAX,
    });
    let mut remaining_bytes = 2 * 1024 * 1024usize;
    let mut entries = Vec::new();
    loop {
        let rows = generation.scan(cursor, 128).map_err(|e| e.to_string())?;
        if rows.is_empty() {
            return Ok(entries);
        }
        for (key, value) in rows {
            cursor = Some(key);
            if key.namespace != namespace {
                return Ok(entries);
            }
            let PackLookup::Record(record) = value else {
                continue;
            };
            remaining_bytes = remaining_bytes
                .checked_sub(record.bytes().len())
                .ok_or_else(|| format!("startup namespace {namespace} byte capacity"))?;
            let (id, entry) = adapt(bace_content_tools::decode_world_record(record.bytes())?)?;
            if record.schema() != 1 || u64::from(id) != key.id || entries.len() >= 65_536 {
                return Err(format!("startup namespace {namespace} identity/capacity"));
            }
            entries.push(entry);
        }
    }
}
impl VerifiedRegionAssets {
    pub fn prepare_runtime_startup_assets(
        &mut self,
        generation: &Arc<PackGeneration>,
        policy: crate::startup_assets::StartupAssetPolicy,
    ) -> Result<crate::game_runtime::GameRuntimeStartupAssets, String> {
        self.prepare_runtime_startup_assets_traced(generation, policy, None, None)
    }

    pub(crate) fn prepare_runtime_startup_assets_traced(
        &mut self,
        generation: &Arc<PackGeneration>,
        policy: crate::startup_assets::StartupAssetPolicy,
        trace: Option<&crate::startup_trace::StartupTrace>,
        preloaded_world_index: Option<StartupWorldIndex>,
    ) -> Result<crate::game_runtime::GameRuntimeStartupAssets, String> {
        if generation.revision() == 0
            || policy.treasure_table_set_id == 0
            || policy.creature_think_interval == 0
            || policy.creature_corpse_decay_ticks == 0
            || policy.creature_think_interval > 30 * 60
            || policy.creature_corpse_decay_ticks > 30 * 86400
            || !policy.aetheria_drop_rate.is_finite()
            || policy.aetheria_drop_rate < 0.
            || !(-86400..=86400).contains(&policy.local_offset_seconds)
        {
            return Err("invalid startup asset policy".into());
        }
        let StartupWorldIndex {
            classes,
            corpse_template,
            quest_reports,
            quests,
            events,
        } = if let Some(index) = preloaded_world_index {
            index
        } else {
            let _step = trace
                .map(|trace| trace.step("load accepted treasure, class, event and quest indexes"));
            load_startup_world_index(generation, policy.treasure_table_set_id)?
        };
        let _step = trace.map(|trace| trace.step("load startup spell rows"));
        let mut budget = 64 * 1024 * 1024usize;
        let mut rows = BTreeMap::new();
        let mut cursor = Some(PackKey {
            namespace: 37,
            id: u64::MAX,
        });
        'rows: loop {
            let batch = generation.scan(cursor, 128).map_err(|e| e.to_string())?;
            if batch.is_empty() {
                break;
            }
            for (key, value) in batch {
                cursor = Some(key);
                if key.namespace != 38 {
                    break 'rows;
                }
                let PackLookup::Record(record) = value else {
                    continue;
                };
                budget = budget
                    .checked_sub(record.bytes().len())
                    .ok_or("startup spell byte capacity")?;
                let bace_content::WorldRecordV1::Spell(row) =
                    bace_content_tools::decode_world_record(record.bytes())?
                else {
                    return Err("startup spell namespace mismatch".into());
                };
                if record.schema() != 1 || u64::from(row.id) != key.id || rows.len() >= 16384 {
                    return Err("startup spell identity/capacity".into());
                }
                rows.insert(row.id, *row);
            }
        }
        drop(_step);
        let _step = trace.map(|trace| trace.step("decode startup portal DAT tables"));
        let spells = self
            .portal
            .read_spell_table(&mut budget)
            .map_err(|e| e.to_string())?;
        let vitae_template = prepare_vitae_template(&spells, &rows)?;
        let staff_magic = Arc::new(crate::staff_magic_assets::prepare_staff_magic_assets(
            &spells, &rows,
        )?);
        let xp = bace_dat::XpTable::decode(&read(
            &mut self.portal,
            bace_dat::XpTable::RECORD_ID,
            &mut budget,
        )?)
        .map_err(|e| e.to_string())?;
        let levels = Arc::new(
            bace_character::CharacterLevelTable::prepare(
                xp.character_level_xp,
                xp.character_level_skill_credits,
            )
            .map_err(|e| format!("startup level table: {e:?}"))?,
        );
        // Pinned ACE PortalDatDatabase loads ContractTable from 0x0e00001d.
        let contracts =
            bace_dat::ContractTable::decode(&read(&mut self.portal, 0x0e00_001d, &mut budget)?)
                .map_err(|e| format!("startup contract table: {e}"))?
                .contracts;
        let contract_catalog = Arc::new(crate::game_runtime::ContractCatalog::prepare(
            &contracts, &quests,
        )?);
        let contracts = contracts
            .into_iter()
            .map(|(id, contract)| (id, contract.name))
            .collect();
        let mapper = bace_dat::DualDidMapper::decode(&read(
            &mut self.portal,
            bace_dat::DualDidMapper::COMPONENT_RECORD_ID,
            &mut budget,
        )?)
        .map_err(|e| e.to_string())?;
        let components = bace_dat::SpellComponents::decode(&read(
            &mut self.portal,
            bace_dat::SpellComponents::RECORD_ID,
            &mut budget,
        )?)
        .map_err(|e| e.to_string())?;
        let mut component_names = BTreeMap::new();
        for (id, component) in components.components {
            if let Some(&template) = mapper.client_ids.get(&id)
                && template != 0
                && !component.name.is_empty()
                && component.name.len() <= 128
            {
                component_names.entry(template).or_insert(component.name);
            }
        }
        let component_templates: BTreeSet<_> = mapper
            .client_ids
            .values()
            .copied()
            .filter(|id| *id != 0)
            .collect();
        if component_templates.is_empty() || component_templates.len() > 4096 {
            return Err("startup component template capacity".into());
        }
        drop(_step);
        let _step = trace.map(|trace| trace.step("prepare startup projectile assets"));
        let projectile_ids: BTreeSet<_> = rows
            .values()
            .filter_map(|row| row.wcid)
            .filter(|id| *id != 0)
            .collect();
        if projectile_ids.len() > 1024 {
            return Err("startup projectile shape capacity".into());
        }
        let mut projectile_shapes = BTreeMap::new();
        let mut projectile_sources = Vec::new();
        for id in projectile_ids {
            let PackLookup::Record(record) = generation
                .lookup(PackKey {
                    namespace: 1,
                    id: u64::from(id),
                })
                .map_err(|e| e.to_string())?
            else {
                return Err(format!("startup spell template {id} missing"));
            };
            budget = budget
                .checked_sub(record.bytes().len())
                .ok_or("startup projectile byte capacity")?;
            let template = bace_content_tools::decode(record.bytes()).map_err(|e| e.to_string())?;
            if template.weenie_id != id {
                return Err("startup projectile template identity".into());
            }
            projectile_shapes.insert(id, self.prepare_world_item_shape(&template)?);
            projectile_sources.push(Arc::new(template));
        }
        let projectile_visibility =
            self.prepare_projectile_visibility_templates(&projectile_sources)?;
        drop(_step);
        let _step = trace.map(|trace| trace.step("prepare startup treasure assets"));
        let mut template_ids = bace_loot::pinned_treasure_templates()
            .map_err(|e| format!("treasure source closure: {e:?}"))?;
        // ACE 47edade3 LootGenerationFactory_Scroll.cs:29 resolves a rolled
        // spell against world scrolls, beyond the fixed ScrollWcids table.
        // Narrow Patches candidates using the already verified class index.
        // prepare_treasure_assets requires type 34 and DID 28 for the map.
        for entry in &classes.entries {
            let name = &entry.class_name;
            if name.contains("scroll") || name.contains("inscription") || name.contains("auraof") {
                if template_ids.len() >= 16384 {
                    return Err("startup treasure and scroll capacity".into());
                }
                template_ids.push(entry.template);
            }
        }
        let header = self.portal.header();
        let version = bace_dat::DatTableVersion {
            engine_version: header.engine_version,
            game_version: header.game_version,
            record_iteration: self
                .portal
                .records()
                .get(&bace_dat::SpellTable::RECORD_ID)
                .ok_or("startup spell record missing")?
                .iteration,
        };
        let treasure = crate::treasure_assets::prepare_treasure_assets(
            generation,
            &template_ids,
            &mut self.portal,
            version,
        )?;
        drop(_step);
        let _step = trace.map(|trace| trace.step("prepare startup recall locations"));
        let recall_locations = Arc::new(crate::portal_preparation::prepare_recall_locations(
            generation, &classes,
        )?);
        drop(_step);
        let creatures = crate::generator_preparation::CreatureAdmissionPolicy {
            corpse_template,
            think_interval: policy.creature_think_interval,
            corpse_decay_ticks: policy.creature_corpse_decay_ticks,
        };
        Ok(crate::game_runtime::GameRuntimeStartupAssets {
            runtime: crate::game_runtime::GameRuntimeAssets {
                npc_treasure: treasure.clone(),
                contract_catalog,
                world_open: policy.world_open,
                local_offset_seconds: policy.local_offset_seconds,
                staff_definitions: staff_magic.definitions.clone().into(),
                spell_rows: Arc::new(rows),
                component_templates: component_templates.into_iter().collect::<Vec<_>>().into(),
                component_names: Arc::new(component_names),
                material_names: Arc::new(self.prepare_material_names()?),
                projectile_shapes: Arc::new(projectile_shapes),
                projectile_visibility: Arc::new(projectile_visibility),
                creatures,
                policy: policy.player,
            },
            recall_locations,
            staff_magic,
            vitae_template,
            levels,
            quest_reports,
            quests,
            events,
            contracts,
            treasure,
            creatures,
            generators: Default::default(),
            aetheria_drop_rate: policy.aetheria_drop_rate,
        })
    }
}

// Pinned ACE 47edade3 EnchantmentManager.BuildEntry and UpdateVitae.
// First death needs a template even when no player has spell 666 yet.
// The registry installs the actor, layer, Vitae mask and policy value.
fn prepare_vitae_template(
    spells: &bace_dat::SpellTable,
    rows: &BTreeMap<u32, bace_content::SpellRowV1>,
) -> Result<bace_magic::EnchantmentEntry, String> {
    const VITAE: u32 = 666;
    let base = spells
        .spells
        .get(&VITAE)
        .filter(|spell| spell.meta_type == 1 && spell.meta_id == VITAE)
        .ok_or("missing DAT Vitae enchantment 666")?;
    let (duration, _, _) = base.enchantment.ok_or("missing Vitae duration")?;
    let def = crate::player_assets::player_enchantment_definition(VITAE, spells, rows)
        .ok_or("missing or invalid startup Vitae spell 666")?;
    let row = rows.get(&VITAE).ok_or("missing accepted Vitae spell 666")?;
    if duration != -1.0 || row.stat_mod_type.is_none() || row.stat_mod_key.is_none() {
        return Err("invalid permanent Vitae spell 666".into());
    }
    Ok(bace_magic::EnchantmentEntry {
        spell: VITAE,
        caster: 0,
        school: def.school,
        spec: bace_magic::EnchantmentSpec {
            category: def.category,
            power: def.power,
            duration,
            layer: 0,
            stat_type: def.stat_type,
            stat_key: def.stat_key,
            value: row.stat_mod_val.ok_or("missing Vitae stat value")?,
            beneficial: def.beneficial,
            set_id: None,
        },
        start_time: 0.,
        is_set_spell: def.is_set_spell,
        is_level8_aura: def.is_level8_aura,
        metadata: bace_magic::EnchantmentMetadata {
            enchantment_category: base.meta_type,
            degrade_modifier: def.degrade_modifier,
            degrade_limit: def.degrade_limit,
            ..Default::default()
        },
    })
}
