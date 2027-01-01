//! Pinned ACE EnchantmentManager.GetDamageBonus, GetWeaponSpeedMod,
//! GetAttackMod, GetDefenseMod, GetVarianceMod and GetDamageMod.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WeaponAppraisalModifiers {
    pub damage: i32,
    pub time: i32,
    pub offense: f32,
    pub defense: f32,
    pub variance: f32,
    pub damage_mod: f32,
}

impl Default for WeaponAppraisalModifiers {
    fn default() -> Self {
        Self {
            damage: 0,
            time: 0,
            offense: 0.,
            defense: 0.,
            variance: 1.,
            damage_mod: 0.,
        }
    }
}

impl WeaponAppraisalModifiers {
    pub(super) fn read(registry: Option<&bace_magic::EnchantmentRegistry>) -> Self {
        let Some(registry) = registry.filter(|r| !r.entries().is_empty()) else {
            return Self::default();
        };
        // Additive Int queries explicitly exclude skills. ACE also accepts
        // the older non-aura keys on the wielder (Blood Drinker I–VII).
        let int = |key| {
            bace_magic::enchantment_modifiers(registry, 0x8000, key)
                .into_iter()
                .filter(|entry| entry.spec.stat_type & 0x10 == 0)
                .fold(0i32, |sum, entry| {
                    sum.saturating_add(entry.spec.value as i32)
                })
        };
        let float = |key| {
            bace_magic::single_stat_enchantment_modifiers(registry, 0x8008, key)
                .into_iter()
                .map(|e| e.spec.value)
                .sum::<f32>()
        };
        Self {
            damage: int(44).saturating_add(int(360)),
            time: int(49).saturating_add(int(361)),
            offense: float(62) + float(168),
            defense: float(29) + float(169),
            variance: bace_magic::single_stat_enchantment_modifiers(registry, 0x4008, 22)
                .into_iter()
                .map(|e| e.spec.value)
                .product(),
            damage_mod: float(63),
        }
    }
}
