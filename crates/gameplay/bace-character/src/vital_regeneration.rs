//! ACE 47edade3 Creature_Vitals.VitalHeartBeat, GetStanceMod and GetAttributeMod.
use bace_gameplay_api::VitalId;

#[derive(Clone, Copy, Debug, Default)]
pub struct PlayerRegeneration {
    pub base_strength: u32,
    pub base_endurance: u32,
    pub combat: bool,
    /// Persistent command committed by the server movement owner.
    pub forward_motion: u32,
    pub faster_regen: i32,
}

impl PlayerRegeneration {
    /// Whole points to grant and the fraction to retain for this pool.
    pub fn tick(
        self,
        vital: VitalId,
        rate: f64,
        enchantment: f32,
        partial: f64,
    ) -> Option<(u32, f64)> {
        if !rate.is_finite()
            || rate < 0.0
            || !enchantment.is_finite()
            || enchantment < 0.0
            || !(0.0..1.0).contains(&partial)
        {
            return None;
        }
        let attribute = if vital == VitalId::MaxHealth {
            let sum = u64::from(self.base_strength) + 2 * u64::from(self.base_endurance);
            (1.0_f32 + sum.saturating_sub(200) as f32 / 600.0).min(2.1)
        } else {
            1.0
        };
        const SLEEPING: u32 = 0x4100_0014;
        let stance = match self.forward_motion {
            _ if vital == VitalId::MaxMana => 1.0,
            motion if self.combat || motion == 0x4400_0007 => 0.5,
            // BetterACE also admits the stationary KneelState and Sit variants.
            0x4100_0012 | 0x4300_00f7 => 2.0,
            0x4100_0013 | 0x4300_013d..=0x4300_013f => 2.5,
            SLEEPING => 3.0,
            _ => 1.0,
        };
        let augmentation = match (self.forward_motion, self.faster_regen) {
            (SLEEPING, rank @ 1..=2) => 1.0 + f64::from(rank),
            _ => 1.0,
        };
        let total =
            rate * f64::from(attribute) * stance * f64::from(enchantment) * augmentation + partial;
        total
            .is_finite()
            .then(|| (total.trunc() as u32, total.fract()))
    }
}

pub fn stamina_regeneration(
    rate: f64,
    combat_or_running: bool,
    enchantment: f32,
    partial: f64,
) -> Option<(u32, f64)> {
    PlayerRegeneration {
        combat: combat_or_running,
        ..Default::default()
    }
    .tick(VitalId::MaxStamina, rate, enchantment, partial)
}
