//! ACE Food.BoostVital and Healer.DoHealing run after the admitted motion.
//! The proposed inventory operation supplies a stable RNG key on retry.
use super::*;

pub(super) struct Effect {
    pub success: bool,
    pub critical: bool,
    pub amount: u32,
    pub cost: u32,
    pub vitals: Vec<VitalMutation>,
    pub spell_change: Option<Arc<crate::ItemExperienceRegistryChange>>,
    pub proficiency: Option<crate::CraftingProficiency>,
}

impl Kernel {
    pub(super) fn healing_effect(
        &self,
        actor: EntityId,
        target: EntityId,
        item: EntityId,
        operation: u64,
        profile: &PreparedHealingKit,
        missing: Option<u32>,
    ) -> Result<Effect, E> {
        if let Some(food) = &profile.consumable {
            let spell_change = match &food.spell {
                Some(spell) => self.prepare_food_spell(actor, spell, operation, item)?,
                None if profile.vital.is_some() || food.scroll.is_some() => None,
                None => return Err(E::Content),
            };
            let mut vitals = Vec::new();
            let mut amount = 0;
            if let Some(vital) = profile.vital {
                let pool = self.world.vital(actor, vital).map_err(|_| E::Content)?;
                let rating = if profile.boost_value > 0 {
                    self.magic
                        .healing_rating_modifier(actor)
                        .map_err(|_| E::Content)?
                } else {
                    1.
                };
                let boost = (profile.boost_value as f32 * rating).round_ties_even();
                if !(f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&f64::from(boost)) {
                    return Err(E::Content);
                }
                let after = pool
                    .current
                    .saturating_add_signed(boost as i32)
                    .min(pool.maximum);
                amount = pool.current.abs_diff(after);
                if after != pool.current {
                    vitals.push(VitalMutation {
                        actor,
                        vital,
                        before: pool.current,
                        after,
                    });
                }
            }
            return Ok(Effect {
                success: true,
                critical: false,
                amount,
                cost: 0,
                vitals,
                spell_change,
                proficiency: None,
            });
        }
        let vital = profile.vital.ok_or(E::Content)?;
        let missing = missing.ok_or(E::Content)?;
        let skill = self.healing_skill(actor)?;
        let pool = self.world.vital(target, vital).map_err(|_| E::Content)?;
        let stamina = self
            .world
            .vital(actor, EntityVital::Stamina)
            .map_err(|_| E::Content)?;
        let combat = self.world.combatant(actor).ok_or(E::Ownership)?.mode() != 1;
        let check =
            bace_combat::specialization::healing_check(skill, profile.boost_value, missing, combat)
                .map_err(|_| E::Content)?;
        let rating = self
            .magic
            .healing_rating_modifier(target)
            .map_err(|_| E::Content)?;
        let (success, critical, amount, cost, mut vitals) = self.healing_vitals(
            operation,
            actor,
            target,
            vital,
            profile.healkit_mod,
            rating,
            skill.current,
            pool,
            stamina,
            check,
            missing,
        )?;
        let difficulty = success.then_some(check.difficulty as u32);
        let proficiency = self.item_use_proficiency(actor, 21, difficulty)?;
        if let Some(p) = &proficiency
            && !p.vitals.is_empty()
        {
            vitals.retain(|v| v.actor != actor);
            vitals.extend_from_slice(&p.vitals);
        }
        Ok(Effect {
            success,
            critical,
            amount,
            cost,
            vitals,
            spell_change: None,
            proficiency,
        })
    }
}
