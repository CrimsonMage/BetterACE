//! World metadata follows exact durable placement. The region cache is a frozen
//! source cache, never a second mutable inventory or physical owner.
use super::*;
use bace_inventory::ItemPlace;
use bace_storage_codec::ItemPlacementV2;
impl GameRuntime {
    pub(super) fn register_inventory_world_sources(
        &mut self,
        lane: &mut InventoryLane,
    ) -> Result<bool, String> {
        let Some(pending) = lane.pending.as_mut() else {
            return Ok(true);
        };
        let Some(completion) = pending.completion.as_ref().filter(|c| c.committed) else {
            return Ok(true);
        };
        if pending.sources_registered {
            return Ok(true);
        }
        let Some(world) = self.world.as_mut() else {
            return Ok(false);
        };
        let mut rows = BTreeMap::new();
        for change in &completion.work.operation.ticket.proposal.changes {
            if change.after.place == ItemPlace::Removed {
                continue;
            }
            let row = completion
                .snapshots
                .iter()
                .find(|r| r.object_id == change.after.id.0)
                .ok_or("committed placement snapshot missing")?;
            let (saved, corpse) = crate::game_inventory::decode_inventory_item(&row.bytes, None)
                .map_err(|e| e.to_string())?;
            rows.insert(change.after.id.0, (saved, row.expected_version, corpse));
        }
        let mut acquired: Vec<_> = completion
            .work
            .operation
            .ticket
            .proposal
            .changes
            .iter()
            .filter(|c| c.after.place == ItemPlace::Removed)
            .map(|c| c.after.id)
            .collect();
        for (&id, (saved, version, corpse)) in &rows {
            let mut place = &saved.placement;
            let mut landblock = None;
            let mut owned = false;
            for _ in 0..1024 {
                match place {
                    ItemPlacementV2::World(p) => {
                        landblock = Some((p.obj_cell_id >> 16) as u16);
                        break;
                    }
                    ItemPlacementV2::Contained { container, .. } => {
                        if *container == pending.binding.actor.0
                            || self
                                .online_saves
                                .inventory_baseline(pending.binding.actor.0, *container)
                                .is_some()
                        {
                            owned = true;
                            break;
                        }
                        place = if let Some((parent, _, _)) = rows.get(container) {
                            &parent.placement
                        } else {
                            completion
                                .work
                                .external
                                .iter()
                                .find(|p| p.entity.object_id == *container)
                                .and_then(|p| p.placement.as_ref())
                                .ok_or("inventory world parent metadata missing")?
                        };
                    }
                    _ => return Err("removed world source retained".into()),
                }
            }
            if owned {
                acquired.push(EntityId(id));
                continue;
            }
            let block = landblock.ok_or("inventory world ancestry capacity")?;
            let source = crate::region_unload_saves::RegionItemSource {
                item: crate::game_inventory::FrozenInventoryItem {
                    corpse: corpse.clone().map(Box::new),
                    construction: saved.construction.clone(),
                    source_destination: saved.source_destination,
                    entity: saved.entity.clone(),
                    placement: Some(saved.placement.clone()),
                    persisted_version: *version,
                    enchantments: saved.enchantments.clone(),
                },
                corpse: corpse.clone(),
            };
            // Region metadata alone does not supply a model to visibility.
            // Only a world root has an independent simulation body.
            let ground = if matches!(saved.placement, ItemPlacementV2::World(_)) {
                let appearance = pending
                    .prepared
                    .as_ref()
                    .and_then(|p| p.appearance.as_ref())
                    .ok_or("ground appearance missing")?;
                let character = self
                    .character_assets
                    .as_ref()
                    .ok_or("ground character assets missing")?;
                let epoch = world
                    .regions
                    .source_epoch(block)
                    .ok_or("inactive drop region")?;
                let incarnation = if let Some(corpse) = corpse {
                    let previous = world
                        .regions
                        .corpse_source(EntityId(id))
                        .and_then(|root| root.corpse.as_ref())
                        .ok_or("missing accepted corpse source")?;
                    if previous.source != corpse.source || previous.operation != corpse.operation {
                        return Err("committed corpse identity mismatch".into());
                    }
                    self.visibility.service.corpse_incarnation(
                        EntityId(id),
                        corpse.operation.ok_or("missing corpse death operation")?,
                        epoch,
                    )?
                } else {
                    epoch
                };
                let model = crate::visibility_assets::prepare_visibility_object(
                    crate::visibility_assets::VisibilitySource {
                        entity: EntityId(id),
                        incarnation,
                        revision: u64::try_from((*version).max(1))
                            .map_err(|_| "ground revision")?,
                        source: &saved.entity.state,
                        equipment: vec![],
                        missile_combat: false,
                    },
                    &appearance.borrowed(character.char_gen()),
                )?;
                Some(model)
            } else {
                None
            };
            if world.regions.record_source(block, source).is_err() {
                return Ok(false);
            }
            if let Some(model) = ground {
                let registration = if completion
                    .work
                    .operation
                    .world_placement
                    .is_some_and(|p| p.item == EntityId(id))
                {
                    self.visibility.service.register_drop(
                        &model,
                        pending.binding.actor,
                        pending.key,
                    )
                } else {
                    model.register(&mut self.visibility.service, 0)
                };
                match registration {
                    Ok(()) => {}
                    Err(
                        crate::visibility_service::VisibilityServiceError::Busy
                        | crate::visibility_service::VisibilityServiceError::Capacity,
                    ) => return Ok(false),
                    Err(e) => return Err(format!("ground visibility: {e:?}")),
                }
            }
        }
        for change in &completion.work.operation.ticket.proposal.changes {
            if change
                .before
                .as_ref()
                .is_some_and(|b| b.place == ItemPlace::World)
                && change.after.place != ItemPlace::World
                && let Some(counters) = self
                    .visibility
                    .service
                    .retire_for_pickup(change.after.id, pending.key)
                    .map_err(|e| format!("ground pickup retirement: {e:?}"))?
                && matches!(change.after.place, ItemPlace::Contained { .. })
                && let Some(replica) = self
                    .players
                    .replication(pending.binding.actor)
                    .filter(|r| r.key == pending.key && r.binding == pending.binding)
            {
                replica
                    .item_properties
                    .entry(change.after.id)
                    .or_insert(counters);
            }
        }
        world.regions.forget_inventory_sources(&acquired)?;
        if let Some(view) = completion.work.operation.storage_fence
            && matches!(
                view.container.kind,
                bace_simulation::HouseContainerKind::Hook { .. }
            )
        {
            let hook = view.container.id;
            let root = world
                .regions
                .world_item_source(hook)
                .ok_or("missing committed hook")?;
            let children = world.regions.container_children(hook)?;
            let child = match children.as_slice() {
                [] => None,
                [child] => Some(&child.item.entity.state),
                _ => return Err("multiple committed items on one hook".into()),
            };
            let appearance = pending
                .prepared
                .as_ref()
                .and_then(|p| p.appearance.as_ref())
                .ok_or("missing hook appearance closure")?;
            let character = self
                .character_assets
                .as_ref()
                .ok_or("missing hook character assets")?;
            let description = crate::visibility_assets::hook_description(
                hook,
                &root.item.entity.state,
                child,
                &appearance.borrowed(character.char_gen()),
            )?;
            self.visibility.service.update_hook(description)?;
            self.apply_hook_visibility(view.container.house, true)?;
        }
        pending.sources_registered = true;
        Ok(true)
    }
}
