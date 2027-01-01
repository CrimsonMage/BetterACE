//! Replay only the private set deltas. Their final rows and surviving
//! casters must agree with the single player/inventory save operation.
use super::*;
use bace_inventory::ItemPlace;
use bace_simulation::DeathSetEffect;
use bace_storage_codec::ItemPlacementV2;

pub(super) fn validate(
    ticket: &PlayerDeathTicket,
    items: &[FrozenInventoryItem],
) -> Result<(), String> {
    let equipped = |place| matches!(place, ItemPlace::Contained { container, equipped, .. } if container == ticket.actor && equipped != 0);
    let lost = ticket
        .inventory
        .proposal
        .changes
        .iter()
        .filter_map(|change| {
            let before = change.before.as_ref()?;
            (equipped(before.place) && !equipped(change.after.place)).then_some(before.id.0)
        })
        .collect::<std::collections::BTreeSet<_>>();
    if lost.is_empty() && ticket.set_effects.is_empty() {
        return Ok(());
    }
    let mut equipped_sets = BTreeMap::new();
    for item in items {
        if matches!(item.placement, Some(ItemPlacementV2::Contained {container,equipped,..}) if container==ticket.actor.0 && equipped!=0)
            && let Some(set) = item
                .entity
                .state
                .properties
                .ints
                .iter()
                .find(|p| p.id == 265 && p.value > 0)
        {
            equipped_sets.insert(item.entity.object_id, set.value as u32);
        }
    }
    let key = |e: &bace_magic::EnchantmentEntry| (e.spell, e.spec.layer);
    let is_set = |e: &&bace_magic::EnchantmentEntry| {
        e.spec.set_id.unwrap_or(0) != 0 && e.spec.duration == -1.
    };
    let mut entries = ticket
        .before_enchantments
        .iter()
        .filter(is_set)
        .map(|e| (key(e), e))
        .collect::<BTreeMap<_, _>>();
    for (item, event) in &ticket.set_effects {
        let Some(&set) = equipped_sets
            .get(&item.0)
            .filter(|_| lost.contains(&item.0))
        else {
            return Err("death set dequip source mismatch".into());
        };
        match event {
            DeathSetEffect::Remove { spell, layer } => {
                if entries
                    .remove(&(*spell, *layer))
                    .is_none_or(|e| e.spec.set_id != Some(set))
                {
                    return Err("death set dispel mismatch".into());
                }
            }
            DeathSetEffect::Update(e) => {
                if !is_set(&e)
                    || e.spec.set_id != Some(set)
                    || equipped_sets.get(&e.caster) != Some(&set)
                    || !e.metadata.has_spell_set_id
                    || e.metadata.spell_set_id as u32 != set
                {
                    return Err("death set update mismatch".into());
                }
                entries.insert(key(e), e);
            }
        }
    }
    let after = ticket
        .enchantments
        .iter()
        .filter(is_set)
        .map(|e| (key(e), e))
        .collect::<BTreeMap<_, _>>();
    if entries != after || after.values().any(|e| lost.contains(&e.caster)) {
        return Err("death set registry mismatch".into());
    }
    Ok(())
}
