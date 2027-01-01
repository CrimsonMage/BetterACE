//! ACE SkillCheck, WorldObject.MagicDefenseCheck and Creature.GetManaCost,
//! pin 47edade3bd3f6044b676d4eb877c4965c7eda62b, AGPL-3.0-only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MagicFormulaError {
    InvalidInput,
    InvalidSkill,
    InvalidDraw,
    MissingDraw,
}

/// Below this burn chance, component savings slow and rolls use extra precision.
pub const COMPONENT_BURN_THRESHOLD: f64 = 0.001;

/// ACE Spell.TryBurnComponents, with diminishing savings once the player
/// conserves 99.9% of this particular component. Zero-cost data stays free.
pub fn component_burn_rate(
    component_loss: f32,
    destruction_modifier: f32,
    power: u32,
    skill: u32,
) -> Result<f64, MagicFormulaError> {
    if skill == 0 {
        return Err(MagicFormulaError::InvalidSkill);
    }
    if [component_loss, destruction_modifier]
        .iter()
        .any(|v| !v.is_finite() || *v < 0.0)
    {
        return Err(MagicFormulaError::InvalidDraw);
    }
    let rate = component_loss * destruction_modifier * (power as f32 / skill as f32).min(1.0);
    if !rate.is_finite() {
        return Err(MagicFormulaError::InvalidDraw);
    }
    if rate > COMPONENT_BURN_THRESHOLD as f32 {
        return Ok(f64::from(rate));
    }
    // Recompute from the original inputs. A rounded f32 skill can stop
    // distinguishing adjacent levels and a tiny product can underflow.
    let raw = f64::from(component_loss)
        * f64::from(destruction_modifier)
        * (f64::from(power) / f64::from(skill)).min(1.0);
    if raw >= COMPONENT_BURN_THRESHOLD || raw == 0.0 {
        return Ok(raw);
    }
    // This joins the original rate with the same slope. As skill increases,
    // burn falls like 1/sqrt(skill) instead of 1/skill.
    Ok(COMPONENT_BURN_THRESHOLD * (raw / (2.0 * COMPONENT_BURN_THRESHOLD - raw)).sqrt())
}
fn chance(skill: u32, difficulty: u32, factor: f32) -> Result<f64, MagicFormulaError> {
    let skill = i32::try_from(skill).map_err(|_| MagicFormulaError::InvalidSkill)?;
    let difficulty = i32::try_from(difficulty).map_err(|_| MagicFormulaError::InvalidSkill)?;
    let difference = skill
        .checked_sub(difficulty)
        .ok_or(MagicFormulaError::InvalidSkill)?;
    Ok((1.0 - 1.0 / (1.0 + f64::from(factor * difference as f32).exp())).clamp(0.0, 1.0))
}
pub fn cast_chance(skill: u32, difficulty: u32) -> Result<f64, MagicFormulaError> {
    chance(skill, difficulty, 0.07)
}
pub fn resisted(
    skill: u32,
    defense: u32,
    draw: impl Into<f64>,
) -> Result<(bool, f64), MagicFormulaError> {
    if defense > i32::MAX as u32 {
        return Err(MagicFormulaError::InvalidSkill);
    }
    resisted_effective(skill, defense, draw)
}

/// A validated creature skill can round up to 2^31 in the ACE float
/// calculation even before equipment bonuses. The computed result is u32.
pub fn resisted_effective(
    skill: u32,
    defense: u32,
    draw: impl Into<f64>,
) -> Result<(bool, f64), MagicFormulaError> {
    let draw = draw.into();
    if !draw.is_finite() || !(0.0..1.0).contains(&draw) {
        return Err(MagicFormulaError::InvalidDraw);
    }
    if skill > i32::MAX as u32 {
        return Err(MagicFormulaError::InvalidSkill);
    }
    let hit = bace_gameplay_api::DefenseCheck::Magic.hit_chance(skill, defense);
    Ok((hit <= draw, 1.0 - hit))
}

/// A targeted item's resistance property is independent of creature Magic Defense.
pub fn item_resisted(skill: u32, resistance: u32, draw: f32) -> Result<bool, MagicFormulaError> {
    if !(0.0..1.0).contains(&draw) {
        return Err(MagicFormulaError::InvalidDraw);
    }
    Ok(chance(skill, resistance, 0.03)? <= f64::from(draw))
}
/// Returns cost and exact number of consumed random draws (0, 2, or 3).
pub fn mana_cost(
    difficulty: u32,
    mut cost: u32,
    conversion: u32,
    draws: &[f32],
) -> Result<(u32, usize), MagicFormulaError> {
    if conversion == 0 {
        return Ok((cost, 0));
    }
    let draw = |index: usize| -> Result<f32, MagicFormulaError> {
        let value = *draws.get(index).ok_or(MagicFormulaError::MissingDraw)?;
        if !value.is_finite() || !(0.0..1.0).contains(&value) {
            Err(MagicFormulaError::InvalidDraw)
        } else {
            Ok(value)
        }
    };
    let mut success = chance(conversion, difficulty / 2, 0.03)?;
    let mut roll = draw(0)?;
    let luck = draw(1)?;
    if f64::from(roll) < success {
        cost =
            (f64::from(cost) * (1.0 - (success - f64::from(roll * luck)))).round_ties_even() as u32;
    }
    let mut used = 2;
    if cost > 1 {
        success = chance(conversion, difficulty, 0.03)?;
        roll = draw(2)?;
        used = 3;
        if f64::from(roll) < success {
            cost = (f64::from(cost) * (1.0 - (success - f64::from(roll * luck)))).round_ties_even()
                as u32;
        }
    }
    Ok((cost.max(1), used))
}

/// ACE WorldObject_Weapon.GetWeaponManaConversionModifier followed by
/// Creature.CalculateManaUsage's Math.Round(Current * modifier). The caller
/// resolves current selected weapon and live enchantment top layers.
pub fn weapon_mana_conversion_skill(
    skill: u32,
    base_modifier: f32,
    item_enchantment: f32,
    wielder_enchantment: f32,
    combat_mode: bool,
) -> Result<u32, MagicFormulaError> {
    if skill > i32::MAX as u32
        || [base_modifier, item_enchantment, wielder_enchantment]
            .iter()
            .any(|v| !v.is_finite())
    {
        return Err(MagicFormulaError::InvalidInput);
    }
    if !combat_mode {
        return Ok(skill);
    }
    let modifier = 1.0f32 + base_modifier * (item_enchantment * wielder_enchantment);
    let effective = (skill as f32 * modifier) as f64;
    if !effective.is_finite() || effective < 0. || effective > f64::from(i32::MAX) {
        return Err(MagicFormulaError::InvalidInput);
    }
    Ok(effective.round_ties_even() as u32)
}

#[cfg(test)]
mod mana_conversion_tests {
    use super::*;

    #[test]
    fn ace_weapon_modifier_uses_float_product_and_noncombat_default() {
        // WorldObject_Weapon.GetWeaponManaConversionModifier uses float:
        // 1 + baseMod * (weapon enchantment * wielding aura).
        assert_eq!(
            weapon_mana_conversion_skill(100, 0.1, 1.2, 1.5, true),
            Ok(118)
        );
        assert_eq!(
            weapon_mana_conversion_skill(100, 0.1, 1.2, 1.5, false),
            Ok(100)
        );
        assert_eq!(
            weapon_mana_conversion_skill(100, 0.1, 1.2, 1., true),
            Ok(112)
        );
        assert_eq!(weapon_mana_conversion_skill(100, 0., 2., 2., true), Ok(100));
    }

    #[test]
    fn invalid_weapon_modifier_cannot_wrap_a_skill() {
        assert_eq!(
            weapon_mana_conversion_skill(100, -2., 1., 1., true),
            Err(MagicFormulaError::InvalidInput)
        );
        assert_eq!(
            weapon_mana_conversion_skill(100, f32::NAN, 1., 1., true),
            Err(MagicFormulaError::InvalidInput)
        );
    }
}
