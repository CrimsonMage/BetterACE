use bace_combat::physical::*;
use bace_gameplay_api::weapon_combat::*;

#[path = "physical/armor_bypass.rs"]
mod armor_bypass;
#[path = "physical/evasion.rs"]
mod evasion;
#[path = "physical/shield.rs"]
mod shield;
#[path = "physical/stance.rs"]
mod stance;

#[test]
fn ace_player_stamina_table_and_endurance_costs() {
    // Literal pinned ACE StaminaTable.cs denominations, Player_Melee/Missile
    // 0.33/0.66 bands, and Player_Combat.GetStaminaMod. These differ from the
    // GDLE quadratic/burden-divisor implementation previously used here.
    for (power, burden, endurance, expected) in [
        (0.00, 699, 50, 1),
        (0.00, 1600, 50, 2),
        (0.00, 2300, 50, 2),
        (0.33, 1200, 50, 2),
        (0.66, 1200, 50, 4),
        (1.00, 1600, 50, 6),
        (1.00, 1600, 290, 3),
        (1.00, 1200, 170, 3),
    ] {
        for kind in [PhysicalKind::Melee, PhysicalKind::Missile] {
            assert_eq!(
                attack_stamina(AttackStaminaInput {
                    kind,
                    player: true,
                    base_endurance: endurance,
                    weapon_burden: burden,
                    shield_burden: 0,
                    shield_placement: false,
                    power,
                    roll: 0.5,
                })
                .unwrap(),
                expected,
                "power {power}, burden {burden}, endurance {endurance}"
            );
        }
    }
    assert_eq!(
        attack_stamina(AttackStaminaInput {
            kind: PhysicalKind::Melee,
            player: false,
            base_endurance: 50,
            weapon_burden: 1600,
            shield_burden: 0,
            shield_placement: false,
            power: 1.0,
            roll: 0.5,
        })
        .unwrap(),
        0
    );
}

#[test]
fn ace_player_defense_stamina_respects_combat_mode_and_evasion() {
    // Player_Combat.OnEvade/OnDamage spend one only in combat. Trained evade
    // uses the pinned quadratic chance capped at 0.75; a hit always spends one.
    assert_eq!(defense_stamina(true, false, false, 0, 50, 0.5), Ok(0));
    assert_eq!(defense_stamina(true, false, true, 2, 300, 0.9), Ok(0));
    assert_eq!(defense_stamina(false, true, false, 0, 50, 0.5), Ok(0));
    assert_eq!(defense_stamina(true, true, true, 0, 300, 0.1), Ok(1));
    assert_eq!(defense_stamina(true, true, false, 2, 300, 0.1), Ok(1));
    assert_eq!(defense_stamina(true, true, true, 2, 300, 0.74), Ok(0));
    assert_eq!(defense_stamina(true, true, true, 2, 300, 0.75), Ok(1));
}
fn prepared(player: bool) -> PhysicalCombatProfile {
    let weapon = PhysicalWeapon {
        entity: if player { 100 } else { 200 },
        revision: 1,
        style: 2,
        attack_type: 6,
        damage_type: 3,
        damage: 20.0,
        variance: 0.0,
        skill: 44,
        attack_time: 0,
        encumbrance: 0,
        offense: 1.0,
        imbues: 0,
        biting: 0.0,
        crushing: 0.0,
        slayer_type: 0,
        slayer_bonus: 0.0,
        cleave_targets: 1,
        ignore_magic_armor: false,
        ignore_magic_resistance: false,
        armor_cleaving: None,
        resistance_cleaving: None,
        proc_spell: None,
        proc_chance: 0.0,
    };
    let armor = PhysicalBodyDefense {
        part: 0,
        hit_weights: [1.0; 12],
        armor: [quality(0.0); 8],
    };
    PhysicalCombatProfile {
        innate_armor_cleaving: None,
        equipment: vec![PhysicalEquipmentStamp {
            entity: if player { 100 } else { 200 },
            revision: 1,
            location: 0x100000,
        }],
        revision: 1,
        content_hash: [7; 32],
        player,
        creature_type: 1,
        pk: PkStatus::Npk,
        attackable: true,
        immune: false,
        lifestone_protected: false,
        style: 0x80000040,
        main: Some(weapon),
        offhand: None,
        launcher: None,
        ammunition: None,
        gloves: None,
        boots: None,
        body_attacks: vec![],
        maneuvers: vec![PhysicalManeuver {
            style: 0x80000040,
            attack_type: 4,
            height: 2,
            minimum_skill: 0,
            motion: 0x10000063,
            duration: 0.2,
            hooks: vec![
                PhysicalAttackHook {
                    seconds: 0.05,
                    part: 0,
                },
                PhysicalAttackHook {
                    seconds: 0.1,
                    part: 0,
                },
            ],
        }],
        skills: vec![
            (
                6,
                PhysicalSkill {
                    advancement: 2,
                    base: 100,
                    current: 100,
                },
            ),
            (
                44,
                PhysicalSkill {
                    advancement: 3,
                    base: 300,
                    current: 300,
                },
            ),
        ],
        strength: 100,
        coordination: 100,
        quickness: 100,
        base_strength: 0,
        base_endurance: 0,
        melee_defense_modifier: 1.0,
        missile_defense_modifier: 1.0,
        armor: vec![armor],
        resistances: [PhysicalResistance {
            quality: quality(1.0),
            augmentation: 0,
        }; 8],
        shield_encumbrance: 0,
        shield_placement: true,
        armor_layers: vec![],
        ignore_shield: 0.0,
        shield: None,
        shield_skill: PhysicalSkill {
            advancement: 0,
            base: 0,
            current: 0,
        },
        ratings: PhysicalRatings::default(),
        critical_defense: false,
        range: 3.0,
        height: 1.0,
        missile: None,
    }
}
#[test]
fn unchanged_gdle_setup_and_scalar_methods_match_independent_vectors() {
    for line in include_str!("fixtures/physical.csv")
        .lines()
        .filter(|l| !l.starts_with('#'))
    {
        let c: Vec<_> = line.split(',').collect();
        match c[0] {
            "maneuver" => {
                let style = c[1].parse().unwrap();
                let attack = c[2].parse().unwrap();
                let height = c[3].parse().unwrap();
                let power = c[4].parse().unwrap();
                let available = c[5] == "1";
                let mut p = prepared(true);
                p.style = style;
                p.main.as_mut().unwrap().attack_type = attack;
                p.main.as_mut().unwrap().style = if attack == 1 { 1 } else { 2 };
                p.offhand = p.main.clone();
                p.skills.push((
                    49,
                    PhysicalSkill {
                        advancement: 3,
                        base: 300,
                        current: 300,
                    },
                ));
                p.maneuvers.clear();
                let types = [
                    1, 2, 4, 6, 8, 0x10, 0x19, 0x20, 0x40, 0x80, 0x100, 0xa0, 0x140, 0x200, 0x400,
                    0x800, 0x1000, 0x2000, 0x4000,
                ];
                for t in types {
                    p.maneuvers.push(PhysicalManeuver {
                        style: if available { style } else { 0 },
                        attack_type: t,
                        height,
                        minimum_skill: 0,
                        motion: 0x10001000 + t,
                        duration: 1.0,
                        hooks: vec![PhysicalAttackHook {
                            seconds: 0.1,
                            part: 0,
                        }],
                    });
                }
                for motion in [
                    0x10000062, 0x10000063, 0x10000064, 0x10000065, 0x10000066, 0x10000067,
                    0x10000068, 0x10000069, 0x1000006a, 0x10000186, 0x10000187, 0x10000188,
                    0x10000189, 0x1000018a, 0x1000018b, 0x1000018c, 0x1000018d, 0x1000018e,
                    0x10000ffe,
                ] {
                    p.maneuvers.push(PhysicalManeuver {
                        style: 0,
                        attack_type: 0,
                        height: 0,
                        minimum_skill: 0,
                        motion,
                        duration: 1.0,
                        hooks: vec![PhysicalAttackHook {
                            seconds: 0.1,
                            part: 0,
                        }],
                    });
                }
                let selected = select_melee(&p, height, power, false).unwrap();
                assert_eq!(
                    p.maneuvers[selected.maneuver].motion,
                    c[6].parse::<u32>().unwrap(),
                    "{line}"
                );
                assert_eq!(
                    selected.speed.to_bits(),
                    c[8].parse::<u32>().unwrap(),
                    "{line}"
                );
                if style == 0x80000046 {
                    let selected = select_melee(&p, height, power, true).unwrap();
                    assert_eq!(
                        p.maneuvers[selected.maneuver].motion,
                        c[7].parse::<u32>().unwrap(),
                        "{line}"
                    );
                }
            }
            "imbue" => {
                let value = imbue(
                    c[1].parse().unwrap(),
                    150.0,
                    400.0,
                    c[2].parse().unwrap(),
                    c[3].parse().unwrap(),
                );
                assert_eq!(value, c[4].parse::<f64>().unwrap(), "{line}");
            }
            "rating" => {
                let rating: i32 = c[1].parse().unwrap();
                let fixed = physical_rating_modifier(rating).unwrap();
                if rating >= 0 {
                    assert_eq!(fixed, c[2].parse::<f32>().unwrap());
                } else {
                    assert!(fixed > 0.0 && fixed < 1.0);
                    if rating == -10 {
                        assert!(c[2].parse::<f32>().unwrap() > 1.0);
                    }
                }
            }
            "skill" => assert_eq!(
                bace_combat::skill_chance(c[1].parse().unwrap(), c[2].parse().unwrap()).unwrap(),
                c[3].parse::<f64>().unwrap()
            ),
            _ => panic!("unknown oracle"),
        }
    }
}
#[test]
fn physical_pk_matrix_and_invalid_preparation_fail_closed() {
    for a in [PkStatus::Npk, PkStatus::Pk, PkStatus::PkLite] {
        for b in [PkStatus::Npk, PkStatus::Pk, PkStatus::PkLite] {
            let mut source = prepared(true);
            source.pk = a;
            let mut target = prepared(true);
            target.pk = b;
            assert_eq!(
                physical_permission(&source, &target),
                a == b && a != PkStatus::Npk
            );
        }
    }
    let mut p = prepared(true);
    p.maneuvers[0].hooks[0].seconds = f64::NAN;
    assert!(validate_physical_profile(&p).is_err());
}
#[test]
fn nonattackable_bodyless_creature_has_no_required_armor() {
    let mut profile = prepared(false);
    profile.attackable = false;
    profile.armor.clear();
    profile.maneuvers.clear();
    profile.range = 0.0;
    assert!(validate_physical_profile(&profile).is_ok());
    profile.attackable = true;
    assert!(validate_physical_profile(&profile).is_err());
    profile.attackable = false;
    profile.maneuvers = prepared(false).maneuvers;
    profile.range = 1.0;
    assert!(validate_physical_profile(&profile).is_err());
}
fn rolls() -> PhysicalRolls {
    PhysicalRolls {
        evade: 0.0,
        critical: 0.99,
        variance: 0.5,
        body_part: 0.0,
        attacker_stamina: 0.5,
        defender_stamina: 0.5,
        critical_defense: 0.99,
        sneak: 0.99,
        dirty: 0.0,
        weapon_proc: 0.99,
    }
}
fn hit(
    a: &PhysicalCombatProfile,
    d: &PhysicalCombatProfile,
    power: f32,
    height: u32,
    rolls: PhysicalRolls,
) -> PhysicalImpact {
    let mut selected = select_melee(a, 2, power, false).unwrap();
    selected.maneuver = 0;
    resolve_physical(PhysicalDamageInput {
        pk_override: None,
        rating_override: None,
        attacker: a,
        defender: d,
        selected,
        kind: PhysicalKind::Melee,
        hook_part: 0,
        height,
        original_power: power,
        power,
        target_angle_degrees: 0.0,
        defender_stamina: 100,
        defender_burden_modifier: 1.0,
        defender_pose: Default::default(),
        defender_in_combat: true,
        rolls,
    })
    .unwrap()
}
#[test]
fn gdle_unweighted_player_hit_uses_humanoid_part_and_equipped_coverage() {
    let attacker = prepared(false);
    let mut defender = prepared(true);
    defender.armor[0].part = 5;
    defender.armor[0].hit_weights = [0.0; 12];

    // Pinned WeenieObject.cpp GetRandomBodyPartByDamageQuadrant uses these
    // low, medium and high partitions with one draw.
    for (height, roll, expected_part) in [
        (1, 0.0, 6),
        (1, 0.25, 7),
        (1, 0.9, 8),
        (2, 0.0, 1),
        (2, 0.2, 2),
        (2, 0.35, 3),
        (2, 0.5, 4),
        (2, 0.8, 5),
        (2, 0.95, 6),
        (3, 0.0, 0),
        (3, 0.5, 1),
        (3, 0.95, 3),
    ] {
        let impact = hit(
            &attacker,
            &defender,
            0.5,
            height,
            PhysicalRolls {
                body_part: roll,
                ..rolls()
            },
        );
        assert_eq!(impact.body_part, expected_part);
        assert!(impact.damage > 0);
    }
    let unarmored = hit(&attacker, &defender, 0.5, 2, rolls());
    defender.armor_layers.push(PhysicalArmorLayer {
        armor: quality(190.0 / 3.0),
        modifiers: [quality(1.0); 8],
        clothing: true,
        coverage: 0x200,
        shield: false,
    });
    let chest = hit(&attacker, &defender, 0.5, 2, rolls());
    let abdomen = hit(
        &attacker,
        &defender,
        0.5,
        2,
        PhysicalRolls {
            body_part: 0.2,
            ..rolls()
        },
    );
    assert_eq!(chest.body_part, 1);
    assert!(chest.damage < unarmored.damage);
    assert_eq!(abdomen.body_part, 2);
    assert_eq!(abdomen.damage, unarmored.damage);

    let mut authored_creature = prepared(false);
    authored_creature.armor[0].part = 16;
    let authored_hit = hit(&prepared(true), &authored_creature, 0.5, 2, rolls());
    assert_eq!(authored_hit.body_part, 16);
}

#[test]
fn gdle_negative_physical_damage_finishes_as_zero() {
    let mut attacker = prepared(false);
    // The authored Academy Sparring Golem has Strength and Coordination 1.
    // Its negative GDLE attribute bonus can exceed the positive base damage.
    attacker.strength = 1;
    attacker.coordination = 1;
    let impact = hit(&attacker, &prepared(true), 0.5, 2, rolls());
    assert!(!impact.evaded);
    assert_eq!(impact.damage, 0);
}

#[test]
fn shield_multistrike_thrust_preserves_pierce_even_at_high_power() {
    let mut a = prepared(true);
    a.main.as_mut().unwrap().attack_type = 0xa0;
    a.maneuvers[0].attack_type = 0x80;
    a.maneuvers[0].motion = 0x10000125;
    let d = prepared(false);
    assert_eq!(hit(&a, &d, 1.0, 2, rolls()).damage_type, 2);
    a.maneuvers[0].motion = 0x10000063;
    assert_eq!(hit(&a, &d, 1.0, 2, rolls()).damage_type, 1);
}
#[test]
fn defense_never_amplifies_and_critical_removes_recklessness() {
    let mut a = prepared(true);
    a.skills.push((
        50,
        PhysicalSkill {
            advancement: 3,
            base: 300,
            current: 300,
        },
    ));
    let mut d = prepared(false);
    let normal = hit(&a, &d, 0.5, 2, rolls());
    assert_eq!(normal.attacker_reckless_rating, 20);
    d.ratings.resistance = 50;
    assert!(hit(&a, &d, 0.5, 2, rolls()).damage < normal.damage);
    let mut r = rolls();
    r.critical = 0.0;
    let critical = hit(&a, &d, 0.5, 2, r);
    assert!(critical.critical);
    assert_eq!(critical.attacker_reckless_rating, 0);
    assert_eq!(critical.attack_conditions & 2, 0);
    for p in [0.1, 0.9] {
        assert_eq!(hit(&a, &d, p, 2, rolls()).attacker_reckless_rating, 0);
    }
}
#[test]
fn gdle_dirty_fighting_high_medium_low_and_evasion_are_actual_impacts() {
    let mut a = prepared(true);
    a.skills.push((
        52,
        PhysicalSkill {
            advancement: 3,
            base: 300,
            current: 300,
        },
    ));
    let mut d = prepared(false);
    assert_eq!(hit(&a, &d, 0.5, 1, rolls()).dirty_spells, [5938, 5941]);
    assert_eq!(hit(&a, &d, 0.5, 2, rolls()).dirty_spells, [5939, 0]);
    assert_eq!(hit(&a, &d, 0.5, 3, rolls()).dirty_spells, [5940, 0]);
    d.skills[0].1.current = 1000;
    let mut r = rolls();
    r.evade = 0.999;
    let miss = hit(&a, &d, 0.5, 1, r);
    assert!(miss.evaded);
    assert_eq!(miss.damage, 0);
    assert_eq!(miss.dirty_count, 0);
}

fn quality(raw: f64) -> PhysicalQuality {
    PhysicalQuality {
        raw,
        increasing: 1.0,
        decreasing: 1.0,
        additive_increasing: 0.0,
        additive_decreasing: 0.0,
    }
}

#[test]
fn untrusted_power_and_original_power_are_bounded_at_selection_and_impact() {
    let a = prepared(true);
    let d = prepared(false);
    let selected = select_melee(&a, 2, 0.5, false).unwrap();
    for invalid in [
        f32::from_bits(0x3f800001),
        -f32::from_bits(1),
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
    ] {
        assert_eq!(
            select_melee(&a, 2, invalid, false),
            Err(PhysicalError::InvalidInput)
        );
        for original in [false, true] {
            let result = resolve_physical(PhysicalDamageInput {
                attacker: &a,
                defender: &d,
                pk_override: None,
                rating_override: None,
                selected,
                kind: PhysicalKind::Melee,
                hook_part: 0,
                height: 2,
                original_power: if original { invalid } else { 0.5 },
                power: if original { 0.5 } else { invalid },
                target_angle_degrees: 0.0,
                defender_stamina: 100,
                defender_burden_modifier: 1.0,
                defender_pose: Default::default(),
                defender_in_combat: true,
                rolls: rolls(),
            });
            assert_eq!(result, Err(PhysicalError::InvalidInput));
        }
    }
}

#[test]
fn proc_phase_cannot_reroll_contact_but_can_change_target_mitigation() {
    let a = prepared(true);
    let d = prepared(false);
    let selected = select_melee(&a, 2, 0.5, false).unwrap();
    let input = PhysicalDamageInput {
        pk_override: None,
        rating_override: None,
        attacker: &a,
        defender: &d,
        selected,
        kind: PhysicalKind::Melee,
        hook_part: 0,
        height: 2,
        original_power: 0.5,
        power: 0.5,
        target_angle_degrees: 0.0,
        defender_stamina: 100,
        defender_burden_modifier: 1.0,
        defender_pose: Default::default(),
        defender_in_combat: true,
        rolls: rolls(),
    };
    let contact = prepare_physical_contact(input).unwrap();
    let before = finish_physical_contact(input, contact).unwrap();
    let mut buffed = a.clone();
    buffed.main.as_mut().unwrap().damage *= 100.0;
    buffed.main.as_mut().unwrap().biting = 1.0;
    let mut protected = d.clone();
    protected.skills[0].1.current = 100000;
    protected.armor[0].armor = [quality(190.0 / 3.0); 8];
    let after = finish_physical_contact(
        PhysicalDamageInput {
            attacker: &buffed,
            defender: &protected,
            ..input
        },
        contact,
    )
    .unwrap();
    assert!(!after.evaded);
    assert_eq!(after.critical, before.critical);
    assert!(after.damage < before.damage);
    assert!(after.damage >= before.damage / 2);
}

// GDLE 353cbab5, MeleeAttackEventData::CalculateAtt. The product of
// 300 and 1.05f is exactly 315f. Widening the operands first loses a point.
#[test]
fn melee_offense_and_defense_change_the_evasion_threshold() {
    let mut attacker = prepared(true);
    let mut defender = prepared(false);
    defender.skills[0].1.current = 300;
    let contact = PhysicalRolls {
        evade: 0.5,
        ..rolls()
    };
    assert!(!hit(&attacker, &defender, 0.5, 2, contact).evaded);
    defender.melee_defense_modifier = 1.05;
    assert!(hit(&attacker, &defender, 0.5, 2, contact).evaded);
    attacker.main.as_mut().unwrap().offense = f64::from(1.05_f32);
    assert_eq!(
        select_melee(&attacker, 2, 0.5, false).unwrap().skill_level,
        315
    );
    assert!(!hit(&attacker, &defender, 0.5, 2, contact).evaded);
}

#[test]
fn gdle_melee_damage_range_uses_weapon_variance_and_full_damage_on_crit() {
    let mut attacker = prepared(true);
    let defender = prepared(false);
    // Hollow with strength 55 isolates the base roll from attribute scaling.
    attacker.strength = 55;
    let weapon = attacker.main.as_mut().unwrap();
    weapon.ignore_magic_armor = true;
    weapon.variance = 0.5;
    for (variance, critical, expected) in [
        (0.0, 0.99, 20),
        (0.5, 0.99, 15),
        (0.99999994, 0.99, 10),
        (0.99999994, 0., 40),
    ] {
        let impact = hit(
            &attacker,
            &defender,
            0.5,
            2,
            PhysicalRolls {
                variance,
                critical,
                ..rolls()
            },
        );
        assert_eq!(impact.damage, expected);
    }
    attacker.main.as_mut().unwrap().variance = 1.01;
    assert!(validate_physical_profile(&attacker).is_err());
}

#[test]
fn burden_reduces_effective_evasion_without_spending_stamina() {
    let a = prepared(true);
    let mut d = prepared(false);
    let selected = select_melee(&a, 2, 0.5, false).unwrap();
    let defense = d.skills.iter_mut().find(|(id, _)| *id == 6).unwrap();
    defense.1.current = selected.skill_level;
    let input = PhysicalDamageInput {
        pk_override: None,
        rating_override: None,
        attacker: &a,
        defender: &d,
        selected,
        kind: PhysicalKind::Melee,
        hook_part: 0,
        height: 2,
        original_power: 0.5,
        power: 0.5,
        target_angle_degrees: 0.0,
        defender_stamina: 100,
        defender_burden_modifier: 1.0,
        defender_pose: Default::default(),
        defender_in_combat: false,
        rolls: PhysicalRolls {
            evade: 0.75,
            ..rolls()
        },
    };
    assert!(resolve_physical(input).unwrap().evaded);
    assert!(
        !resolve_physical(PhysicalDamageInput {
            defender_burden_modifier: 0.0,
            ..input
        })
        .unwrap()
        .evaded
    );
}

#[test]
fn missile_accuracy_changes_gdle_evasion_check() {
    let mut a = prepared(true);
    a.launcher = a.main.clone();
    a.missile = Some(PhysicalMissileSpec {
        ammunition_count: 1,
        speed: 20.0,
        radius: 0.1,
        gravity: false,
        tracking: false,
        attack_motion: 0x4000001e,
        launch_seconds: 0.0,
        duration_seconds: 0.5,
        damage_modifier: 1.0,
    });
    let mut d = prepared(false);
    d.skills.retain(|(id, _)| *id != 7);
    d.skills.push((
        7,
        PhysicalSkill {
            advancement: 2,
            base: 200,
            current: 200,
        },
    ));
    d.skills.sort_by_key(|(id, _)| *id);
    let mut selected = select_melee(&a, 2, 0.5, false).unwrap();
    selected.skill_level = 200;
    let input = PhysicalDamageInput {
        pk_override: None,
        rating_override: None,
        attacker: &a,
        defender: &d,
        selected,
        kind: PhysicalKind::Missile,
        hook_part: 0,
        height: 2,
        original_power: 0.0,
        power: 0.0,
        target_angle_degrees: 0.0,
        defender_stamina: 100,
        defender_burden_modifier: 1.0,
        defender_pose: Default::default(),
        defender_in_combat: true,
        rolls: PhysicalRolls {
            evade: 0.5,
            ..rolls()
        },
    };
    assert!(resolve_physical(input).unwrap().evaded);
    assert!(
        !resolve_physical(PhysicalDamageInput {
            original_power: 1.0,
            power: 1.0,
            ..input
        })
        .unwrap()
        .evaded
    );
}

// ACE Creature.GetCritRating + WorldObject.GetWeaponCriticalChance add one
// percentage point for Eye of the Remorseless, independent of critical damage.
#[test]
fn critical_expertise_crosses_the_one_percent_boundary() {
    let mut a = prepared(true);
    let target = prepared(false);
    let mut draw = rolls();
    draw.critical = 0.105;
    assert!(!hit(&a, &target, 0.5, 2, draw).critical);
    a.ratings.critical_chance = 1;
    assert!(hit(&a, &target, 0.5, 2, draw).critical);
    draw.critical = 0.111;
    assert!(!hit(&a, &target, 0.5, 2, draw).critical);
}

// ACE 47edade3 Player_Combat.GetCurrentWeaponSkill limits only the offhand
// to the lower of Dual Wield and that hand's actual weapon skill.
#[test]
fn dual_wield_uses_each_weapon_and_caps_only_the_offhand_skill() {
    let mut player = prepared(true);
    player.style = 0x8000_0046;
    player.maneuvers[0].style = player.style;
    let mut secondary = player.main.clone().unwrap();
    secondary.entity = 102;
    secondary.skill = 45;
    secondary.attack_time = 70;
    player.offhand = Some(secondary);
    player.skills.extend([
        (
            45,
            PhysicalSkill {
                advancement: 2,
                base: 230,
                current: 230,
            },
        ),
        (
            49,
            PhysicalSkill {
                advancement: 2,
                base: 175,
                current: 175,
            },
        ),
    ]);
    let mut secondary = player.maneuvers[0].clone();
    secondary.attack_type = 0x400;
    secondary.motion = 0x1000_0187;
    player.maneuvers.push(secondary);
    for (dual, skill, expected) in [(175, 49, 175), (230, 45, 230), (290, 45, 230)] {
        player.skills.last_mut().unwrap().1.current = dual;
        let main = select_melee(&player, 2, 0.5, false).unwrap();
        let off = select_melee(&player, 2, 0.5, true).unwrap();
        assert_eq!(
            (main.hand, main.skill, main.skill_level),
            (PhysicalHand::Main, 44, 300)
        );
        assert_eq!(
            (off.hand, off.skill, off.skill_level),
            (PhysicalHand::Offhand, skill, expected)
        );
        assert!(off.speed < main.speed);
    }
}
