//! ACE 47edade3 House.ActivateLinks, Hook and Storage: only a unique,
//! authored child of an admitted dwelling may become an access-controlled
//! container. Both first load and restart use the normal world forest.
use super::*;
use crate::{game_inventory::FrozenInventoryItem, region_unload_saves::RegionItemSource};
use bace_simulation::{PreparedWorldRegionItems, PreparedWorldRegionRoot};
use bace_storage_codec::{EntitySaveV1, HouseSaveV3, ItemPlacementV2};

fn links(region: &crate::world_content::PreparedRegion) -> Result<BTreeMap<u32, u32>, String> {
    let mut parents = BTreeMap::new();
    let children: BTreeSet<_> = region
        .instances
        .iter()
        .filter(|i| i.source.is_link_child && matches!(i.template.weenie_type, 56 | 57))
        .map(|i| i.source.guid)
        .collect();
    for home in region
        .instances
        .iter()
        .filter(|i| !i.source.is_link_child && i.template.weenie_type == 53)
    {
        for link in &home.links {
            if children.contains(&link.child_guid)
                && parents.insert(link.child_guid, home.source.guid).is_some()
            {
                return Err("ambiguous dwelling container linkage".into());
            }
        }
    }
    Ok(parents)
}

pub(super) fn prepare(
    prepared: &PreparedRegionActivation,
    items: &mut PreparedWorldRegionItems,
    sources: &mut BTreeMap<u32, RegionItemSource>,
) -> Result<(), String> {
    let parents = links(&prepared.content)?;
    let restored: BTreeMap<_, _> = items
        .roots
        .iter()
        .enumerate()
        .map(|(n, root)| (root.entity.0, n))
        .collect();
    for (&id, source) in sources.iter() {
        if matches!(source.item.entity.state.weenie_type, 56 | 57) && !parents.contains_key(&id) {
            return Err("saved housing container without a linked dwelling".into());
        }
    }
    for row in prepared
        .content
        .instances
        .iter()
        .filter(|row| parents.contains_key(&row.source.guid))
    {
        let i = &row.source;
        let id = EntityId(i.guid);
        if !(0x70000000..0x80000000).contains(&id.0) {
            return Err("invalid dwelling container identity".into());
        }
        let shape = prepared
            .physical
            .get(&row.template.weenie_id)
            .ok_or("dwelling setup missing")?
            .as_ref()
            .map_err(Clone::clone)?
            .shape
            .clone();
        let origin = bace_geometry::Vec3::new(i.origin_x, i.origin_y, i.origin_z);
        let cell = if i.obj_cell_id & 0xffff == 0 {
            let center = shape
                .spheres()
                .first()
                .ok_or("housing container shape")?
                .center;
            crate::region_geometry::normalize_outdoor(i.obj_cell_id | 0xffff, origin + center)?.0
        } else {
            i.obj_cell_id
        };
        if cell >> 16 != u32::from(prepared.fence.landblock)
            || prepared.geometry.cell(cell).is_none()
        {
            return Err("dwelling container outside verified region".into());
        }
        let position = bace_content::Position {
            obj_cell_id: cell,
            position_x: i.origin_x,
            position_y: i.origin_y,
            position_z: i.origin_z,
            rotation_x: i.angles_x,
            rotation_y: i.angles_y,
            rotation_z: i.angles_z,
            rotation_w: i.angles_w,
        };
        let placement = ItemPlacementV2::World(position);
        if let Some(source) = sources.get(&i.guid) {
            let &index = restored.get(&i.guid).ok_or("missing dwelling world root")?;
            if source.item.entity.state.weenie_id != i.weenie_class_id
                || source.item.entity.state.weenie_type != row.template.weenie_type
                || source.item.placement.as_ref() != Some(&placement)
                || source.corpse.is_some()
                || source.item.construction.is_some()
            {
                return Err("saved dwelling container changed identity or pose".into());
            }
            items.roots[index].dwelling = true;
            continue;
        }
        if sources.len() >= 4096 {
            return Err("dwelling source capacity".into());
        }
        let (item, container) = crate::generator_items::prepare_inventory_item(
            &row.template,
            id,
            1,
            bace_inventory::ItemPlace::World,
        )?;
        let mut container = container.ok_or("missing dwelling container capacities")?;
        container.generation = prepared.fence.activation_epoch;
        items.containers.push(container);
        items.items.push(item);
        items.registries.push((
            id,
            bace_magic::EnchantmentRegistry::new(4096).map_err(|_| "dwelling registry")?,
        ));
        items.roots.push(PreparedWorldRegionRoot {
            entity: id,
            dwelling: true,
            shape,
            corpse: None,
            location: bace_gameplay_api::GeneratorLocation {
                cell,
                origin: [i.origin_x, i.origin_y, i.origin_z],
                rotation: [i.angles_x, i.angles_y, i.angles_z, i.angles_w],
            },
        });
        sources.insert(
            i.guid,
            RegionItemSource {
                corpse: None,
                item: FrozenInventoryItem {
                    entity: EntitySaveV1 {
                        object_id: i.guid,
                        template_revision: prepared.fence.content_generation,
                        mutation_revision: 1,
                        state: (*row.template).clone(),
                    },
                    placement: Some(placement),
                    persisted_version: 0,
                    corpse: None,
                    construction: None,
                    source_destination: None,
                    enchantments: vec![],
                },
            },
        );
    }
    Ok(())
}

pub(super) async fn admit(
    store: &SqliteStore,
    epoch: u64,
    prepared: &PreparedRegionActivation,
    ready: &mut cold::Finished,
) -> Result<(), String> {
    let parents = links(&prepared.content)?;
    let mut displayed = BTreeMap::new();
    for home in prepared
        .content
        .instances
        .iter()
        .filter(|i| i.template.weenie_type == 53 && !i.source.is_link_child)
    {
        let house = home.source.guid;
        let Some(row) = store.load(house).await.map_err(|e| e.to_string())? else {
            continue;
        };
        let state = HouseSaveV3::decode_migrate(&row.bytes).map_err(|e| e.to_string())?;
        if state.entity.object_id != house
            || state.entity.state.weenie_id != home.template.weenie_id
        {
            return Err("house barrier identity".into());
        }
        let owner_account = match state.owner_id {
            Some(owner) => Some(
                store
                    .housing_owner_identity(owner)
                    .await
                    .map_err(|e| e.to_string())?
                    .0,
            ),
            None => None,
        };
        displayed.insert(house, state.owner_id.is_none() || state.hooks_visible);
        ready
            .input
            .items
            .barriers
            .push(bace_simulation::HouseBarrier {
                house: EntityId(house),
                generation: state.access_generation,
                owner_account,
                open: state.open_to_all,
                guests: state.access.iter().map(|g| EntityId(g.player_id)).collect(),
                monarch: state
                    .entity
                    .state
                    .properties
                    .instance_ids
                    .iter()
                    .find(|p| p.id == 26)
                    .map(|p| EntityId(p.value)),
            });
    }
    if parents.is_empty() {
        return Ok(());
    }
    let occupied: BTreeSet<_> = ready
        .sources
        .values()
        .filter_map(|source| match source.item.placement {
            Some(ItemPlacementV2::Contained { container, .. }) => Some(container),
            _ => None,
        })
        .collect();
    for view in &mut ready.views {
        let id = view.description.object_id;
        let Some(&house) = parents.get(&id) else {
            continue;
        };
        if ready
            .sources
            .get(&id)
            .ok_or("missing linked house container")?
            .item
            .entity
            .state
            .weenie_type
            != 56
        {
            continue;
        }
        let visible = displayed.get(&house).copied().unwrap_or(true);
        view.set_hook_visible(visible || occupied.contains(&id));
    }
    crate::game_runtime::housing::bootstrap_container_roots(store, epoch, &mut ready.sources).await
}

impl crate::visibility_assets::PreparedVisibilityObject {
    /// Carry the initial hidden state in the pending description until the
    /// visibility owner takes it. Its reusable client model stays visible.
    pub(crate) fn set_hook_visible(&mut self, visible: bool) {
        let flags = &mut Arc::make_mut(&mut self.description).game.description_flags;
        if visible {
            *flags &= !0x80;
        } else {
            *flags |= 0x80;
        }
    }
}

#[cfg(test)]
mod tests;
