//! A cold profile must describe exactly the held equipment and the active
//! effects it removes. Never let omitted rows quietly preserve the old buff.
use super::*;

impl Kernel {
    pub(super) fn validate_dequip_sources(
        &self,
        input: &PreparedEquipmentEffectInputs,
        view: &InventoryOperation,
    ) -> Result<(), E> {
        let actor = input.actor;
        let health = &self
            .vital_inputs
            .get(&actor)
            .ok_or(E::InvalidState)?
            .equipped_health;
        let source = self.combat.physical_refresh_source(actor);
        for row in &input.items {
            if !health.contains(&(row.item, row.gear_health.unwrap_or(0))) {
                return Err(E::StaleSnapshot);
            }
            let lost = view
                .ticket
                .proposal
                .changes
                .iter()
                .any(|c| c.after.id == row.item && worn(c.after.place, actor).is_none());
            if !lost {
                continue;
            }
            let item = self.inventory.item(row.item).ok_or(E::MissingItem)?;
            let src = source.and_then(|s| s.equipment.iter().find(|i| i.entity == row.item.0));
            if source.is_some()
                && src.is_none_or(|s| {
                    s.weenie.weenie_id != item.template
                        || Some(s.location) != worn(item.place, actor)
                })
            {
                return Err(E::InvalidEquip);
            }
            let known = |spell: u32| {
                src.is_some_and(|s| {
                    s.weenie
                        .properties
                        .spell_book
                        .iter()
                        .any(|p| u32::try_from(p.id) == Ok(spell))
                        && !s
                            .weenie
                            .properties
                            .data_ids
                            .iter()
                            .any(|p| p.id == 55 && p.value == spell)
                })
            };
            if src.is_some() && row.removals.iter().any(|e| !known(e.entry.spell)) {
                return Err(E::StaleSnapshot);
            }
            // Creature_Magic.cs:154, Spell.HasItemCategory. Timed activations
            // outside the worn spellbook and unrelated casters must survive.
            for target in [actor, row.item] {
                let registry = self.magic.registry(target).ok_or(E::InvalidState)?;
                for entry in registry.entries().iter().filter(|e| {
                    e.caster == row.item.0
                        && e.spec.set_id.unwrap_or(0) == 0
                        && (known(e.spell) || src.is_none() && e.spec.duration == -1.)
                }) {
                    let local = entry.school == bace_magic::MagicSchool::Item
                        && ![152, 154, 156, 158, 195, 695].contains(&entry.spec.category);
                    if local == (target == row.item)
                        && !row
                            .removals
                            .iter()
                            .any(|e| e.target == target && e.entry.spell == entry.spell)
                    {
                        return Err(E::StaleSnapshot);
                    }
                }
            }
        }
        Ok(())
    }
}

/// Stamps alone cannot authorize old cached weapons, shields, or proc owners.
pub(super) fn matches_retained_items(p: &PreparedEquipmentPhysical) -> bool {
    let physical = &p.source.profile;
    let magic = &p.magic_damage;
    let present = |id| p.source.equipment.iter().any(|e| e.entity == id);
    let current = |id, rev| {
        p.source
            .equipment
            .iter()
            .any(|e| (e.entity, e.revision) == (id, rev))
    };
    physical.shield.is_some() == p.skills.shield.is_some()
        && (physical.shield.is_none() || p.source.equipment.iter().any(|e| e.location == 0x200000))
        && [
            &physical.main,
            &physical.offhand,
            &physical.launcher,
            &physical.ammunition,
            &physical.gloves,
            &physical.boots,
        ]
        .into_iter()
        .flatten()
        .all(|w| current(w.entity, w.revision))
        && magic.proc_items.len() == p.source.equipment.len()
        && p.source
            .equipment
            .iter()
            .all(|e| magic.proc_items.iter().any(|i| i.item == e.entity))
        && magic
            .mana_conversion_weapon
            .as_ref()
            .is_none_or(|w| present(w.entity))
        && magic
            .wand
            .as_ref()
            .is_none_or(|w| current(w.entity, w.revision))
        && magic.cloak.as_ref().is_none_or(|c| present(c.item))
        && magic.sigils.iter().all(|s| present(s.item))
}
