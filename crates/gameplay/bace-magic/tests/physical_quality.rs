use bace_magic::*;
fn registry(family: u32, key: u32, sign: f32) -> EnchantmentRegistry {
    let mut registry = EnchantmentRegistry::new(8).unwrap();
    for (i, (kind, value)) in [
        (0x4000, 1.2),
        (0x4000, 0.7),
        (0x8000, sign * 13.),
        (0x8000, -4.),
    ]
    .into_iter()
    .enumerate()
    {
        registry
            .add(
                EnchantmentEntry {
                    spell: i as u32 + 1,
                    caster: 1,
                    school: MagicSchool::Item,
                    spec: EnchantmentSpec {
                        category: i as u16 + 1,
                        power: 100,
                        duration: 30.,
                        layer: 0,
                        stat_type: family | 0x1000 | kind,
                        stat_key: key,
                        value,
                        beneficial: true,
                        set_id: None,
                    },
                    start_time: 0.,
                    is_set_spell: false,
                    is_level8_aura: false,
                    metadata: EnchantmentMetadata::default(),
                },
                0.,
                false,
            )
            .unwrap();
    }
    registry
}
// GDLE 353cbab5 WeenieObject::GetAttackTime and Qualities.cpp EnchantInt.
// Signed times truncate toward zero. Damage still uses the unsigned floor.
#[test]
fn attack_time_preserves_negative_weapon_and_aura_enchantments() {
    for key in [49, 361] {
        let registry = registry(4, key, -1.);
        for (raw, expected) in [(0., -17.), (10., -8.), (40., 16.)] {
            assert_eq!(
                enchant_physical_quality(&registry, 4, key, raw, true)
                    .unwrap()
                    .1,
                expected
            );
        }
        assert!(enchant_physical_quality(&registry, 4, key, -1e12, true).is_err());
    }
    assert_eq!(
        enchant_physical_quality(&registry(4, 44, -1.), 4, 44, 0., true)
            .unwrap()
            .1,
        0.
    );
}

#[test]
fn unchanged_gdle_scalar_and_details_methods_match_exact_bits() {
    for line in include_str!("fixtures/physical_quality.csv")
        .lines()
        .filter(|line| !line.starts_with('#'))
    {
        let parts: Vec<_> = line.split(',').collect();
        let raw: f64 = parts[0].parse().unwrap();
        let sign: f32 = parts[1].parse().unwrap();
        let (details, integer) =
            enchant_physical_quality(&registry(4, 44, sign), 4, 44, raw, true).unwrap();
        assert_eq!(integer, parts[2].parse::<f64>().unwrap());
        let (_, float) =
            enchant_physical_quality(&registry(8, 62, sign), 8, 62, raw, false).unwrap();
        assert_eq!(float.to_bits(), parts[3].parse::<u64>().unwrap());
        for (actual, expected) in [
            details.increasing,
            details.decreasing,
            details.additive_increasing,
            details.additive_decreasing,
        ]
        .into_iter()
        .zip(&parts[4..])
        {
            assert_eq!(actual.to_bits(), expected.parse::<u64>().unwrap());
        }
    }
    assert!(enchant_physical_quality(&registry(4, 44, 1.), 4, 44, f64::NAN, true).is_err());
}

#[test]
fn armor_and_legacy_shield_enchantments_share_one_winner_per_category() {
    // Approved spell 1486 Impenetrability VI gives Int 28 +200.
    let mut entries = Vec::new();
    for (spell, key, category, power, value) in [
        (1486, 28, 160, 250, 200.),
        (2, 56, 160, 100, 50.),
        (3, 56, 161, 120, -20.),
        (4, 0, 162, 125, 5.),
    ] {
        let mut entry = registry(4, key, 1.).entries()[2].clone();
        entry.spell = spell;
        entry.spec.category = category;
        entry.spec.power = power;
        entry.spec.stat_type = if key == 0 { 0xa004 } else { 0x02009004 };
        entry.spec.value = value;
        entries.push(entry);
    }
    let registry = EnchantmentRegistry::restore(8, 10, entries).unwrap();
    let (q, level) = enchant_physical_quality(&registry, 4, 56, 20., true).unwrap();
    assert_eq!(
        (q.additive_increasing, q.additive_decreasing, level),
        (205., -20., 205.)
    );
    // Legacy shield-only modifiers do not spill over to a suit of armor.
    assert_eq!(
        enchant_physical_quality(&registry, 4, 28, 20., true)
            .unwrap()
            .1,
        225.
    );
}
