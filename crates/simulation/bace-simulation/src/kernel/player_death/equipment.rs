//! ACE 47edade3 Player_Death.cs:520–566, Creature_Equipment.cs:378–406
//! remove worn items and their cached ratings. BetterACE preflights the
//! surviving combat profiles before the checkpoint and installs them with
//! the selected inventory after the exact receipt.
use super::*;
use crate::{PlayerDeathTicket, PreparedEquipmentPhysical};
use bace_inventory::ItemPlace;
use std::collections::BTreeMap;

impl Kernel {
    pub(super) fn death_gear_health(
        &self,
        actor: EntityId,
        worn: &[(EntityId, u32)],
        lost: &[EntityId],
        after: u32,
    ) -> Result<Option<u32>, E> {
        if !worn
            .iter()
            .any(|(item, value)| *value != 0 && lost.contains(item))
        {
            return Ok(None);
        }
        self.death_health_change(actor, after)?;
        Ok(Some(after))
    }

    fn death_health_change(
        &self,
        actor: EntityId,
        value: u32,
    ) -> Result<bace_entity::PropertyChange, E> {
        let value = i32::try_from(value).map_err(|_| E::Invalid)?;
        self.world
            .properties(actor)
            .ok_or(E::MissingAssets)?
            .propose(
                bace_entity::PropertyFamily::Int,
                379,
                (value > 0).then_some(bace_entity::PropertyValue::Int(value)),
            )
            .map_err(|_| E::Capacity)
    }

    pub(super) fn prepare_death_equipment(
        &mut self,
        operation: u64,
        prepared: Box<PreparedEquipmentPhysical>,
    ) -> Result<(), (E, Box<PreparedEquipmentPhysical>)> {
        let actor = prepared.actor;
        let values = match self.validate_death_equipment(operation, &prepared) {
            Ok(values) => values,
            Err(error) => return Err((error, prepared)),
        };
        // Only immutable spell definitions enter the common cache before
        // commit. No player profile, skill, property or inventory changes here.
        if self
            .magic
            .register_instant_batch(prepared.server_magic.clone())
            .is_err()
        {
            return Err((E::Capacity, prepared));
        }
        self.player_deaths
            .pending
            .get_mut(&actor)
            .expect("validated death")
            .equipment = Some((prepared, values));
        Ok(())
    }

    fn validate_death_equipment(
        &self,
        operation: u64,
        prepared: &PreparedEquipmentPhysical,
    ) -> Result<Vec<bace_character::SkillValues>, E> {
        let actor = prepared.actor;
        let pending = self.player_deaths.pending.get(&actor).ok_or(E::Stale)?;
        let ticket = pending.ticket.as_ref().ok_or(E::Stale)?;
        if !pending.submitted
            || pending.committed
            || pending.equipment.is_some()
            || operation != ticket.operation
            || !ticket.changes_equipment()
            || prepared.before_revision != ticket.before_revision
            || !prepared.item_scripts.is_empty()
            || prepared.item_motion.is_some()
        {
            return Err(E::Stale);
        }
        let registry = self.magic.registry(actor).ok_or(E::MissingAssets)?;
        if registry.revision() != ticket.registry_before_revision
            || registry.entries() != ticket.before_enchantments
        {
            return Err(E::Stale);
        }
        let registry = bace_magic::EnchantmentRegistry::restore(
            registry.capacity(),
            ticket.registry_after_revision,
            ticket.enchantments.clone(),
        )
        .map_err(|_| E::Invalid)?;
        let character = self.characters.get(actor).ok_or(E::Stale)?;
        if character.revision() != ticket.before_revision {
            return Err(E::Stale);
        }
        let values = super::super::skill_refresh::project_skills(
            character,
            &prepared.skills,
            Some(&registry),
        )
        .map_err(|_| E::Invalid)?;
        self.validate_death_stamps(ticket, prepared)?;
        let gear = prepared
            .vital_inputs
            .equipped_health
            .iter()
            .try_fold(0u32, |n, (_, value)| n.checked_add(*value))
            .ok_or(E::Invalid)?;
        if ticket.gear_health.is_some_and(|v| v != gear)
            || self.death_vital_maxima(actor, &registry, prepared.vital_inputs.formulas, gear)?
                != ticket.post_death_maxima
        {
            return Err(E::Invalid);
        }
        self.world
            .validate_death_motions(actor, &prepared.death_motions)
            .map_err(|_| E::MissingAssets)?;
        self.world
            .validate_replacement_locomotion_styles(actor, &prepared.locomotion_styles)
            .map_err(|_| E::MissingAssets)?;
        self.combat
            .validate_equipment_replacement(prepared)
            .map_err(|_| E::Invalid)?;
        self.magic
            .validate_equipment_profile(
                actor,
                &prepared.magic_damage,
                &values,
                prepared.skills.shield.is_some(),
            )
            .map_err(|_| E::Invalid)?;
        let mut required =
            bace_magic::required_proc_spells(&prepared.magic_damage, &prepared.source.profile)
                .map_err(|_| E::Invalid)?;
        required.extend(bace_combat::physical::physical_dirty_spell_dependencies(
            &prepared.source.profile,
        ));
        required.sort_unstable();
        required.dedup();
        let mut supplied = prepared
            .server_magic
            .definitions
            .iter()
            .map(|d| d.spell.spell.id)
            .collect::<Vec<_>>();
        supplied.sort_unstable();
        if required != supplied || required.len() > 32 {
            return Err(E::MissingAssets);
        }
        Ok(values)
    }

    fn validate_death_stamps(
        &self,
        ticket: &PlayerDeathTicket,
        prepared: &PreparedEquipmentPhysical,
    ) -> Result<(), E> {
        let mut expected = BTreeMap::new();
        for current in self.inventory.equipped_items(ticket.actor) {
            let item = match ticket
                .inventory
                .proposal
                .changes
                .iter()
                .find(|c| c.after.id == current.id)
            {
                Some(change) if change.before.as_ref() != Some(current) => return Err(E::Stale),
                Some(change) => &change.after,
                None => current,
            };
            if let ItemPlace::Contained {
                container,
                equipped,
                ..
            } = item.place
                && container == ticket.actor
                && equipped != 0
            {
                expected.insert(item.id.0, (item.revision, equipped, item.template));
            }
        }
        let source = &prepared.source;
        if expected.len() != source.equipment.len()
            || expected.len() != source.profile.equipment.len()
            || expected.len() != prepared.vital_inputs.equipped_health.len()
        {
            return Err(E::Stale);
        }
        for (item, stamp) in expected {
            let row = source
                .equipment
                .iter()
                .find(|e| e.entity == item)
                .ok_or(E::Stale)?;
            let gear = row
                .weenie
                .properties
                .ints
                .iter()
                .find(|p| p.id == 379)
                .map_or(0, |p| p.value.max(0) as u32);
            if (row.revision, row.location, row.weenie.weenie_id) != stamp
                || !source
                    .profile
                    .equipment
                    .iter()
                    .any(|e| (e.entity, e.revision, e.location) == (item, stamp.0, stamp.1))
                || !prepared
                    .vital_inputs
                    .equipped_health
                    .contains(&(EntityId(item), gear))
            {
                return Err(E::Stale);
            }
        }
        Ok(())
    }

    pub(super) fn check_death_equipment_owner(
        &self,
        ticket: &PlayerDeathTicket,
        has_profile: bool,
    ) -> Result<(), E> {
        self.magic
            .validate_equipment_registries(&ticket.item_registries)
            .map_err(|_| E::Stale)?;
        if ticket.changes_equipment()
            && self.combat.physical_profile(ticket.actor).is_some()
            && !has_profile
        {
            return Err(E::MissingAssets);
        }
        if let Some(health) = ticket.gear_health {
            self.death_health_change(ticket.actor, health)?;
        }
        Ok(())
    }

    pub(super) fn adopt_death_equipment(&mut self, ticket: &PlayerDeathTicket) {
        let actor = ticket.actor;
        if let Some(health) = ticket.gear_health {
            let change = self
                .death_health_change(actor, health)
                .expect("preflighted death gear health");
            self.world
                .properties_mut(actor)
                .expect("reserved player")
                .adopt(change)
                .expect("preflighted gear property");
        }
        let Some((prepared, values)) = self
            .player_deaths
            .pending
            .get_mut(&actor)
            .expect("pending death")
            .equipment
            .take()
        else {
            return;
        };
        self.world
            .replace_locomotion_styles(actor, prepared.locomotion_styles.clone())
            .expect("validated death styles");
        self.world
            .register_death_motions(actor, prepared.death_motions.clone())
            .expect("validated death motion");
        self.combat.adopt_equipment_replacement(
            &prepared,
            &values,
            ticket.after_revision,
            ticket.registry_after_revision,
        );
        self.magic.adopt_equipment_profile(
            actor,
            prepared.magic_damage,
            &values,
            prepared.skills.shield,
        );
        self.vital_inputs.insert(actor, prepared.vital_inputs);
        self.physical_refresh_dirty.remove(&actor);
        self.locomotion_dirty.insert(actor);
    }
}
