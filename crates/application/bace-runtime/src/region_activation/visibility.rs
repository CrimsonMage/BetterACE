//! Cold accepted-region rendering closure, retaining native equipped sources.
use super::*;
use crate::{
    region_unload_saves::RegionItemSource,
    visibility_assets::{PreparedVisibilityObject, VisibilitySource, prepare_visibility_object},
};
use bace_types::EntityId;
impl VerifiedRegionAssets {
    pub fn prepare_visibility_sources(
        &mut self,
        rows: Vec<VisibilitySource<'_>>,
    ) -> Result<Vec<PreparedVisibilityObject>, String> {
        self.prepare_with_hook_items(rows, &BTreeMap::new())
    }
    fn prepare_with_hook_items(
        &mut self,
        rows: Vec<VisibilitySource<'_>>,
        displayed: &BTreeMap<u32, &bace_content::WeenieV1>,
    ) -> Result<Vec<PreparedVisibilityObject>, String> {
        let sources: Vec<_> = rows
            .iter()
            .flat_map(|r| std::iter::once(r.source).chain(r.equipment.iter().map(|(_, s, _)| *s)))
            .chain(displayed.values().copied())
            .collect();
        let chargen = bace_dat::CharGen::decode(
            &self
                .portal
                .read(bace_dat::CharGen::RECORD_ID)
                .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        let additional_palettes: Vec<_> = rows
            .iter()
            .filter(|row| {
                crate::generator_preparation::is_creature_template(row.source.weenie_type)
            })
            .flat_map(|row| crate::npc_appearance::palette_sets(row.source, &chargen))
            .collect();
        let appearance = crate::player_entry::PreparedEntryAppearanceAssets::prepare_with_palettes(
            &mut self.portal,
            &sources,
            &additional_palettes,
        )?;
        let assets = appearance.borrowed(&chargen);
        rows.into_iter()
            .map(|row| {
                if let Some(item) = displayed.get(&row.entity.0) {
                    return Ok(PreparedVisibilityObject {
                        incarnation: row.incarnation,
                        revision: row.revision,
                        description: crate::visibility_assets::hook_description(
                            row.entity,
                            row.source,
                            Some(item),
                            &assets,
                        )?,
                        children: vec![],
                    });
                }
                prepare_visibility_object(row, &assets)
            })
            .collect()
    }
    pub fn prepare_region_visibility(
        &mut self,
        prepared: &PreparedRegionActivation,
        encounters: &BTreeMap<u32, EntityId>,
        admitted: &std::collections::BTreeSet<EntityId>,
        items: &bace_simulation::PreparedWorldRegionItems,
        sources: &BTreeMap<u32, RegionItemSource>,
    ) -> Result<Vec<PreparedVisibilityObject>, String> {
        let mut rows = Vec::new();
        for (id, source) in prepared
            .content
            .instances
            .iter()
            // Dwelling controllers and hooks require their live access
            // projection. Their authored Slumlord still owns the buy panel.
            .filter(|i| !matches!(i.template.weenie_type, 53 | 56))
            .filter(|i| {
                !i.source.is_link_child
                    || prepared
                        .door_switches
                        .contains_key(&EntityId(i.source.guid))
                    || i.template.weenie_type == 55
                        && prepared.content.instances.iter().any(|parent| {
                            parent.template.weenie_type == 53
                                && parent
                                    .links
                                    .iter()
                                    .any(|link| link.child_guid == i.source.guid)
                        })
            })
            .map(|i| (EntityId(i.source.guid), i.template.as_ref()))
            .chain(
                prepared
                    .content
                    .encounters
                    .iter()
                    .map(|e| (encounters[&e.source.id], e.template.as_ref())),
            )
        {
            if !admitted.contains(&id) {
                continue;
            }
            let equipment = sources
                .values()
                .filter_map(|item| match item.item.placement {
                    Some(bace_storage_codec::ItemPlacementV2::Contained {
                        container,
                        equipped,
                        ..
                    }) if container == id.0 && equipped != 0 => Some((
                        EntityId(item.item.entity.object_id),
                        &item.item.entity.state,
                        equipped,
                    )),
                    _ => None,
                })
                .collect();
            rows.push(VisibilitySource {
                entity: id,
                incarnation: prepared.fence.activation_epoch,
                revision: prepared.fence.content_generation.max(1),
                source,
                equipment,
                missile_combat: false,
            });
        }
        for root in &items.roots {
            let source = sources
                .get(&root.entity.0)
                .ok_or("restored visible root source absent")?;
            rows.push(VisibilitySource {
                entity: root.entity,
                incarnation: prepared.fence.activation_epoch,
                revision: u64::try_from(source.item.persisted_version.max(1))
                    .map_err(|_| "negative visible revision")?,
                source: &source.item.entity.state,
                equipment: vec![],
                missile_combat: false,
            });
        }
        let mut displayed = BTreeMap::new();
        for source in sources.values() {
            if let Some(bace_storage_codec::ItemPlacementV2::Contained { container, .. }) =
                source.item.placement
                && sources
                    .get(&container)
                    .is_some_and(|s| s.item.entity.state.weenie_type == 56)
                && displayed
                    .insert(container, &source.item.entity.state)
                    .is_some()
            {
                return Err("multiple items on one hook".into());
            }
        }
        self.prepare_with_hook_items(rows, &displayed)
    }
}
