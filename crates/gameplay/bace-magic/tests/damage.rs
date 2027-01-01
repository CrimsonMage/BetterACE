use bace_gameplay_api::weapon_combat::PhysicalSkill;
use bace_magic::{
    MagicDamageInput, MagicDamageProfile, MagicDamageRolls, MagicSchool, MagicWand,
    magic_damage_after_mitigation, magic_damage_before_mitigation,
};

// Patches v0.9.295 weenie_properties_float, aurochbossmonster 11981.
// ACE 47edade3 ACE.Entity/Enum/{DamageType,Properties/PropertyFloat,
// Properties/PropertyInt}.cs and Creature_Properties.cs:195–198.
#[test]
fn auroch_signed_fire_resistance_preserves_cold_and_composes_before_flooring() {
    use bace_content::{Property, WeenieV1};
    let mut npc = WeenieV1 {
        schema_version: 1,
        weenie_id: 11981,
        class_name: "aurochbossmonster".into(),
        weenie_type: 15,
        last_modified: None,
        properties: Default::default(),
    };
    npc.properties.floats.extend([
        Property {
            id: 67,
            value: -0.2,
        },
        Property { id: 68, value: 0.8 },
    ]);
    // Distinct synthetic ranks make an accidental augmentation swap visible.
    npc.properties.ints.extend([
        Property { id: 244, value: 1 },
        Property { id: 245, value: 2 },
    ]);
    let mut target = bace_magic::prepare_magic_damage_profile(bace_magic::MagicDamagePreparation {
        player: false,
        weenie: &npc,
        equipment: &[],
        skills: &[],
        base_attributes: [0; 6],
        base_shield_skill: 0,
    })
    .unwrap();
    let fire = bace_magic::magic_resistance_index(16).unwrap();
    let cold = bace_magic::magic_resistance_index(8).unwrap();
    assert_eq!(target.resistances[fire].quality.raw, -0.2);
    assert_eq!(target.resistances[fire].augmentation, 1);
    assert_eq!(target.resistances[cold].quality.raw, 0.8);
    assert_eq!(target.resistances[cold].augmentation, 2);

    // GDLE 353cbab5 PhatSDK/Qualities.h:343, WeenieObject.cpp:3807,
    // 4516–4567. Zero enchanted resistance skips the NPC multiplier.
    let source = MagicDamageProfile::neutral(true);
    let hit = |target: &MagicDamageProfile, damage_type| {
        let input = MagicDamageInput {
            source: &source,
            target,
            school: MagicSchool::War,
            skill: 0,
            formula_level: 1,
            damage_type,
            minimum: 100,
            maximum: 100,
            life_damage: None,
            projectile: true,
            target_in_combat: false,
            target_angle_degrees: 0.,
            rolls: MagicDamageRolls {
                variance: 0.,
                critical: 0.9,
                critical_defense: 0.9,
                sneak: 0.9,
            },
        };
        let result = magic_damage_before_mitigation(&input).unwrap();
        magic_damage_after_mitigation(&input, result, 1.).unwrap()
    };
    assert_eq!(hit(&target, 16), 100);
    assert_eq!(hit(&target, 8), 80);
    target.resistances[fire].quality.additive_increasing = 0.7;
    assert_eq!(hit(&target, 16), 50);
}

#[test]
fn signed_npc_resistance_does_not_relax_other_damage_validation() {
    for (player, index, raw) in [
        (true, 4, -0.2),
        (false, 8, -0.2),
        (false, 4, -f64::MAX),
        (false, 4, f64::NEG_INFINITY),
        (false, 4, f64::NAN),
    ] {
        let mut target = MagicDamageProfile::neutral(player);
        target.resistances[index].quality.raw = raw;
        assert!(bace_magic::validate_magic_damage_profile(&target).is_err());
    }
}

#[test]
fn complete_original_gdle_projectile_damage_and_mitigation_vectors() {
    for row in include_str!("fixtures/damage.csv")
        .lines()
        .filter(|l| !l.starts_with('#'))
    {
        if let Some(rest) = row.strip_prefix("periodic,") {
            let p: Vec<f64> = rest.split(',').map(|v| v.parse().unwrap()).collect();
            assert_eq!(
                bace_magic::gdle_periodic_damage(
                    p[2] as u32,
                    p[0] != 0.,
                    p[3] as u32,
                    50,
                    p[1] != 0.,
                    p[4]
                )
                .unwrap(),
                p[5] as u32,
                "{row}"
            );
            continue;
        }
        if let Some(rest) = row.strip_prefix("formula,") {
            let p: Vec<u32> = rest.split(',').map(|s| s.parse().unwrap()).collect();
            assert_eq!(bace_magic::spell_formula_level(&[p[0]]), p[1]);
            continue;
        }
        let direct = row.starts_with("direct,");
        let values = row.strip_prefix("direct,").unwrap_or(row);
        let p: Vec<f64> = values.split(',').map(|s| s.parse().unwrap()).collect();
        let mut a = MagicDamageProfile::neutral(p[0] != 0.);
        let mut d = MagicDamageProfile::neutral(p[1] != 0.);
        a.ratings.damage = 20;
        a.ratings.critical_damage = 5;
        d.ratings.resistance = 10;
        a.sneak = PhysicalSkill {
            advancement: 3,
            base: 200,
            current: 200,
        };
        a.deception = PhysicalSkill {
            advancement: 3,
            base: 300,
            current: 300,
        };
        d.assess_person = PhysicalSkill {
            advancement: 2,
            base: 150,
            current: 150,
        };
        d.creature_type = 9;
        match p[6] as u32 {
            1 => {
                d.base_strength = 300;
                d.base_endurance = 200;
                d.resistances[4].quality.decreasing = 0.8;
                d.resistances[4].quality.increasing = 1.5;
            }
            2 => {
                d.resistances[4].quality.raw = 0.;
                d.critical_defense = true;
            }
            3 => {
                d.shield = Some((
                    PhysicalSkill {
                        advancement: 3,
                        base: 300,
                        current: 300,
                    },
                    0.25,
                ));
                d.magic_defense = PhysicalSkill {
                    advancement: 3,
                    base: 600,
                    current: 600,
                };
                d.augmentation_family = true;
                d.resistances[4].augmentation = 2;
            }
            4 => {
                d.missile_absorption = true;
                d.magic_defense = PhysicalSkill {
                    advancement: 2,
                    base: 400,
                    current: 400,
                };
                d.resistances[4].quality.decreasing = 0.6;
            }
            _ => {}
        }
        if p[5] != 0. {
            a.wand = Some(MagicWand {
                entity: 10,
                revision: 0,
                damage_type: 16,
                elemental_modifier: 1.2,
                elemental_present: true,
                inherit_wielder: true,
                imbues: if p[5] == 2. { 3 | 128 } else { 0 },
                biting: 0.3,
                double_enchant_biting: true,
                crushing: 0.2,
                double_enchant_crushing: true,
                slayer_type: 9,
                slayer_bonus: 2.,
                resistance_cleaving: None,
                ignore_magic_resistance: false,
            });
        }
        if direct {
            d.resistances[8] = d.resistances[4];
        }
        let input = MagicDamageInput {
            source: &a,
            target: &d,
            school: if p[4] != 0. || direct {
                MagicSchool::Life
            } else {
                MagicSchool::War
            },
            skill: p[2] as u32,
            formula_level: 4,
            damage_type: if direct { 128 } else { 16 },
            minimum: 20,
            maximum: 60,
            life_damage: (p[4] != 0.).then_some(f64::from(30.0_f32 * 1.2)),
            projectile: !direct,
            target_in_combat: true,
            target_angle_degrees: 180.,
            rolls: MagicDamageRolls {
                variance: 0.25,
                critical: if p[3] != 0. { 0. } else { 0.9 },
                critical_defense: 0.01,
                sneak: 0.01,
            },
        };
        let result = magic_damage_before_mitigation(&input).unwrap();
        assert_eq!(result.rating, p[8] as i32, "rating {row}");
        assert_eq!(
            (result.critical, result.critical_defended, result.sneak),
            (p[10] != 0., p[11] != 0., p[12] != 0.),
            "conditions {row}"
        );
        assert!(
            (result.before_rating * f64::from(p[9] as f32) - p[7]).abs() < 0.0001,
            "before {row}: {}",
            result.before_rating
        );
        // Recorded original negative rating is intentionally passed here; the
        // simulation composes the independently qualified corrected helper.
        let damage = magic_damage_after_mitigation(&input, result, p[9] as f32).unwrap();
        assert_eq!(damage, p[13] as u32, "damage {row}");
    }
}

// ACE 47edade3 Creature_Rating, including XP ranks and Luminance rating points.
#[test]
fn augmentation_ratings_stack_and_reject_unrepresentable_input() {
    let r = bace_magic::magic_ratings(&[
        (307, 5),
        (298, 1),
        (299, 1),
        (309, 1),
        (310, 1),
        (333, 15),
        (334, 14),
        (335, 10),
        (336, 9),
    ])
    .unwrap();
    assert_eq!(
        (
            r.damage,
            r.resistance,
            r.critical_damage,
            r.critical_resistance,
            r.critical_chance
        ),
        (23, 17, 13, 9, 1)
    );
    assert!(bace_magic::magic_ratings(&[(299, i32::MAX)]).is_err());
}
