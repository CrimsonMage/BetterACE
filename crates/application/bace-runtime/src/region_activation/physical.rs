//! Final equipped NPC animation preparation stays on the existing cold worker.
use super::*;
impl VerifiedRegionAssets {
    pub fn prepare_npc_loadout_motions(
        &mut self,
        source: &bace_content::WeenieV1,
        loadout: &mut bace_simulation::PreparedNpcLoadout,
        equipment: &[bace_combat::preparation::PhysicalEquipmentSource],
        generation: &bace_storage_codec::PackGeneration,
    ) -> Result<(), String> {
        let id = source
            .properties
            .data_ids
            .iter()
            .find(|p| p.id == 2)
            .map(|p| p.value)
            .ok_or("NPC motion table absent")?;
        let scale = source
            .properties
            .floats
            .iter()
            .find(|p| p.id == 39)
            .map_or(1.0, |p| p.value) as f32;
        let mut budget = 32 * 1024 * 1024;
        let table = self.cached_motion(id, &mut budget)?;
        let mut animations = BTreeMap::new();
        for data in table
            .cycles
            .values()
            .chain(table.modifiers.values())
            .chain(table.links.values().flat_map(|v| v.values()))
        {
            for segment in &data.animations {
                if let std::collections::btree_map::Entry::Vacant(entry) =
                    animations.entry(segment.animation_id)
                {
                    entry.insert(
                        (*self.cached_animation(segment.animation_id, &mut budget)?).clone(),
                    );
                }
            }
        }
        let inert = !loadout.profile.attackable && loadout.profile.maneuvers.is_empty();
        let (motions, styles) = if inert {
            // Passive actors can have authored movement for scripts. A
            // stationary sign retains its Ready-only motion preparation.
            let locomotion = if source.properties.body_parts.is_empty() {
                crate::world_admission::prepare_stationary_locomotion(&table, &animations, scale)?
            } else {
                prepare_source_locomotion(source, &table, &animations, scale)?.0
            };
            (Vec::new(), vec![locomotion])
        } else {
            let motion_assets = crate::physical_assets::PhysicalMotionAssets {
                table: &table,
                animations: &animations,
                current_motion: 0x41000003,
                current_speed: 1.0,
                scale,
                modifiers: &[],
            };
            if equipment.is_empty()
                && loadout.profile.maneuvers.is_empty()
                && crate::generator_preparation::is_stationary_target(source)
            {
                let locomotion = crate::world_admission::prepare_stationary_locomotion(
                    &table,
                    &animations,
                    scale,
                )?;
                // Empty equipment normally chooses HandCombat. Keep the
                // original stationary Ready style through this final refresh.
                Arc::make_mut(&mut loadout.profile).style = locomotion.profile.style;
                (
                    crate::physical_assets::prepare_physical_motion_assets(
                        &loadout.profile,
                        motion_assets,
                    )?,
                    vec![locomotion],
                )
            } else {
                crate::physical_assets::prepare_npc_motion_assets(&loadout.profile, motion_assets)?
            }
        };
        loadout.death_motions = if inert {
            Vec::new()
        } else {
            crate::physical_assets::prepare_death_motion_assets(
                &table,
                &animations,
                &styles,
                scale,
            )?
        };
        let skills = bace_dat::SkillTable::decode(&read(
            &mut self.portal,
            bace_dat::SkillTable::RECORD_ID,
            &mut budget,
        )?)
        .map_err(|e| e.to_string())?;
        let filter = bace_dat::QualityFilter::decode(&read(
            &mut self.portal,
            bace_dat::QualityFilter::RECORD_ID,
            &mut budget,
        )?)
        .map_err(|e| e.to_string())?;
        // Loadout rebuilding may run on a different cold worker than the
        // original creature admission. Reuse that worker's verified cache.
        if self.vitals.is_none() {
            self.vitals = Some(
                bace_dat::VitalTable::decode(&read(&mut self.portal, 0x0e000003, &mut budget)?)
                    .map_err(|e| e.to_string())?,
            );
        }
        let mut combat_assets = crate::npc_combat_assets::prepare_npc_combat_assets(
            Arc::new(source.clone()),
            loadout.profile.clone(),
            equipment,
            &skills,
            self.vitals.as_ref().ok_or("NPC vital table unavailable")?,
            &filter,
        )?;
        let spells = self
            .portal
            .read_spell_table(&mut budget)
            .map_err(|e| e.to_string())?;
        let mut ids =
            bace_magic::required_proc_spells(&combat_assets.damage, &combat_assets.physical)
                .map_err(|e| format!("NPC proc dependency: {e:?}"))?;
        ids.extend(bace_combat::physical::physical_dirty_spell_dependencies(
            &combat_assets.physical,
        ));
        let mut monster_ids = Vec::new();
        if let Some(book) = combat_assets
            .monster_spellbook()
            .map_err(|e| format!("NPC spellbook: {e:?}"))?
        {
            monster_ids.extend(book.entries().iter().map(|entry| entry.spell));
            // GDLE CreatureBeginCast plays CastSpell in the current style.
            // Only styles with an authored link and stop are eligible.
            let mut error = None;
            for style in &styles {
                match crate::world_admission::prepare_motion_chain(
                    &table,
                    &animations,
                    crate::world_admission::MotionChainRequest {
                        style: style.profile.style,
                        current_motion: 0x41000003,
                        current_speed: 1.,
                        action: 0x400000d3,
                        action_speed: 2.,
                        scale,
                        modifiers: &[],
                    },
                ) {
                    Ok(chain) => combat_assets.monster_cast_motions.push(chain),
                    Err(reason) => error = Some(reason),
                }
            }
            if combat_assets.monster_cast_motions.is_empty() {
                return Err(format!(
                    "NPC {} missing CastSpell: {error:?}",
                    source.weenie_id
                ));
            }
        }
        ids.sort_unstable();
        ids.dedup();
        combat_assets.server_magic = self
            .prepare_server_spells(
                generation,
                &spells,
                ids,
                &monster_ids,
                &mut combat_assets.unsupported_monster_spells,
            )?
            .batch;
        combat_assets.registry_items = loadout.items.iter().map(|item| item.id).collect();
        combat_assets.registry_items.sort_unstable();
        loadout.combat_assets = Some(Arc::new(combat_assets));
        loadout.physical_motions = motions;
        loadout.locomotion_styles = styles;
        Ok(())
    }
}
