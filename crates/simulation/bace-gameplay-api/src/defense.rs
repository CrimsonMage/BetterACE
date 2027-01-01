//! Shared creature defense odds after the caller applies equipment, stance
//! and attack modifiers. Immunities and non-combat skill checks are separate.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DefenseCheck {
    Physical,
    Magic,
}

impl DefenseCheck {
    // ln(999) / 0.03 is where logistic evasion reaches 99.9%.
    const JOIN: f64 = 230.225_159_288_285_1;

    pub fn uses_extended_curve(attack: u32, defense: u32) -> bool {
        f64::from(defense) - f64::from(attack) > Self::JOIN
    }

    /// Probability of getting through defense. Compare the draw against this
    /// small probability directly to avoid rounding extreme evasion to 100%.
    pub fn hit_chance(self, attack: u32, defense: u32) -> f64 {
        self.hit_chance_after_modifiers(attack, u64::from(defense))
    }

    /// The raw skill fits in a signed game property. A valid physical
    /// multiplier can raise the rounded result above even u32::MAX.
    pub fn hit_chance_after_modifiers(self, attack: u32, defense: u64) -> f64 {
        let lead = defense as f64 - f64::from(attack);
        if lead > Self::JOIN {
            // Match both the value and slope at the join. The reciprocal
            // keeps shrinking for every additional point of defense.
            return 0.001 / (1.0 + 0.999 * 0.03 * (lead - Self::JOIN));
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
