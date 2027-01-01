//! Freeze the accepted before-state and complete new placements as one operation.
use super::*;
use crate::game_inventory::{InventoryFreezeInput, freeze_generated_inventory, freeze_inventory};
use bace_content::Position;
use bace_storage_codec::{ItemPlacementV2, ItemSaveV5};
use std::collections::{BTreeMap, BTreeSet};
pub(crate) fn wearer_snapshot_operation(
    snapshot: &PlayerReadSnapshot,
    id: u64,
) -> Result<PlayerSnapshotOperation, String> {
    let (op, _) = snapshot.operation().ok_or("missing inventory capture")?;
    match op {
        PlayerSnapshotOperation::Inventory(operation)
        | PlayerSnapshotOperation::NpcHandIn { operation }
            if operation == id =>
        {
            Ok(op)
        }
        _ => Err("wearer capture identity".into()),
    }
}
/// Freeze one actor's captured rows. An exchange joins both actors' rows
/// under its original placement proposal and a single durable operation ID.
pub(crate) fn freeze_participant(
    work: &InventoryWork,
    snapshot: &PlayerReadSnapshot,
    unix: u64,
    online: &OnlinePlayerSaveService,
    positions: &BTreeMap<u32, Position>,
) -> Result<
    (
        Vec<crate::game_inventory::FrozenInventoryItem>,
        Vec<SaveSnapshot>,
    ),
    String,
> {
    let p = &work.operation;
    if snapshot.binding() != work.binding {
        return Err("inventory snapshot binding mismatch".into());
    }
    let (baseline, version, _) = online
        .baseline(work.binding.actor.0)
        .ok_or("inventory player baseline missing")?;
    let mut player = crate::player_saves::freeze_player_operation_baseline(
        baseline,
        snapshot,
        wearer_snapshot_operation(snapshot, p.ticket.operation)?,
        p.actor_revision,
        unix,
    )
    .map_err(|e| e.to_string())?;
    let mut items = online.operation_inventory_baselines(snapshot)?;
    for source in &work.external {
        if items
            .iter()
            .any(|i| i.entity.object_id == source.entity.object_id)
        {
            return Err("duplicate owned/external inventory baseline".into());
        }
        items.push(source.clone());
    }
    if let Some(fresh) = &work.fresh {
        if items
            .iter()
            .any(|i| i.entity.object_id == fresh.frozen.entity.object_id)
        {
            return Err("fresh split already has a baseline".into());
        }
        items.push(fresh.frozen.clone());
    }
    use bace_gameplay_api::InventoryRequest;
    match p.request {
        InventoryRequest::Merge { source, target, .. } => {
            crate::stack_factory::check_stack_bindings(&items, source, target)?
        }
        InventoryRequest::SplitToContainer { item, .. }
        | InventoryRequest::SplitToWorld { item, .. }
        | InventoryRequest::SplitToWield { item, .. } => {
            let fresh = work.fresh.as_ref().ok_or("split instance missing")?;
            crate::stack_factory::check_stack_bindings(&items, item, fresh.item.id)?;
        }
        _ => {}
    }
    for change in &p.ticket.proposal.changes {
        let source = items
            .iter_mut()
            .find(|i| i.entity.object_id == change.after.id.0)
            .ok_or("inventory participant baseline missing")?;
        // Owned rows already reflect the held simulation snapshot. External
        // rows are the accepted storage view. Do not replace either quantity
        // with the proposal's claim before comparing them. A fresh split has
        // a separately prepared template carrying its exact credited quantity.
        let units = source
            .entity
            .state
            .properties
            .ints
            .iter()
            .find(|property| property.id == 12)
            .map_or(1, |property| property.value);
        let expected = change.before.as_ref().unwrap_or(&change.after);
        if units <= 0 || u32::try_from(units) != Ok(expected.stack) {
            return Err("inventory stack baseline mismatch".into());
        }
        if let Some(before) = &change.before {
            // Only immutable registry and placement projections are overlaid.
            // Instance property mutations must already be present in this source.
            if source.entity.mutation_revision > before.revision
                || source.entity.state.weenie_id != before.template
            {
                return Err("inventory baseline fence mismatch".into());
            }
            source.entity.mutation_revision = before.revision;
            source.placement = Some(match before.place {
                bace_inventory::ItemPlace::World => ItemPlacementV2::World(
                    positions
                        .get(&before.id.0)
                        .ok_or("inventory accepted before pose missing")?
                        .clone(),
                ),
                bace_inventory::ItemPlace::Contained {
                    container,
                    slot,
                    equipped,
                } => ItemPlacementV2::Contained {
                    container: container.0,
                    slot,
                    pack_slot: before.pack_slot,
                    equipped,
                },
                bace_inventory::ItemPlace::Removed => {
                    return Err("inventory participant already removed".into());
                }
            });
            match before.structure {
                Some(n) => crate::game_inventory::set(
                    &mut source.entity.state.properties.ints,
                    92,
                    crate::game_inventory::stored_structure(n)
                        .map_err(|_| "inventory structure overflow")?,
                ),
                None => source.entity.state.properties.ints.retain(|p| p.id != 92),
            }
            if let Some(entries) = p.enchantments.get(&before.id) {
                source.enchantments = entries
                    .iter()
                    .map(crate::enchantment_saves::freeze_enchantment)
                    .collect::<Result<_, _>>()
                    .map_err(|e| e.to_string())?;
            } else if !source.enchantments.is_empty() {
                return Err("inventory held registry missing".into());
            }
        }
    }
    let placement_trigger = || -> Result<_, String> {
        use bace_emotes::ItemTrigger;
        use bace_gameplay_api::InventoryRequest;
        use bace_inventory::ItemPlace;
        let item = match p.request {
            InventoryRequest::Move { item, .. } | InventoryRequest::Drop { item } => item,
            _ => return Err("invalid item trigger request".into()),
        };
        let external = work.external.iter().any(|i| i.entity.object_id == item.0);
        let row = p
            .ticket
            .proposal
            .changes
            .iter()
            .find(|c| c.after.id == item)
            .ok_or("missing item trigger placement")?;
        let trigger = match (p.request, row.after.place) {
            (InventoryRequest::Drop { .. }, ItemPlace::World)
                if !external && p.world_placement.is_some_and(|pose| pose.item == item) =>
            {
                ItemTrigger::Drop
            }
            (
                InventoryRequest::Move { container, .. },
                ItemPlace::Contained {
                    container: to,
                    equipped: 0,
                    ..
                },
            ) if container == to && external => ItemTrigger::Pickup,
            (
                InventoryRequest::Move { container, .. },
                ItemPlace::Contained {
                    container: to,
                    equipped: 0,
                    ..
                },
            ) if container == to
                && (p.storage_fence.is_some()
                    || work
                        .external
                        .iter()
                        .any(|e| e.entity.object_id == container.0)) =>
            {
                ItemTrigger::Drop
            }
            _ => return Err("item trigger placement mismatch".into()),
        };

        Ok((item, trigger))
    };
    if let Some(speech) = &p.speech {
        let (item, trigger) = placement_trigger()?;
        let source = items
            .iter()
            .find(|i| i.entity.object_id == item.0)
            .ok_or("missing speech source")?;
        if p.item_quests.is_some()
            || p.equipment.is_some()
            || speech.item != item
            || speech.program.trigger != trigger
            || !speech.program.matches_source(&source.entity.state)
        {
            return Err("item speech placement or source mismatch".into());
        }
        let cast = match speech.program.continuation {
            Some(bace_emotes::ItemContinuation::Cast(id)) => Some(id),
            _ => None,
        };
        if cast.is_some() != speech.registry.is_some() {
            return Err("item spell result missing or unexpected".into());
        }
        if let Some((fence, change)) = &speech.registry {
            let [bace_simulation::MagicEvent::Enchantment { actor, entry }] =
                change.events.as_slice()
            else {
                return Err("invalid item spell event".into());
            };
            if *actor != change.actor
                || entry.caster != item.0
                || Some(entry.spell) != cast
                || entry.spec.duration <= 0.
                || !change.after.contains(entry)
                || change.before_revision.checked_add(1) != Some(change.after_revision)
            {
                return Err("invalid item spell change".into());
            }
            let frozen = |entries: &[bace_magic::EnchantmentEntry]| {
                entries
                    .iter()
                    .map(crate::enchantment_saves::freeze_enchantment)
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|e| e.to_string())
            };
            if change.actor != p.binding.actor
                || fence.before_revision != p.actor_revision
                || fence.before_revision.checked_add(1) != Some(fence.after_revision)
                || player.enchantments != frozen(&change.before)?
            {
                return Err("item spell registry mismatch".into());
            }
            player.enchantments = frozen(&change.after)?;
            player.player.entity.mutation_revision = fence.after_revision;
        }
    }
    if let Some((fence, changes)) = &p.item_quests {
        use bace_emotes::{ItemQuestAction, ItemQuestProgram};
        let mut actions = Vec::new();
        if p.equipment.is_some() {
            let mut transitions = p.equipment_triggers();
            for (id, script) in &p.item_scripts {
                if !transitions
                    .any(|transition| transition == (*id, script.template(), script.trigger()))
                    || items
                        .iter()
                        .find(|i| i.entity.object_id == id.0)
                        .and_then(|i| ItemQuestProgram::prepare(&i.entity.state, script.trigger()))
                        .as_ref()
                        != Some(script)
                {
                    return Err("equipment quest source or transition mismatch".into());
                }
                actions.extend_from_slice(script.actions());
            }
        } else {
            let (item, trigger) = placement_trigger()?;
            let [(id, script)] = p.item_scripts.as_slice() else {
                return Err("missing inventory quest program".into());
            };
            if *id != item
                || !items.iter().any(|i| {
                    i.entity.object_id == item.0 && script.matches_source(&i.entity.state, trigger)
                })
            {
                return Err("inventory quest source mismatch".into());
            }

            actions.extend_from_slice(script.actions());
        }
        if actions.len() != changes.len()
            || actions.iter().zip(changes).any(|(action, change)| {
                bace_quests::quest_key(action.name()).as_ref() != Ok(&change.name)
                    || matches!(action, ItemQuestAction::Erase(_)) != change.after.is_none()
            })
        {
            return Err("item quest script mismatch".into());
        }
        for (index, change) in changes.iter().enumerate() {
            // A single character revision owns the entire placement. Only
            // the last edit publishes that revision.
            let mut aggregate = *fence;
            if index + 1 < changes.len() {
                aggregate.after_revision = aggregate.before_revision;
            }
            player = crate::npc_persistence::freeze_player_effect(
                &player,
                &bace_simulation::NpcEffect::Quest {
                    actor: work.binding.actor,
                    aggregate: Some(aggregate),
                    change: change.clone(),
                },
            )
            .map_err(|e| e.to_string())?;
        }
    }
    if let Some(patch) = &p.equipment {
        let vitals = p
            .equipment_vitals
            .as_ref()
            .ok_or("equipment physical companion missing")?;
        if vitals.after_revision
            != p.actor_revision
                .checked_add(1)
                .ok_or("equipment revision overflow")?
        {
            return Err("equipment actor revision".into());
        }
        crate::equipment_effects::overlay_equipment_player_registry(&mut player, patch)
            .map_err(|e| e.to_string())?;
        player.player.entity.mutation_revision = vitals.after_revision;
        if let Some(health) = vitals.gear_health {
            player
                .player
                .entity
                .state
                .properties
                .ints
                .retain(|p| p.id != 379);
            if health != 0 {
                player
                    .player
                    .entity
                    .state
                    .properties
                    .ints
                    .push(bace_content::Property {
                        id: 379,
                        value: i32::try_from(health).map_err(|_| "equipment health overflow")?,
                    });
            }
        }
        for (index, key) in [1u16, 3, 5].into_iter().enumerate() {
            let vital = player
                .player
                .entity
                .state
                .properties
                .secondary_attributes
                .iter_mut()
                .find(|p| p.id == u32::from(key))
                .ok_or("equipment saved vital missing")?;
            if vital.value.current_level != vitals.before[index] {
                return Err("equipment vital before-image".into());
            }
            vital.value.current_level = vitals.after[index];
        }
    }
    if player.player.entity.mutation_revision == baseline.player.entity.mutation_revision {
        // Capturing a valuable item move can age recovery clocks without a
        // player mutation. The item transaction must not rewrite that player
        // row at the same revision: DirtySaves requires a strictly newer
        // revision for every changed committed aggregate.
        crate::player_saves::validate_final_revision(baseline, &mut player)
            .map_err(|e| e.to_string())?;
        player.physical_recovery = baseline.physical_recovery;
        player.combat_recovery = baseline.combat_recovery;
    }
    let mut extra = online.operation_inventory_changes(snapshot)?;
    extra.retain(|row| {
        !p.ticket
            .proposal
            .changes
            .iter()
            .any(|c| c.after.id.0 == row.object_id)
    });
    if player != *baseline {
        extra.push(SaveSnapshot {
            object_id: work.binding.actor.0,
            mutation_revision: player.player.entity.mutation_revision,
            expected_version: version,
            bytes: player.encode().map_err(|e| e.to_string())?,
        });
    }
    Ok((items, extra))
}

pub(super) fn freeze(
    work: &InventoryWork,
    snapshot: &PlayerReadSnapshot,
    unix: u64,
    online: &OnlinePlayerSaveService,
) -> Result<PendingPlacementSave, String> {
    let p = &work.operation;
    let lease = online
        .baseline(work.binding.actor.0)
        .ok_or("inventory player baseline missing")?
        .2;
    let positions: BTreeMap<_, _> = p
        .positions
        .iter()
        .map(|(id, p)| {
            (
                id.0,
                Position {
                    obj_cell_id: p.cell,
                    position_x: p.origin[0],
                    position_y: p.origin[1],
                    position_z: p.origin[2],
                    rotation_w: p.rotation[3],
                    rotation_x: p.rotation[0],
                    rotation_y: p.rotation[1],
                    rotation_z: p.rotation[2],
                },
            )
        })
        .collect();
    let (items, extra) = freeze_participant(work, snapshot, unix, online, &positions)?;
    let operation_id = format!(
        "inventory:{}:{}:{}",
        work.world_epoch, work.binding.actor.0, p.ticket.operation
    );
    let transient: BTreeSet<_> = p.transient.iter().map(|id| id.0).collect();
    let mut creature_roots: Vec<_> = items
        .iter()
        .filter(|item| {
            transient.contains(&item.entity.object_id)
                && item.construction.is_some()
                && matches!(item.entity.state.weenie_type, 10 | 15)
        })
        .map(|item| item.entity.object_id)
        .collect();
    creature_roots.sort_unstable();
    creature_roots.dedup();
    let input = InventoryFreezeInput {
        operation_id: &operation_id,
        proposal: &p.ticket.proposal,
        items: &items,
        other_snapshots: &extra,
        leases: &[lease],
        storage_views: &work.storage_views,
        admitted_positions: &positions,
    };
    let equipped;
    let input = if let Some(patch) = &p.equipment {
        if !p.transient.is_empty()
            && !matches!(p.request,
            bace_gameplay_api::InventoryRequest::Equip { item, .. }
                if p.transient.as_slice() == [item] && p.ticket.proposal.changes.iter().any(|c|
                    c.after.id == item && c.before.as_ref().is_some_and(|b| b.place == bace_inventory::ItemPlace::World)
                    && matches!(c.after.place, bace_inventory::ItemPlace::Contained {container, equipped, ..} if container == p.binding.actor && equipped != 0)))
        {
            return Err("invalid transient equipment source".into());
        }
        equipped = crate::equipment_effects::equipment_freeze_items(&input, patch)
            .map_err(|e| e.to_string())?;
        InventoryFreezeInput {
            items: &equipped,
            ..input
        }
    } else {
        input
    };
    let mut operation = if p.transient.is_empty() {
        bace_persistence::WorldPlacementOperation {
            world_epoch: work.world_epoch,
            inventory: freeze_inventory(input).map_err(|e| e.to_string())?,
        }
    } else {
        freeze_generated_inventory(
            input,
            &p.transient.iter().map(|id| id.0).collect::<Vec<_>>(),
            work.world_epoch,
        )
        .map_err(|e| e.to_string())?
    };
    super::corpse::freeze(
        &mut operation.inventory,
        &items,
        &p.corpse_decay,
        snapshot.tick(),
        unix,
    )?;
    let size = operation
        .inventory
        .snapshots
        .iter()
        .try_fold(0usize, |sum, row| sum.checked_add(row.bytes.len()))
        .ok_or("inventory frozen bytes overflow")?;
    if size > 64 * 1024 * 1024 {
        return Err("inventory frozen byte capacity".into());
    }
    // New stack rows are full ItemSaveV5 factory instances with an explicit final
    // placement. An absent creation description can never count as a successful split.
    if let Some(fresh) = &work.fresh {
        let row = operation
            .inventory
            .snapshots
            .iter()
            .find(|s| s.object_id == fresh.item.id.0)
            .ok_or("fresh split row missing")?;
        let saved = ItemSaveV5::decode(&row.bytes).map_err(|e| e.to_string())?;
        if matches!(saved.placement, ItemPlacementV2::Removed)
            || saved.entity.state.weenie_id != fresh.item.template
        {
            return Err("fresh split incomplete state".into());
        }
    }
    // A first durable Creature/Cow graph cannot enter the ordinary world
    // placement lane: that lane intentionally rejects fresh construction.
    if creature_roots.is_empty() {
        PendingPlacementSave::new_world(operation).map_err(|e| e.to_string())
    } else {
        PendingPlacementSave::new_constructed(
            bace_persistence::ConstructedCreaturePromotionOperation {
                world_epoch: operation.world_epoch,
                inventory: operation.inventory,
                creature_roots,
            },
        )
        .map_err(|e| e.to_string())
    }
}
