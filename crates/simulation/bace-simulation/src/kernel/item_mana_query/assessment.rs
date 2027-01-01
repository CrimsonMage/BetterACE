//! ACE Player.Examine, Player.OnAppraisal and CreatureProfile. Only the
//! simulation reads live skills, creature vitals, owner options and cooldowns.
use super::*;
use crate::CharacterRegistrationError as E;
use crate::{
    AppraisalCreatureKind as Kind, AppraisalSelectionError as RollError, AppraisalSelectionResult,
    AppraisalTargetCheck,
};
use bace_entity::{EntityVital, PropertyFamily, PropertyValue};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CreatureAssessment {
    pub success: bool,
    pub health: u32,
    pub maximum_health: u32,
    pub attributes: Option<[u32; 10]>,
    pub attribute_mask: Option<(u16, u16)>,
    pub notify_failure: bool,
    pub level: Option<i32>,
    pub age: Option<i32>,
    pub deaths: Option<i32>,
    /// Only the display bits for persisted DateOfBirth, ChessRank and FakeFishingSkill.
    pub display_saved: u8,
}

impl Kernel {
    pub(in crate::kernel) fn handle_appraisal(
        &mut self,
        context: ActionContext,
        target: EntityId,
        expected_player: Option<CharacterBinding>,
        correlation: u64,
    ) {
        let result = if correlation == 0 {
            Err(E::OwnershipMismatch)
        } else {
            self.assess_creature(context, target, expected_player, correlation)
        };
        self.item_mana_query_outcomes
            .push_back(ItemManaQueryOutcome {
                correlation,
                result: result.map(|_| None),
                assessment: result.ok().flatten(),
                item_revision: 0,
                shield: None,
                item: Default::default(),
                wielder: Default::default(),
            });
    }

    fn assess_creature(
        &mut self,
        context: ActionContext,
        target: EntityId,
        expected_player: Option<CharacterBinding>,
        correlation: u64,
    ) -> Result<Option<CreatureAssessment>, E> {
        let actor = context.actor;
        let binding = CharacterBinding {
            actor,
            session: context.session,
            account: context.account,
        };
        let mut selection = self
            .staff
            .selections
            .get(&actor)
            .copied()
            .ok_or(E::MissingActor)?;
        if self.characters.entered_binding(actor) != Some(binding) {
            return Err(E::OwnershipMismatch);
        }
        self.characters
            .authorize(context, self.world.body(actor).is_ok())
            .map_err(|_| E::OwnershipMismatch)?;
        let now = self.tick as f64 / 30.;
        if target.0 == 0 {
            let cleared = crate::select_appraisal(selection, target, false, now, 0., None)
                .map_err(|_| E::OwnershipMismatch)?;
            self.staff.selections.insert(actor, cleared.next);
            return Ok(None);
        }
        if self.target_in_landblock_scope(actor, target) != Ok(true)
            || self.world.is_in_portal_transit(target)
            || self.world.is_in_portal_transit(actor)
        {
            return Err(E::MissingActor);
        }
        let Some(combatant) = self.world.combatant(target) else {
            // Passive world actors may have only an authored appraisal row.
            return if expected_player.is_none() {
                Ok(None)
            } else {
                Err(E::MissingActor)
            };
        };
        let player = combatant.profile().player;
        if player != expected_player.is_some()
            || expected_player != self.characters.entered_binding(target)
        {
            return Err(E::OwnershipMismatch);
        }
        let body = Some(combatant.body_guid());
        if selection.requested_appraisal == Some(target) && selection.requested_body != body {
            selection.requested_appraisal = None;
            selection.requested_body = None;
        }
        if selection.current_appraisal == Some(target) && selection.current_body != body {
            selection.current_appraisal = None;
            selection.current_body = None;
        }
        let mut result =
            AppraisalSelectionResult::select_with_roll(selection, target, true, now, || {
                self.roll_assessment(actor, target, player, correlation)
            })
            .map_err(|_| E::CompleteStateRequired)?;
        let crate::AppraisalResponseKind::Object { success } = result.response else {
            return Err(E::MissingActor);
        };
        result.next.requested_body = body;
        if success {
            result.next.current_body = body;
        }
        // AppraiseInfo.BuildProperties applies these even on a failed roll.
        // Consult the target's current preferences and never expose private
        // counters in the response sent to the runtime.
        let display = expected_player
            .and_then(|_| self.character_ui(target))
            .map_or(0, |ui| ui.options2);
        let mut view = CreatureAssessment {
            success,
            health: combatant.health(),
            maximum_health: combatant.profile().maximum_health,
            attributes: None,
            attribute_mask: None,
            level: expected_player
                .and_then(|_| self.characters.native_services(target))
                .and_then(|services| i32::try_from(services.level).ok()),
            age: if display & 0x20 != 0 {
                self.social_player_age(target)
                    .and_then(|v| i32::try_from(v).ok())
            } else {
                None
            },
            deaths: if display & 0x10 != 0 {
                self.player_death_state(target)
                    .and_then(|s| i32::try_from(s.num_deaths).ok())
            } else {
                None
            },
            display_saved: (display & 0x0e) as u8,
            notify_failure: !success
                && player
                && !self.social.directory.squelched(target, actor, 0x10),
        };
        if success && (player || self.npc_combat_assets.contains_key(&target)) {
            let (base, current) = self.assessment_attributes(target)?;
            let stamina = combatant.vital(EntityVital::Stamina);
            let mana = combatant.vital(EntityVital::Mana);
            let [strength, endurance, quickness, coordination, focus, will] = current;
            view.attributes = Some([
                strength,
                endurance,
                quickness,
                coordination,
                focus,
                will,
                stamina.map_or(0, |v| v.current),
                mana.map_or(0, |v| v.current),
                stamina.map_or(0, |v| v.maximum),
                mana.map_or(0, |v| v.maximum),
            ]);
            // CreatureVital.ModifierType compares maxima, independently of
            // current damage, exhaustion or mana expenditure.
            let (unenchanted, maxima) = if let Some(npc) = self.npc_combat_assets.get(&target) {
                // Compare two ACE projections. The public numbers above still
                // belong to the combatant, including any depleted pools.
                let (plain, active) = npc_maxima(
                    &npc.source.properties.secondary_attributes,
                    npc.vital_formulas,
                    base,
                    current,
                    self.magic.registry(target),
                )?;
                (
                    Some(plain),
                    [
                        Some(active[0]),
                        stamina.map(|_| active[1]),
                        mana.map(|_| active[2]),
                    ],
                )
            } else {
                (
                    self.project_unenchanted_maxima(target)
                        .map_err(|_| E::CompleteStateRequired)?,
                    [
                        Some(view.maximum_health),
                        stamina.map(|v| v.maximum),
                        mana.map(|v| v.maximum),
                    ],
                )
            };
            view.attribute_mask = modifier_mask(base, current, unenchanted, maxima);
        }
        if !player && let Ok(Some(wake)) = self.preview_npc_appraisal_wake(context, target) {
            self.population
                .adopt_appraisal_wake(wake, &self.world)
                .map_err(|_| E::Capacity)?;
        }
        self.staff.selections.insert(actor, result.next);
        Ok(Some(view))
    }

    fn assessment_attributes(&self, target: EntityId) -> Result<([u32; 6], [u32; 6]), E> {
        let registry = self.magic.registry(target);
        if let Some(character) = self.characters.get(target) {
            let skills = self
                .combat
                .skills
                .get(&target)
                .ok_or(E::CompleteStateRequired)?;
            return crate::kernel::skill_modifiers::attributes(
                character,
                &skills.prepared,
                registry,
            )
            .map_err(|_| E::CompleteStateRequired);
        }
        let source = self
            .npc_combat_assets
            .get(&target)
            .ok_or(E::CompleteStateRequired)?;
        let (_, values) = crate::kernel::magic_npc_caster::npc_values(source, registry)
            .map_err(|_| E::CompleteStateRequired)?;
        Ok((source.base_attributes, values))
    }

    fn roll_assessment(
        &self,
        actor: EntityId,
        target: EntityId,
        player: bool,
        correlation: u64,
    ) -> Result<bool, RollError> {
        let current = |id, skill| {
            self.character_skill_projection(id, skill)
                .map_or(0, |(_, s)| s.current.min(i32::MAX as u32) as i32)
        };
        let int = |id, key| match self
            .world
            .properties(id)
            .and_then(|p| p.get(PropertyFamily::Int, key))
        {
            Some(PropertyValue::Int(value)) => *value,
            _ => 0,
        };
        let kind = if player {
            Kind::Player {
                self_target: actor == target,
                attempting_deception: self
                    .character_ui(target)
                    .is_some_and(|ui| ui.options1 & 0x200 != 0),
            }
        } else if self.pets.owner(target).is_some() {
            Kind::Pet
        } else {
            Kind::Monster
        };
        let check = AppraisalTargetCheck::Creature {
            kind,
            assess_skill: current(actor, if player { 19 } else { 27 }),
            deception_skill: current(target, 20),
            resist_item_appraisal: int(target, 37),
            cloaked_admin_or_sentinel: self
                .staff
                .registration(actor)
                .is_some_and(|r| r.privileges.admin || r.privileges.sentinel)
                && int(actor, 128) == 2,
            // ACE's optional assess_creature_mod is off by default.
            assess_creature_mod: false,
            untrained_assess_creature: false,
            focus: 0,
            self_attribute: 0,
        };
        let mut id = [0; 16];
        id[..8].copy_from_slice(&self.social.epoch.to_le_bytes());
        id[8..].copy_from_slice(&correlation.to_le_bytes());
        let sample = self
            .social
            .random
            .as_ref()
            .ok_or(RollError::InvalidRandom)?
            .event_stream(id, bace_random::Domain::Social)
            .and_then(|stream| stream.fork(b"appraisal", u64::from(actor.0)))
            .and_then(|mut stream| stream.below(1 << 24))
            .map_err(|_| RollError::InvalidRandom)?;
        crate::evaluate_appraisal_roll(check, Some(sample as f32 / 16777216.)).map(|r| r.success)
    }
}

// ACE 47edade3 CreatureVital.GetMaxValue and AttributeFormula.GetFormula.
// Attribute.Base drives the plain formula. Current drives the enchanted one.
// NPCs never receive the player-only GearMaxHealth, Enlightenment or Vitae.
fn npc_maxima(
    rows: &[bace_content::Property<bace_content::SecondaryAttribute>],
    formulas: [bace_character::VitalFormula; 3],
    base: [u32; 6],
    current: [u32; 6],
    registry: Option<&bace_magic::EnchantmentRegistry>,
) -> Result<([u32; 3], [u32; 3]), E> {
    let mut plain = [0; 3];
    let mut active = [0; 3];
    for (index, (key, formula)) in [1, 3, 5].into_iter().zip(formulas).enumerate() {
        let (starting_value, ranks) = rows.iter().find(|row| row.id == key).map_or((0, 0), |row| {
            (row.value.init_level, row.value.level_from_cp)
        });
        let project = |current_attributes, multiplier, additive| {
            bace_character::project_vital_values(bace_character::VitalValueInputs {
                formula,
                starting_value,
                ranks,
                current_attributes,
                base_bonus: 0,
                multiplier,
                vitae: 1.,
                additive,
            })
            .map(|v| v.maximum)
            .map_err(|_| E::CompleteStateRequired)
        };
        plain[index] = project(base, 1., 0.)?;
        let (multiplier, additive) = registry.map_or((1., 0.), |r| {
            crate::kernel::live_vitals::vital_modifiers(r, key)
        });
        active[index] = project(current, multiplier, additive)?;
    }
    Ok((plain, active))
}

// ACE 47edade3 Network/Enum/AttributeMask.cs. Bits 0..5 match AttributeId
// order. Bits 6..8 belong to Health, Stamina and Mana respectively.
fn modifier_mask(
    base: [u32; 6],
    current: [u32; 6],
    unenchanted: Option<[u32; 3]>,
    maxima: [Option<u32>; 3],
) -> Option<(u16, u16)> {
    let mut mask = (0, 0);
    let mut compare = |index: usize, before, after| {
        if before != after {
            mask.0 |= 1 << index;
        }
        if after > before {
            mask.1 |= 1 << index;
        }
    };
    for (index, (before, after)) in base.into_iter().zip(current).enumerate() {
        // CreatureAttribute.GetCurrent(false) applies its minimum even for
        // zero-valued NPC attributes.
        compare(index, before.max(1), after);
    }
    if let Some(plain) = unenchanted {
        for (index, (before, after)) in plain.into_iter().zip(maxima).enumerate() {
            if let Some(value) = after {
                compare(index + 6, before, value);
            }
        }
    }
    (mask.0 != 0).then_some(mask)
}

#[cfg(test)]
mod tests;
