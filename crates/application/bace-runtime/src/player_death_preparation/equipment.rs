//! Rebuild only the worn survivors of the simulation's frozen loss selection.
//! The registry already includes vitae and every equipment-set transition.
use super::*;
use bace_simulation::{PlayerDeathTicket, PlayerReadSnapshot, PreparedEquipmentPhysical};
use bace_storage_codec::{ItemPlacementV2, ItemSaveV2, ItemSaveV3, ItemSaveV4};
use std::sync::Arc;

fn survivors(
    ticket: &PlayerDeathTicket,
    items: Vec<FrozenInventoryItem>,
) -> Result<Vec<ItemSaveV4>, String> {
    let mut retained = Vec::new();
    for mut item in items {
        let Some(
            placement @ ItemPlacementV2::Contained {
                container,
                equipped,
                ..
            },
        ) = item.placement
        else {
            continue;
        };
        if container != ticket.actor.0 || equipped == 0 {
            continue;
        }
        let id = EntityId(item.entity.object_id);
        if let Some(change) = ticket
            .inventory
            .proposal
            .changes
            .iter()
            .find(|c| c.after.id == id)
        {
            let before = change
                .before
                .as_ref()
                .ok_or("death worn item has no baseline")?;
            if before.revision != item.entity.mutation_revision
                || before.template != item.entity.state.weenie_id
                || !matches!(before.place, ItemPlace::Contained { container, equipped: mask, .. } if container == ticket.actor && mask == equipped)
            {
                return Err("death worn item changed".into());
            }
            if !matches!(change.after.place, ItemPlace::Contained {container, equipped: mask, ..} if container == ticket.actor && mask == equipped)
            {
                continue;
            }
            // A ranked split preserves the item identity, advances its revision,
            // and changes stack-dependent fields exactly as freeze_inventory.
            item.entity.mutation_revision = change.after.revision;
            if before.stack != change.after.stack {
                let after = &change.after;
                for (property, unit) in [(12, 1), (5, after.unit_burden), (19, after.unit_value)] {
                    let value = i32::try_from(u64::from(after.stack) * u64::from(unit))
                        .map_err(|_| "death worn stack overflow")?;
                    crate::game_inventory::set(
                        &mut item.entity.state.properties.ints,
                        property,
                        value,
                    );
                }
            }
        }
        retained.push(ItemSaveV4 {
            previous: ItemSaveV3 {
                previous: ItemSaveV2 {
                    entity: item.entity,
                    placement,
                },
                enchantments: item.enchantments,
            },
            construction: item.construction,
        });
    }
    retained.sort_by_key(|item| item.entity.object_id);
    Ok(retained)
}

pub struct DeathEquipmentInput<'a> {
    pub ticket: &'a PlayerDeathTicket,
    pub snapshot: &'a PlayerReadSnapshot,
    pub player: &'a PlayerSaveV6,
    pub items: Vec<FrozenInventoryItem>,
    pub generation: &'a PackGeneration,
    pub projectile_shapes: &'a BTreeMap<u32, Arc<bace_physics::CollisionShape>>,
}

impl VerifiedRegionAssets {
    pub fn prepare_surviving_equipment(
        &mut self,
        input: DeathEquipmentInput<'_>,
    ) -> Result<PreparedEquipmentPhysical, String> {
        let DeathEquipmentInput {
            ticket,
            snapshot,
            player,
            items,
            generation,
            projectile_shapes,
        } = input;
        let actor = ticket.actor;
        if snapshot.binding().actor != actor
            || player.player.entity.object_id != actor.0
            || snapshot.operation()
                != Some((
                    bace_simulation::PlayerSnapshotOperation::PlayerDeath(ticket.operation),
                    ticket.before_revision,
                ))
            || items.len() != snapshot.items().len()
        {
            return Err("death equipment snapshot mismatch".into());
        }
        let before = snapshot
            .enchantments()
            .ok_or("missing death player registry")?;
        if before.revision() != ticket.registry_before_revision
            || before.entries() != ticket.before_enchantments
        {
            return Err("stale death player registry".into());
        }
        let registry = bace_magic::EnchantmentRegistry::restore(
            before.capacity(),
            ticket.registry_after_revision,
            ticket.enchantments.clone(),
        )
        .map_err(|_| "invalid death equipment registry")?;
        let items = survivors(ticket, items)?;
        let source = &player.player.entity.state;
        let dat = self.prepare_avatar_dat(source)?;
        let mut shapes = BTreeMap::new();
        for item in &items {
            if matches!(
                item.placement,
                ItemPlacementV2::Contained {
                    equipped: 0x800000 | 0x400000,
                    ..
                }
            ) {
                let template = &item.entity.state;
                let shape = match projectile_shapes.get(&template.weenie_id) {
                    Some(shape) => shape.clone(),
                    None => self.prepare_world_item_shape(template)?,
                };
                shapes.insert(template.weenie_id, shape);
            }
        }
        let mut prepared = crate::player_assets::prepare_equipment_physical_view(
            crate::player_assets::EquipmentPhysicalViewInput {
                previous_style: snapshot.entry_motion().map(|m| m.style),
                actor,
                before_revision: ticket.before_revision,
                source,
                character: snapshot.character().progression(),
                registry: &registry,
                item_registries: snapshot
                    .item_enchantments()
                    .iter()
                    .map(|(id, r)| (*id, r))
                    .collect(),
                item_experience: snapshot.item_experience(),
                items: &items,
                dat: &dat,
                projectile_shapes: &shapes,
            },
        )?;
        prepared.server_magic = self
            .prepare_proc_magic(
                generation,
                &dat.spells,
                &prepared.magic_damage,
                &prepared.source.profile,
            )?
            .batch;
        Ok(prepared)
    }
}
