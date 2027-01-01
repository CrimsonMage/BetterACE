//! Shared creature defense odds after the caller applies equipment, stance
//! and attack modifiers. Immunities and non-combat skill checks are separate.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DefenseCheck {
    Physical,
    Magic,
}

impl DefenseCheck {
    // ln(199) / 0.03 is where logistic evasion reaches 99.5%.
    const JOIN: f64 = 176.443_494_157_483_1;

    pub fn uses_extended_curve(attack: u32, defense: u32) -> bool {
        f64::from(defense) - f64::from(attack) > Self::JOIN
    }

    /// Probability of getting through defense. Compare the draw against this
    /// small probability directly to avoid rounding extreme evasion to 100%.
    pub fn hit_chance(self, attack: u32, defense: u32) -> f64 {
        let lead = f64::from(defense) - f64::from(attack);
        if Self::uses_extended_curve(attack, defense) {
            // Match both the value and slope at the join. The reciprocal
            // keeps shrinking for every additional point of defense.
            return 0.005 / (1.0 + 0.995 * 0.03 * (lead - Self::JOIN));
        }
        // Preserve GDLE's double product for weapons and the single-precision
        // product from ACE SkillCheck.GetSkillChance for spells.
        let exponent = match self {
            Self::Physical => -0.03 * lead,
            Self::Magic => f64::from(-0.03_f32 * lead as f32),
        };
        1.0 - 1.0 / (1.0 + exponent.exp())
    }
}
