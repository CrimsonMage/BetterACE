//! ACE Creature_Magic.CalculateManaUsage and Player_Magic.CalculateManaUsage.
//! A successful player cast quotes one eligible cost before the mana check.
//! Resource retries reuse that quote. Fizzle and creature costs are separate.
use super::*;
impl Magic {
    pub(super) fn player_mana_cost(
        &self,
        actor: EntityId,
        target: Option<EntityId>,
        spell: &PreparedSpell,
        world: &World,
        fellowships: &crate::fellowships::Fellowships,
        random: &RandomStream,
    ) -> Result<u32, CastRejection> {
        let (base, conversion) =
            self.mana_conversion_inputs(actor, spell.id, spell.base_mana, world)?;
        let modifier = self.mana_modifiers.get(&spell.id).copied().unwrap_or(0);
        let base = if modifier > 0 {
            let flags = self.damage_spell_flags.get(&spell.id).copied().unwrap_or(0);
            let count = if spell.school == bace_magic::MagicSchool::Item
                && matches!(spell.effect, SpellEffect::Enchantment(_))
                && matches!(self.spell_categories.get(&spell.id), Some(160..=189))
                && let Some(target) = target
                && world.combatant(target).is_some_and(|c| c.profile().player)
            {
                self.damage_profiles
                    .get(&target)
                    .ok_or(CastRejection::MissingAssets)?
                    .enchantable_armor_count
            } else if flags & 0x2000 != 0
                || matches!(
                    spell.effect,
                    SpellEffect::FellowshipBoost { .. }
                        | SpellEffect::FellowshipEnchantment(_)
                        | SpellEffect::FellowshipPortal(_)
                        | SpellEffect::FellowshipDispel(_)
                )
            {
                fellowships.roster(actor).map_or(1, |m| m.len() as u32)
            } else {
                0
            };
            modifier
                .checked_mul(count)
                .and_then(|extra| base.checked_add(extra))
                .ok_or(CastRejection::InvalidState)?
        } else {
            base
        };
        if conversion == 0 {
            return Ok(base);
        }
        // Keep resource rolls independent of movement, hit and component rolls.
        let mut stream = random
            .fork(b"mana_conversion", 0)
            .map_err(|_| CastRejection::InvalidState)?;
        let first = unit(&mut stream)?;
        let luck = unit(&mut stream)?;
        let difficulty = spell.power.max(25); // ACE SpellProperties.PowerMod
        match bace_magic::mana_cost(difficulty, base, conversion, &[first, luck]) {
            Ok((cost, _)) => Ok(cost),
            Err(bace_magic::MagicFormulaError::MissingDraw) => {
                let second = unit(&mut stream)?;
                bace_magic::mana_cost(difficulty, base, conversion, &[first, luck, second])
                    .map(|(cost, _)| cost)
                    .map_err(|_| CastRejection::InvalidState)
            }
            Err(_) => Err(CastRejection::InvalidState),
        }
    }
}
