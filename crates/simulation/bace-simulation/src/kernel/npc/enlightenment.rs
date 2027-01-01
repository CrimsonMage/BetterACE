//! Owner-side Enlightenment preparation and commit. No changes escape before
//! the joint player, certificate and NPC workflow receipt.
use super::Kernel;
use crate::npc::enlightenment::NpcEnlightenmentHold;
use bace_character::{ENLIGHTENMENT_CLEARED_INTS, ENLIGHTENMENT_SOCIETIES, check_enlightenment};
use bace_entity::{PropertyFamily, PropertyValue};
use bace_gameplay_api::NpcFailure as E;
use bace_types::EntityId;

pub(super) const CEREMONY_VITALS: [bace_entity::EntityVital; 3] = [
    bace_entity::EntityVital::Health,
    bace_entity::EntityVital::Stamina,
    bace_entity::EntityVital::Mana,
];

pub(super) fn ceremony_vital_token(operation: u64) -> bace_world::VitalReservationToken {
    bace_world::VitalReservationToken {
        domain: bace_world::VitalReservationDomain::Enlightenment,
        operation,
    }
}

impl Kernel {
    pub(super) fn prepare_npc_enlightenment(
        &self,
        actor: EntityId,
        heritage_credits: u32,
    ) -> Result<NpcEnlightenmentHold, E> {
        let services = self
            .characters
            .native_services(actor)
            .ok_or(E::MissingActor)?;
        let progression = self.characters.get(actor).ok_or(E::MissingActor)?;
        let properties = self.world.properties(actor).ok_or(E::MissingActor)?;
        let integer = |id| match properties.get(PropertyFamily::Int, id) {
            Some(PropertyValue::Int(value)) => *value,
            _ => 0,
        };
        check_enlightenment(
            services,
            integer,
            self.inventory
                .free_slots(actor, false)
                .map_err(|_| E::MissingContent)?,
        )
        .map_err(|_| E::InvalidInput)?;
        if self.inventory.equipped_items(actor).next().is_some() || self.magic.busy(actor) {
            return Err(E::DurabilityPending);
        }
        let current_quests = self.npcs.ceremony_quests(actor).ok_or(E::MissingActor)?;
        let starting_credits = ["ArantahKill1", "OswaldManualCompleted", "LumAugSkillQuest"]
            .iter()
            .try_fold(heritage_credits, |credits, name| {
                let earned = current_quests
                    .get(name)
                    .map_or(0, |quest| quest.completions.max(0) as u32);
                credits.checked_add(earned).ok_or(E::Capacity)
            })?;
        let mut progression = progression
            .prepare_enlightenment(services, starting_credits)
            .map_err(|_| E::InvalidInput)?;
        let maxima = super::super::live_vitals::project_maxima(
            progression.progression(),
            self.magic.registry(actor).ok_or(E::MissingContent)?,
            self.vital_inputs
                .get(&actor)
                .ok_or(E::MissingContent)?
                .formulas,
            0,
            progression.services.enlightenment,
        )
        .map_err(|_| E::InvalidInput)?;
        let mut currents = maxima;
        for (index, vital) in CEREMONY_VITALS.into_iter().enumerate() {
            currents[index] = self
                .world
                .vital(actor, vital)
                .map_err(|_| E::MissingContent)?
                .current
                .min(maxima[index]);
        }
        progression.set_vital_currents(currents);
        self.validate_proposed_skill_refresh(actor, progression.progression())
            .map_err(|_| E::InvalidInput)?;
        let mastery = ENLIGHTENMENT_SOCIETIES.map(|id| integer(id) == 1001);
        let now = self.npcs.unix_seconds_at(self.tick)?;
        let quests = NpcEnlightenmentHold::prepare_quests(current_quests, mastery, now)
            .map_err(|_| E::InvalidInput)?;
        let (expected_properties, fields) = properties.snapshot();
        let prepared_properties = reset_properties(
            expected_properties,
            fields,
            progression.services.enlightenment,
        )?;
        let mut physical = (**self
            .combat
            .physical_refresh_source(actor)
            .ok_or(E::MissingContent)?)
        .clone();
        // Clear cached raw ratings too, or the next buff refresh restores
        // the old aura even though the durable stat has been removed.
        for q in &mut physical.qualities {
            if q.entity == actor.0
                && q.family == bace_combat::preparation::PhysicalQualityFamily::Int
                && ENLIGHTENMENT_CLEARED_INTS.contains(&q.stat)
            {
                (q.details, q.value) = bace_magic::enchant_physical_quality(
                    self.magic.registry(actor).ok_or(E::MissingContent)?,
                    4,
                    q.stat,
                    0.,
                    true,
                )
                .map_err(|_| E::InvalidInput)?;
            }
        }
        let raw = std::sync::Arc::make_mut(&mut physical.weenie);
        raw.properties
            .ints
            .retain(|p| !ENLIGHTENMENT_CLEARED_INTS.contains(&p.id));
        raw.properties.int64s.retain(|p| !matches!(p.id, 6 | 7));
        let magic = bace_magic::prepare_magic_damage_profile(bace_magic::MagicDamagePreparation {
            player: true,
            weenie: raw,
            equipment: &[],
            skills: &[],
            base_attributes: [0; 6],
            base_shield_skill: 0,
        })
        .map_err(|_| E::InvalidInput)?;
        self.combat
            .validate_physical_refresh_source(actor, &physical)
            .map_err(|_| E::Conflict)?;
        Ok(NpcEnlightenmentHold {
            progression,
            quests,
            expected_properties,
            properties: prepared_properties,
            physical: std::sync::Arc::new(physical),
            magic,
        })
    }

    pub(super) fn adopt_npc_enlightenment(
        &mut self,
        actor: EntityId,
        ceremony: NpcEnlightenmentHold,
    ) -> Result<(), E> {
        let rank = ceremony.progression.services.enlightenment;
        *self.world.properties_mut(actor).ok_or(E::MissingActor)? = ceremony.properties;
        self.characters
            .adopt_npc_enlightenment(actor, ceremony.progression)
            .map_err(|_| E::Conflict)?;
        if !self.npcs.replace_ceremony_quests(actor, ceremony.quests) {
            return Err(E::MissingActor);
        }
        self.combat
            .register_physical_refresh_source(actor, ceremony.physical)
            .map_err(|_| E::Conflict)?;
        self.magic
            .refresh_damage_profile(actor, ceremony.magic)
            .map_err(|_| E::Conflict)?;
        if let Some(mana) = self.equipment_mana.players.get_mut(&actor) {
            mana.rating = 0;
        }
        if let Some(skills) = self.combat.skills.get_mut(&actor) {
            for (_, entry) in &mut skills.prepared.inputs {
                entry.bonuses.all_skills = 0;
                entry.bonuses.specialized_luminance = 0;
                entry.bonuses.enlightenment = rank;
            }
        }
        self.refresh_character_skills(actor)
            .map_err(|_| E::Conflict)?;
        Ok(())
    }
}

fn reset_properties(
    revision: u64,
    fields: Vec<(PropertyFamily, u32, PropertyValue)>,
    rank: u32,
) -> Result<bace_entity::EntityProperties, E> {
    let mut properties = bace_entity::EntityProperties::restore_snapshot(revision, fields)
        .map_err(|_| E::Conflict)?;
    let clears = ENLIGHTENMENT_CLEARED_INTS
        .into_iter()
        .map(|id| (PropertyFamily::Int, id, None));
    for (family, id, value) in clears.chain([
        (PropertyFamily::Int64, 6, None),
        (PropertyFamily::Int64, 7, None),
        (PropertyFamily::Int64, 1, Some(PropertyValue::Int64(0))),
        (PropertyFamily::Int, 25, Some(PropertyValue::Int(1))),
        (
            PropertyFamily::Int,
            390,
            Some(PropertyValue::Int(rank as i32)),
        ),
    ]) {
        let change = properties
            .propose(family, id, value)
            .map_err(|_| E::Conflict)?;
        properties.adopt(change).map_err(|_| E::Conflict)?;
    }
    Ok(properties)
}
