use bace_combat::preparation::*;
use bace_content::{BodyPart, Property, WeenieV1};
use bace_gameplay_api::weapon_combat::*;
use std::sync::Arc;

#[test]
fn cleaving_uses_the_highest_formula_level_and_survives_refresh() {
    let mut src = source();
    let w = Arc::make_mut(&mut src.equipment[0].weenie);
    assert_eq!(armor_cleaving_level(w, |_| None), Ok(None));
    w.properties.floats.push(Property {
        id: 155,
        value: 1.25,
    });
    assert_eq!(armor_cleaving_level(w, |_| None), Ok(Some(0)));
    w.properties.spell_book = [10, 11, 12].map(|id| Property { id, value: 1.0 }).to_vec();
    assert!(armor_cleaving_level(w, |_| None).is_err());
    assert!(armor_cleaving_level(w, |_| Some(9)).is_err());
    let level = armor_cleaving_level(w, |id| Some(if id == 11 { 7 } else { 2 })).unwrap();
    assert_eq!(level, Some(7));
    Arc::make_mut(&mut src.profile)
        .main
        .as_mut()
        .unwrap()
        .armor_cleaving = level;
    let next = refresh_physical_from_source(&src, &src.profile, &[]).unwrap();
    assert_eq!(next.main.unwrap().armor_cleaving, Some(7));
}

fn source() -> PreparedPhysicalRefreshSource {
    let mut actor = WeenieV1 {
        schema_version: 1,
        weenie_id: 1,
        class_name: "owner".into(),
        weenie_type: 1,
        last_modified: None,
        properties: Default::default(),
    };
    actor.properties.ints = vec![Property { id: 307, value: 5 }];
    actor.properties.body_parts = vec![Property {
        id: 0,
        value: BodyPart {
            d_type: 4,
            d_val: 3,
            d_var: 0.2,
            llf: 1.,
            llb: 1.,
            lrf: 1.,
            lrb: 1.,
            mlf: 1.,
            mlb: 1.,
            mrf: 1.,
            mrb: 1.,
            hlf: 1.,
            hlb: 1.,
            hrf: 1.,
            hrb: 1.,
            ..Default::default()
        },
    }];
    let mut weapon = WeenieV1 {
        schema_version: 1,
        weenie_id: 2,
        class_name: "weapon".into(),
        weenie_type: 6,
        last_modified: None,
        properties: Default::default(),
    };
    weapon.properties.ints = vec![
        Property { id: 44, value: 20 },
        Property { id: 45, value: 4 },
        Property { id: 46, value: 2 },
        Property { id: 47, value: 4 },
        Property { id: 48, value: 44 },
    ];
    weapon.properties.floats = vec![Property { id: 62, value: 1.0 }];
    let actor = Arc::new(actor);
    let weapon = Arc::new(weapon);
    let skills = vec![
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
    ];
    let profile = prepare_physical(PhysicalPreparation {
        actor: 1,
        revision: 1,
        content_hash: [7; 32],
        player: true,
        weenie: &actor,
        equipment: &[PhysicalEquipment {
            entity: 100,
            revision: 1,
            location: 0x100000,
            weenie: &weapon,
        }],
        skills: &skills,
        attributes: [100; 6],
        base_attributes: [100; 6],
        qualities: &[],
        enchantments_complete: true,
        maneuvers: vec![PhysicalManeuver {
            style: 0x80000040,
            attack_type: 4,
            height: 2,
            minimum_skill: 0,
            motion: 0x10000063,
            duration: 0.2,
            hooks: vec![PhysicalAttackHook {
                seconds: 0.1,
                part: 0,
            }],
        }],
        height: 1.8,
        missile: None,
        melee_defense_modifier: 1.0,
        missile_defense_modifier: 1.0,
    })
    .unwrap();
    PreparedPhysicalRefreshSource {
        actor: 1,
        weenie: actor,
        equipment: vec![PhysicalEquipmentSource {
            entity: 100,
            revision: 1,
            location: 0x100000,
            weenie: weapon,
        }],
        qualities: vec![],
        profile: Arc::new(profile),
    }
}
fn projection(
    entity: u32,
    family: PhysicalQualityFamily,
    stat: u32,
    raw: f64,
    value: f64,
) -> PhysicalQualityProjection {
    PhysicalQualityProjection {
        entity,
        family,
        stat,
        part: None,
        details: PhysicalQuality {
            raw,
            increasing: 1.0,
            decreasing: 1.0,
            additive_increasing: value - raw,
            additive_decreasing: 0.0,
        },
        value,
    }
}
#[test]
fn registry_refresh_rebuilds_raw_weapon_and_ratings_without_compounding() {
    let source = source();
    let projections = [
        projection(100, PhysicalQualityFamily::Int, 44, 20.0, 30.0),
        projection(100, PhysicalQualityFamily::Float, 62, 1.0, 1.2),
        projection(1, PhysicalQualityFamily::Int, 307, 5.0, 15.0),
    ];
    let buffed = refresh_physical_from_source(&source, &source.profile, &projections).unwrap();
    assert_eq!(buffed.main.as_ref().unwrap().damage, 30.0);
    assert_eq!(buffed.main.as_ref().unwrap().offense, 1.2);
    assert_eq!(buffed.ratings.damage, 15);
    let refreshed = refresh_physical_from_source(&source, &buffed, &projections).unwrap();
    assert_eq!(refreshed, buffed);
    let expired = refresh_physical_from_source(&source, &buffed, &[]).unwrap();
    assert_eq!(expired.main.as_ref().unwrap().damage, 20.0);
    assert_eq!(expired.main.as_ref().unwrap().offense, 1.0);
    assert_eq!(expired.ratings.damage, 5);
    assert_eq!(expired.equipment, source.profile.equipment);
}
// GDLE 353cbab5, WeenieObject::GetAttackTime/GetOffenseMod/GetMeleeDefenseMod,
// Monster::GetMeleeDefenseModUsingWielded and MeleeAttackEventData::Setup.
#[test]
fn weapon_bonuses_refresh_without_stacking_and_expire_to_raw_equipment() {
    use PhysicalQualityFamily::{Float, Int};
    let mut source = source();
    Arc::make_mut(&mut source.profile).maneuvers[0].style = 0x8000003e;
    let weapon = Arc::make_mut(&mut source.equipment[0].weenie);
    weapon.properties.ints.extend([
        Property { id: 49, value: 50 },
        Property {
            id: 304,
            value: 0x400,
        },
    ]);
    weapon.properties.floats.clear();
    let projections = [
        projection(100, Float, 29, 1.0, 1.125),
        projection(100, Float, 62, 1.0, 1.125),
        projection(100, Int, 49, 50.0, 40.0),
        projection(100, Int, 44, 20.0, 30.0),
        projection(1, Int, 360, 0.0, 5.0),
        projection(1, Int, 361, 0.0, -20.0),
        projection(1, Float, 168, 0.0, 0.125),
        projection(1, Float, 169, 0.0, 0.25),
    ];
    let buffed = refresh_physical_from_source(&source, &source.profile, &projections).unwrap();
    let main = buffed.main.as_ref().unwrap();
    assert_eq!(
        (main.damage, main.attack_time, main.offense),
        (35., 20, 1.25)
    );
    assert_eq!(buffed.melee_defense_modifier, 1.385);
    let swing = bace_combat::physical::select_melee(&buffed, 2, 0.5, false).unwrap();
    assert_eq!(swing.speed, 1.3928572);
    assert_eq!(swing.skill_level, 375);
    assert_eq!(buffed.skills[1].1.base, 300);
    assert_eq!(
        refresh_physical_from_source(&source, &buffed, &projections).unwrap(),
        buffed
    );
    let expired = refresh_physical_from_source(&source, &buffed, &[]).unwrap();
    let main = expired.main.unwrap();
    assert_eq!((main.damage, main.attack_time, main.offense), (20., 50, 1.));
    assert_eq!(expired.melee_defense_modifier, 1.01);

    Arc::make_mut(&mut source.equipment[0].weenie)
        .properties
        .ints
        .push(Property {
            id: 36,
            value: 9999,
        });
    let resistant = refresh_physical_from_source(&source, &buffed, &projections).unwrap();
    let main = resistant.main.unwrap();
    assert_eq!(
        (main.damage, main.attack_time, main.offense),
        (30., 40, 1.125)
    );
    assert_eq!(resistant.melee_defense_modifier, 1.135);
}

#[test]
fn monsters_take_the_better_hand_and_count_each_defense_imbue_once() {
    use PhysicalQualityFamily::Float;
    let mut source = source();
    let mut second = source.equipment[0].clone();
    second.entity = 101;
    second.location = 0x200000;
    Arc::make_mut(&mut second.weenie).properties.ints.extend([
        Property {
            id: 179,
            value: 0x400,
        },
        Property {
            id: 306,
            value: 0x400,
        },
    ]);
    source.equipment.push(second);
    let profile = Arc::make_mut(&mut source.profile);
    profile.player = false;
    profile.equipment.push(PhysicalEquipmentStamp {
        entity: 101,
        revision: 1,
        location: 0x200000,
    });
    let projections = [
        projection(1, Float, 29, 0., 0.125),
        projection(1, Float, 169, 0., 0.5),
        projection(100, Float, 29, 1., 1.125),
        projection(101, Float, 29, 1., 1.25),
    ];
    let updated = refresh_physical_from_source(&source, &source.profile, &projections).unwrap();
    assert_eq!(updated.melee_defense_modifier, 1.385);
}

// GDLE 353cbab5 Ammunition.cpp:167-199, WeenieObject::GetAttackDamage and
// PhatSDK/GameEnums.h BASE_DAMAGE_TYPE. Use a hollow launcher at attribute
// 55 to isolate pre-variance damage from the attribute formula.
#[test]
fn base_damage_ammo_inherits_launcher_type_and_truncates_before_variance() {
    use PhysicalQualityFamily::Float;
    use bace_combat::physical::{PhysicalDamageInput, SelectedPhysicalAttack, resolve_physical};
    let mut source = source();
    let mut ammo = source.equipment[0].clone();
    ammo.location = 0x800000;
    ammo.entity = 101;
    let arrow = Arc::make_mut(&mut ammo.weenie);
    arrow.properties.ints = vec![
        Property { id: 44, value: 17 },
        Property {
            id: 45,
            value: 0x10000000,
        },
    ];
    arrow.properties.floats = vec![Property { id: 22, value: 0.5 }];
    source.equipment[0].location = 0x400000;
    let launcher = Arc::make_mut(&mut source.equipment[0].weenie);
    launcher
        .properties
        .ints
        .iter_mut()
        .find(|p| p.id == 46)
        .unwrap()
        .value = 0x10;
    launcher
        .properties
        .ints
        .push(Property { id: 204, value: 3 });
    launcher.properties.bools.push(Property {
        id: 66,
        value: true,
    });
    launcher.properties.floats.push(Property {
        id: 63,
        value: 1.25,
    });
    source.equipment.push(ammo);
    let profile = Arc::make_mut(&mut source.profile);
    profile.strength = 55;
    profile.coordination = 55;
    profile.equipment[0].location = 0x400000;
    profile.equipment.push(PhysicalEquipmentStamp {
        entity: 101,
        revision: 1,
        location: 0x800000,
    });
    profile.missile = Some(PhysicalMissileSpec {
        ammunition_count: 1,
        speed: 20.,
        radius: 0.1,
        gravity: true,
        tracking: false,
        attack_motion: 0x4000001e,
        launch_seconds: 0.,
        duration_seconds: 0.5,
        damage_modifier: 1.25,
    });
    let mut defender = profile.clone();
    defender.player = false;
    let attacker = refresh_physical_from_source(
        &source,
        &source.profile,
        &[projection(100, Float, 63, 1.25, 1.265)],
    )
    .unwrap();
    assert_eq!(attacker.ammunition.as_ref().unwrap().damage, 40.);
    for (variance, critical, expected) in [(0., 0.99, 50), (0.99999994, 0.99, 25), (0.5, 0., 100)] {
        let impact = resolve_physical(PhysicalDamageInput {
            attacker: &attacker,
            defender: &defender,
            selected: SelectedPhysicalAttack {
                hand: PhysicalHand::Main,
                maneuver: 0,
                attack_type: 0,
                skill: 47,
                skill_level: 300,
                speed: 1.,
            },
            kind: PhysicalKind::Missile,
            pk_override: None,
            rating_override: Some(Default::default()),
            hook_part: 0,
            height: 2,
            original_power: 0.5,
            power: 0.5,
            target_angle_degrees: 0.,
            defender_stamina: 100,
            defender_burden_modifier: 1.,
            defender_pose: Default::default(),
            defender_in_combat: true,
            rolls: PhysicalRolls {
                evade: 0.,
                critical,
                variance,
                body_part: 0.,
                attacker_stamina: 0.5,
                defender_stamina: 0.5,
                critical_defense: 0.99,
                sneak: 0.99,
                dirty: 0.,
                weapon_proc: 0.99,
            },
        })
        .unwrap();
        assert_eq!((impact.damage_type, impact.damage), (4, expected));
    }
}

#[test]
fn stale_equipment_sources_and_nonfinite_registry_values_are_rejected() {
    let source = source();
    let mut current = (*source.profile).clone();
    current.equipment[0].revision = 2;
    assert!(refresh_physical_from_source(&source, &current, &[]).is_err());
    let value = projection(100, PhysicalQualityFamily::Int, 44, 20.0, f64::NAN);
    assert!(refresh_physical_from_source(&source, &source.profile, &[value]).is_err());
    assert_eq!(source.profile.main.as_ref().unwrap().damage, 20.0);
}

#[test]
fn authored_shield_armor_level_backs_shield_value_through_refresh() {
    let mut source = source();
    let mut shield = (*source.equipment[0].weenie).clone();
    shield.weenie_id = 3;
    shield.class_name = "armor-level-shield".into();
    shield.weenie_type = 2;
    shield.properties.ints = vec![
        Property { id: 51, value: 4 },
        Property { id: 5, value: 980 },
        Property {
            id: 9,
            value: 0x200000,
        },
        Property { id: 28, value: 120 },
    ];
    shield.properties.floats = vec![Property { id: 17, value: 0.6 }];
    source.equipment.push(PhysicalEquipmentSource {
        entity: 101,
        revision: 1,
        location: 0x200000,
        weenie: Arc::new(shield),
    });
    Arc::make_mut(&mut source.profile)
        .equipment
        .push(PhysicalEquipmentStamp {
            entity: 101,
            revision: 1,
            location: 0x200000,
        });
    let projections = [projection(101, PhysicalQualityFamily::Int, 56, 0.0, 20.0)];
    let profile = refresh_physical_from_source(&source, &source.profile, &projections).unwrap();
    let shield = profile.shield.unwrap();
    assert_eq!(shield.armor.raw, 120.0);
    assert_eq!(shield.armor.additive_increasing, 20.0);
    assert_eq!(shield.modifiers[4].raw, 0.6);
    assert_eq!(profile.shield_encumbrance, 980);
    Arc::make_mut(&mut source.equipment[1].weenie)
        .properties
        .ints
        .push(Property { id: 56, value: 150 });
    let explicit = refresh_physical_from_source(&source, &source.profile, &[]).unwrap();
    assert_eq!(explicit.shield.unwrap().armor.raw, 120.0);

    let item = Arc::make_mut(&mut source.equipment[1].weenie);
    item.properties.ints.retain(|p| p.id != 28);
    let fallback = refresh_physical_from_source(&source, &source.profile, &[]).unwrap();
    assert_eq!(fallback.shield.unwrap().armor.raw, 150.0);

    // ACE world 46373 Spectral Tachi has this same left-only mask.
    let item = Arc::make_mut(&mut source.equipment[1].weenie);
    item.weenie_type = 6;
    item.properties.ints = vec![
        Property { id: 51, value: 1 },
        Property {
            id: 9,
            value: 0x200000,
        },
    ];
    let dual = refresh_physical_from_source(&source, &source.profile, &[]).unwrap();
    assert!(dual.shield.is_none());
    assert!(!dual.shield_placement);
    assert_eq!(dual.offhand.unwrap().entity, 101);
}

// ACE 47edade3 Creature_Rating.GetDamageRating/GetDamageResistRating/
// GetCritRating/GetCritDamageRating/GetCritDamageResistRating.
#[test]
fn xp_rating_ranks_and_luminance_points_stack_once_per_refresh() {
    let mut src = source();
    let actor = Arc::make_mut(&mut src.weenie);
    for (id, value) in [
        (298, 1),
        (299, 1),
        (309, 1),
        (310, 1),
        (333, 15),
        (334, 14),
        (335, 10),
        (336, 9),
    ] {
        actor.properties.ints.push(Property { id, value });
    }
    let result = refresh_physical_from_source(&src, &src.profile, &[]).unwrap();
    let r = result.ratings;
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
    assert_eq!(
        refresh_physical_from_source(&src, &result, &[]).unwrap(),
        result
    );
}

// ACE WorldObject_Weapon.GetWeaponMissileDefenseModifier reads Float149
// independently of melee-defense enchantments. Int311 bit one marks tinkering.
#[test]
fn missile_defense_refresh_uses_the_weapon_and_does_not_stack_a_tinker_twice() {
    let mut raw = source();
    for (base, bits, expected) in [(1.2, 0, 1.2), (0.005, 1, 1.005), (0.8, 0, 0.8), (0., 1, 0.)] {
        let weapon = Arc::make_mut(&mut raw.equipment[0].weenie);
        weapon.properties.floats.retain(|p| p.id != 149);
        weapon.properties.floats.push(Property {
            id: 149,
            value: base,
        });
        weapon.properties.ints.retain(|p| p.id != 311);
        weapon.properties.ints.push(Property {
            id: 311,
            value: bits,
        });
        let current = refresh_physical_from_source(&raw, &raw.profile, &[]).unwrap();
        let again = refresh_physical_from_source(&raw, &current, &[]).unwrap();
        assert_eq!(current.missile_defense_modifier, expected);
        assert_eq!(again.missile_defense_modifier, expected);
    }
}
