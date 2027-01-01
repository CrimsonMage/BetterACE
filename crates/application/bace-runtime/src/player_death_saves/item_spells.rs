//! Save only the exact dequip edits reserved by simulation. The item registry
//! and IsAffecting live in the same durable item as the changed placement.
use super::*;
use crate::enchantment_saves::freeze_enchantment;
use bace_inventory::ItemPlace;
use bace_storage_codec::ItemPlacementV2;
use std::borrow::Cow;
use std::collections::BTreeSet;

pub(super) fn overlay<'a>(
    ticket: &PlayerDeathTicket,
    items: &'a [FrozenInventoryItem],
) -> Result<Cow<'a, [FrozenInventoryItem]>, String> {
    let equipped = |place| matches!(place, ItemPlace::Contained { container, equipped, .. } if container == ticket.actor && equipped != 0);
    let mut lost = ticket
        .inventory
        .proposal
        .changes
        .iter()
        .filter_map(|change| {
            let before = change.before.as_ref()?;
            (equipped(before.place) && !equipped(change.after.place)).then_some(before.id.0)
        })
        .collect::<BTreeSet<_>>();
    let mut patches = BTreeMap::new();
    for patch in &ticket.item_registries {
        if !lost.contains(&patch.actor.0) || patches.insert(patch.actor.0, patch).is_some() {
            return Err("death item spell owner mismatch".into());
        }
    }
    let mut after = Cow::Borrowed(items);
    for (index, item) in items.iter().enumerate() {
        let id = item.entity.object_id;
        if !lost.remove(&id) {
            continue;
        }
        if !matches!(item.placement, Some(ItemPlacementV2::Contained{container,equipped,..}) if container==ticket.actor.0 && equipped!=0)
        {
            return Err("death spell source not equipped".into());
        }
        let properties = &item.entity.state.properties;
        let proc = properties
            .data_ids
            .iter()
            .find(|p| p.id == 55)
            .map(|p| p.value);
        // Frozen rows have no school. The target registry already identifies
        // this as item-local. Still exclude player-only legacy item auras.
        let expected = item
            .enchantments
            .iter()
            .filter(|e| {
                e.caster_object_id != id
                    || e.spell_id == 666
                    || e.spell_set_id != 0
                    || proc == Some(e.spell_id as u32)
                    || [152, 154, 156, 158, 195, 695].contains(&e.spell_category)
                    || !properties.spell_book.iter().any(|p| p.id == e.spell_id)
            })
            .cloned()
            .collect::<Vec<_>>();
        if expected.len() != item.enchantments.len() {
            let patch = patches.remove(&id).ok_or("missing death item spell edit")?;
            let frozen = |entries: &[bace_magic::EnchantmentEntry]| {
                entries
                    .iter()
                    .map(freeze_enchantment)
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|e| e.to_string())
            };
            if patch.before_revision.checked_add(1) != Some(patch.after_revision)
                || !patch.events.is_empty()
                || frozen(&patch.before)? != item.enchantments
                || frozen(&patch.after)? != expected
            {
                return Err("stale death item spell edit".into());
            }
            after.to_mut()[index].enchantments = expected;
        }
        // ACE 47edade3 WorldObject_Magic.cs:2198–2201, OnSpellsDeactivated.
        // BetterACE stores false IsAffecting by omitting the property.
        if properties.bools.iter().any(|p| p.id == 56) {
            after.to_mut()[index]
                .entity
                .state
                .properties
                .bools
                .retain(|p| p.id != 56);
        }
    }
    if !lost.is_empty() || !patches.is_empty() {
        return Err("unmatched death item spell edits".into());
    }
    Ok(after)
}
