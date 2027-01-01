//! Cross-check the exact item mutations before consuming any live counters.
use super::*;
use bace_inventory::{ItemChange, ItemPlace};
use bace_simulation::{DeathInventoryTranscript, PlayerDeathTicket};
use bace_storage_codec::ItemPlacementV2;

/// ACE inventory removal closes the slots above it. A later split source
/// remains in its original lane, but may move down by one or more slots.
pub(super) fn retained_stack(change: &ItemChange) -> bool {
    let Some(before) = &change.before else {
        return false;
    };
    before.pack_slot == change.after.pack_slot
        && matches!(
            (before.place, change.after.place),
            (ItemPlace::Contained { container, slot, equipped },
             ItemPlace::Contained { container: new_parent, slot: new_slot, equipped: new_mask })
            if container == new_parent && equipped == new_mask
                && (slot == new_slot || equipped == 0 && new_slot < slot)
        )
}

pub(super) fn lost_equipment(
    ticket: &PlayerDeathTicket,
    transcript: &DeathInventoryTranscript,
    committed: &[bace_persistence::SaveSnapshot],
) -> Result<Vec<EntityId>, String> {
    let changes = &ticket.inventory.proposal.changes;
    let mut lost = Vec::new();
    if ticket.corpse.0 == 0
        || ticket.olthoi.is_some()
        || ticket.no_corpse.is_some()
        || !ticket.corpse_items.iter().copied().eq(transcript
            .coin_drops
            .iter()
            .copied()
            .chain(transcript.drops.iter().map(|d| d.dropped)))
    {
        return Err("death inventory corpse order mismatch".into());
    }
    for destroyed in &transcript.destroyed {
        let change = changes
            .iter()
            .find(|change| change.after.id == destroyed.item)
            .ok_or("death destroy change absent")?;
        let row = committed
            .iter()
            .find(|row| row.object_id == destroyed.item.0)
            .ok_or("death destroy durable row absent")?;
        let location = destroyed_location(ticket.actor, change, row)?;
        if location != 0 {
            lost.push(destroyed.item);
        }
    }
    for drop in &transcript.drops {
        if matches!(
            drop.origin,
            DeathDropOrigin::Wield | DeathDropOrigin::SlipperyWield
        ) {
            equipped_corpse::exact_selected_equipped(
                ticket.actor,
                ticket.corpse,
                *drop,
                changes,
                committed,
            )?
            .ok_or("death dequip receipt mismatch")?;
            lost.push(drop.source);
        }
    }
    Ok(lost)
}

fn destroyed_location(
    actor: EntityId,
    change: &ItemChange,
    row: &bace_persistence::SaveSnapshot,
) -> Result<u32, String> {
    let before = change.before.as_ref().ok_or("death destroy prior absent")?;
    let ItemPlace::Contained {
        container,
        equipped,
        ..
    } = before.place
    else {
        return Err("death destroy prior owner absent".into());
    };
    let saved = ItemSaveV5::decode(&row.bytes).map_err(|e| e.to_string())?;
    if equipped != 0 && container != actor
        || before.id != change.after.id
        || before.template != change.after.template
        || before.revision.checked_add(1) != Some(change.after.revision)
        || change.after.stack != 0
        || change.after.place != ItemPlace::Removed
        || row.expected_version <= 0
        || row.object_id != before.id.0
        || row.mutation_revision != change.after.revision
        || saved.entity.object_id != before.id.0
        || saved.entity.state.weenie_id != before.template
        || saved.entity.mutation_revision != change.after.revision
        || saved.placement != ItemPlacementV2::Removed
        || !saved
            .entity
            .state
            .properties
            .ints
            .iter()
            .any(|p| p.id == 33 && p.value == -2)
        || saved
            .entity
            .state
            .properties
            .ints
            .iter()
            .any(|v| v.id == 12 && v.value != 0)
    {
        return Err("death destroyed item receipt mismatch".into());
    }
    Ok(equipped)
}

#[expect(
    clippy::too_many_arguments,
    reason = "ordered private set deltas and observer indices share a dequip transcript"
)]
pub(super) fn append_dequip<'a>(
    ticket: &PlayerDeathTicket,
    item: EntityId,
    location: u32,
    burden: u64,
    update: Option<&'a crate::inventory_equipment_output::EquipmentVisibilityUpdate>,
    set_messages: &'a [(EntityId, sets::SetMessage)],
    steps: &mut Vec<P<'a>>,
    public: &mut Vec<usize>,
) -> Result<(), String> {
    let update = update.ok_or("death dequip model absent")?;
    let (messages, broadcasts) = equipped_corpse::source_steps(
        ticket.actor,
        item,
        location,
        &update.model,
        super::burden(burden)?,
    );
    public.extend(broadcasts.into_iter().map(|index| steps.len() + index));
    for message in messages {
        if matches!(message, P::Delete(_)) {
            sets::append(steps, item, set_messages);
        }
        steps.push(message);
    }
    // Remove only icons that survive the initial death purge, including
    // beneficial timed spells retained by the death augmentation.
    for entry in ticket.before_enchantments.iter().filter(|entry| {
        entry.spec.set_id.unwrap_or(0) == 0
            && entry.caster == item.0
            && bace_interactions::keep_death_enchantment(
                entry.spec.duration,
                entry.spell,
                entry.spec.beneficial,
                ticket.kind,
                ticket.purge_bad,
            )
            && entry.spell != 666
            && !ticket
                .enchantments
                .iter()
                .any(|e| (e.spell, e.spec.layer) == (entry.spell, entry.spec.layer))
    }) {
        steps.push(P::Magic(bace_wire::MagicEvent::Remove {
            spell: u16::try_from(entry.spell).map_err(|_| "death removed spell overflow")?,
            layer: entry.spec.layer,
        }));
    }
    Ok(())
}
