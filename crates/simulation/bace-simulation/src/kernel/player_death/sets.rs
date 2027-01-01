//! ACE 47edade3 Player_Death.cs:520–566, Player_Spells.cs:142–185,
//! WorldObject_Set.cs:149–182. Work only on the candidate registry after
//! the initial death purge, before deriving restored vital maxima.
use super::*;
use crate::kernel::equipment_effects::registries::tier;
use crate::{DeathInventoryTranscript, DeathSetEffect as Effect, PreparedItemExperience};
use bace_inventory::{InventoryProposal, ItemPlace};
use bace_magic::EnchantmentRegistry;

pub(super) fn lost_equipment(
    actor: EntityId,
    proposal: &InventoryProposal,
    transcript: Option<&DeathInventoryTranscript>,
) -> Result<Vec<EntityId>, E> {
    let equipped = |place| matches!(place, ItemPlace::Contained { container, equipped, .. } if container == actor && equipped != 0);
    let mut lost = proposal
        .changes
        .iter()
        .filter_map(|c| {
            let before = c.before.as_ref()?;
            (equipped(before.place) && !equipped(c.after.place)).then_some(before.id)
        })
        .collect::<Vec<_>>();
    if let Some(tx) = transcript {
        let order = tx
            .destroyed
            .iter()
            .map(|d| d.item)
            .chain(tx.drops.iter().map(|d| d.source))
            .collect::<Vec<_>>();
        if lost.iter().any(|id| !order.contains(id)) {
            return Err(E::Invalid);
        }
        lost.sort_by_key(|id| order.iter().position(|candidate| candidate == id));
    }
    Ok(lost)
}

impl Kernel {
    pub(super) fn apply_death_dequips(
        &self,
        actor: EntityId,
        lost: &[EntityId],
        registry: &mut EnchantmentRegistry,
    ) -> Result<Vec<(EntityId, Effect)>, E> {
        if lost.is_empty() {
            return Ok(vec![]);
        }
        let mut roster = Vec::new();
        for live in self.inventory.equipped_items(actor) {
            if let Some(member) = self.item_experience.items.get(&live.id)
                && member.set.is_some()
            {
                if member.actor != actor || member.item != live.id {
                    return Err(E::Stale);
                }
                roster.push(member);
            }
        }
        if roster.len() > 128 {
            return Err(E::Capacity);
        }
        roster.sort_by_key(|m| m.equipment_order);
        let mut events = Vec::new();
        for &id in lost {
            let source = self
                .combat
                .physical_refresh_source(actor)
                .and_then(|profile| profile.equipment.iter().find(|item| item.entity == id.0))
                .map(|item| item.weenie.as_ref());
            remove_worn_spells(registry, id, source, false)?;
            let Some(index) = roster.iter().position(|m| m.item == id) else {
                if registry
                    .entries()
                    .iter()
                    .any(|e| e.caster == id.0 && e.spec.set_id.unwrap_or(0) != 0)
                {
                    return Err(E::MissingAssets);
                }
                continue;
            };
            let changed = roster.remove(index);
            let set = changed.set.as_ref().ok_or(E::MissingAssets)?;
            let peers = roster
                .iter()
                .copied()
                .filter(|m| m.set.as_ref().is_some_and(|s| s.id == set.id))
                .collect::<Vec<_>>();
            if peers
                .windows(2)
                .any(|pair| pair[0].equipment_order == pair[1].equipment_order)
            {
                return Err(E::Stale);
            }
            let effects = dequip_set(actor, changed, &peers, registry, self.tick as f64 / 30.)?;
            if events.len() + effects.len() > 512 {
                return Err(E::Capacity);
            }
            events.extend(effects.into_iter().map(|effect| (id, effect)));
        }
        Ok(events)
    }
}

pub(super) fn dequip_set(
    actor: EntityId,
    changed: &PreparedItemExperience,
    peers: &[&PreparedItemExperience],
    registry: &mut EnchantmentRegistry,
    now: f64,
) -> Result<Vec<Effect>, E> {
    let set_id = changed.set.as_ref().ok_or(E::MissingAssets)?.id;
    let mut previous = peers.to_vec();
    previous.push(changed);
    let old = tier(&previous).map_err(|_| E::Invalid)?;
    let active = tier(peers).map_err(|_| E::Invalid)?;
    let mut events = Vec::new();
    // Spell ID alone is ambiguous. The caster of an obsolete set effect
    // may still be equipped, or another set may grant the same spell.
    for effect in &old {
        let spell = effect.entry.spell;
        if active.iter().any(|e| e.entry.spell == spell) {
            continue;
        }
        if let Some(row) = registry
            .entries()
            .iter()
            .find(|e| e.spell == spell && e.spec.set_id == Some(set_id))
        {
            let layer = row.spec.layer;
            registry.remove(&[(spell, layer)]).map_err(|_| E::Invalid)?;
            events.push(Effect::Remove { spell, layer });
        }
    }
    for effect in active {
        let caster = peers.last().ok_or(E::Invalid)?.item.0;
        if effect.target != actor || effect.entry.spec.set_id != Some(set_id) {
            return Err(E::MissingAssets);
        }
        let spell = effect.entry.spell;
        if let Some((index, row)) = registry
            .entries()
            .iter()
            .enumerate()
            .find(|(_, e)| e.spell == spell && e.spec.set_id == Some(set_id))
        {
            if row.caster != changed.item.0 {
                continue;
            }
            // Retained tier spell. Preserve the layer and elapsed time but
            // repair its owner so ACE-style login auditing cannot purge it.
            let mut entries = registry.entries().to_vec();
            entries[index].caster = caster;
            events.push(Effect::Update(entries[index].clone()));
            *registry = EnchantmentRegistry::restore(
                registry.capacity(),
                registry.revision().checked_add(1).ok_or(E::Capacity)?,
                entries,
            )
            .map_err(|_| E::Invalid)?;
        } else if !old.iter().any(|e| e.entry.spell == spell) {
            let mut entry = effect.entry;
            entry.caster = caster;
            let added = registry.add(entry, now, true).map_err(|_| E::Invalid)?;
            events.push(Effect::Update(added.entry));
        }
    }
    Ok(events)
}

/// ACE 47edade3 Creature_Equipment.cs:440–448 skips ProcSpell and calls
/// Creature_Magic.cs:140–165 once per known spell. The same item may also
/// have cast a timed effect that survived the death augmentation's PurgeBad.
pub(super) fn remove_worn_spells(
    registry: &mut EnchantmentRegistry,
    item: EntityId,
    source: Option<&bace_content::WeenieV1>,
    item_target: bool,
) -> Result<(), E> {
    let proc_spell = source
        .and_then(|s| s.properties.data_ids.iter().find(|p| p.id == 55))
        .map(|p| p.value);
    let removals = registry
        .entries()
        .iter()
        .filter(|row| {
            if row.caster != item.0
                || row.spell == 666
                || row.spec.set_id.unwrap_or(0) != 0
                || proc_spell == Some(row.spell)
            {
                return false;
            }
            // Spell.cs:337–353 routes old item-category auras to the player.
            let local = row.school == bace_magic::MagicSchool::Item
                && ![152, 154, 156, 158, 195, 695].contains(&row.spec.category);
            if local != item_target {
                return false;
            }
            match source {
                Some(s) => s
                    .properties
                    .spell_book
                    .iter()
                    .any(|known| u32::try_from(known.id) == Ok(row.spell)),
                // Legacy owners without a physical source can identify permanent
                // caster rows only. Never infer a timed activation from its caster.
                None => row.spec.duration == -1.,
            }
        })
        .map(|row| (row.spell, row.spec.layer))
        .collect::<Vec<_>>();
    if !removals.is_empty() {
        registry.remove(&removals).map_err(|_| E::Invalid)?;
    }
    Ok(())
}
