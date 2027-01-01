use bace_magic::*;
fn row() -> bace_content::SpellRowV1 {
    bace_content::SpellRowV1 {
        id: 42,
        name: "native ring".into(),
        stat_mod_type: None,
        stat_mod_key: None,
        stat_mod_val: None,
        e_type: None,
        base_intensity: None,
        variance: None,
        wcid: None,
        num_projectiles: None,
        num_projectiles_variance: None,
        spread_angle: None,
        vertical_angle: None,
        default_launch_angle: None,
        non_tracking: None,
        create_offset_origin_x: None,
        create_offset_origin_y: None,
        create_offset_origin_z: None,
        padding_origin_x: None,
        padding_origin_y: None,
        padding_origin_z: None,
        dims_origin_x: None,
        dims_origin_y: None,
        dims_origin_z: None,
        peturbation_origin_x: None,
        peturbation_origin_y: None,
        peturbation_origin_z: None,
        imbued_effect: None,
        slayer_creature_type: None,
        slayer_damage_bonus: None,
        crit_freq: None,
        crit_multiplier: None,
        ignore_magic_resist: None,
        elemental_modifier: None,
        drain_percentage: None,
        damage_ratio: None,
        damage_type: None,
        boost: None,
        boost_variance: None,
        source: None,
        destination: None,
        proportion: None,
        loss_percent: None,
        source_loss: None,
        transfer_cap: None,
        max_boost_allowed: None,
        transfer_bitfield: None,
        index: None,
        link: None,
        position_obj_cell_id: None,
        position_origin_x: None,
        position_origin_y: None,
        position_origin_z: None,
        position_angles_w: None,
        position_angles_x: None,
        position_angles_y: None,
        position_angles_z: None,
        min_power: None,
        max_power: None,
        power_variance: None,
        dispel_school: None,
        align: None,
        number: None,
        number_variance: None,
        dot_duration: None,
        last_modified: "fixture".into(),
    }
}

fn header(meta: u32) -> NativeSpellHeader {
    NativeSpellHeader {
        id: 42,
        school: 1,
        category: 222,
        flags: 0x4003,
        base_mana: 17,
        power: 250,
        range_constant: 30.,
        range_modifier: 0.1,
        meta_type: meta,
        enchantment: None,
        portal_lifetime: None,
    }
}
#[test]
fn native_ring_requires_exact_geometry_fields_and_preserves_damage_and_flags() {
    let mut row = row();
    row.wcid = Some(900);
    row.num_projectiles = Some(8);
    row.dims_origin_x = Some(8.);
    row.dims_origin_y = Some(1.);
    row.dims_origin_z = Some(1.);
    row.spread_angle = Some(360.);
    row.base_intensity = Some(13);
    row.variance = Some(7);
    row.e_type = Some(16);
    let motion = NativeProjectileMotion {
        template: 900,
        radius: 0.15,
        speed: 22.,
        gravity: 0.,
    };
    assert!(matches!(
        prepare_native_spell(header(2), &row, None),
        Err(NativeSpellError::Missing(_))
    ));
    let definition = prepare_native_spell(header(2), &row, Some(motion)).unwrap();
    let SpellEffect::Projectile(p) = definition.spell.effect else {
        panic!("wrong family")
    };
    assert_eq!(
        (p.count, p.dimensions, p.minimum_damage, p.maximum_damage),
        (8, [8, 1, 1], 13, 20)
    );
    assert_eq!(p.shape, ProjectileShape::Ring);
    assert_eq!((p.radius, p.speed), (0.15, 22.));
    assert!(definition.fast_resistable_pk_spell);
    row.dims_origin_x = Some(7.);
    assert!(prepare_native_spell(header(2), &row, Some(motion)).is_err());
    row.dims_origin_x = Some(f32::NAN);
    assert!(prepare_native_spell(header(2), &row, Some(motion)).is_err());
}
#[test]
fn native_source_roles_and_metadata_are_not_inferred_from_target_packets() {
    let mut row = row();
    row.source = Some(4);
    row.destination = Some(6);
    row.proportion = Some(0.33);
    row.loss_percent = Some(0.1);
    row.transfer_cap = Some(99);
    row.transfer_bitfield = Some(1 | 4);
    let definition = prepare_native_spell(header(4), &row, None).unwrap();
    assert!(matches!(
        definition.spell.effect,
        SpellEffect::Transfer {
            source: Vital::Stamina,
            destination: Vital::Mana,
            source_is_caster: true,
            destination_is_caster: true,
            cap: 99,
            ..
        }
    ));
    row.transfer_bitfield = Some(1 | 2 | 4);
    assert!(prepare_native_spell(header(4), &row, None).is_err());
    row.stat_mod_type = Some(0x9004);
    row.stat_mod_key = Some(350);
    row.stat_mod_val = Some(27.);
    let mut h = header(1);
    h.school = 3;
    h.flags = 4;
    h.enchantment = Some((10., 0.25, 0.5));
    let definition = prepare_native_spell(h, &row, None).unwrap();
    assert_eq!(definition.metadata.unwrap().degrade_modifier, 0.25);
    assert!(matches!(
        definition.spell.effect,
        SpellEffect::Enchantment(EnchantmentSpec {
            duration: 10.,
            stat_key: 350,
            value: 27.,
            beneficial: true,
            ..
        })
    ));
}
#[test]
fn native_skill_quality_join_distinguishes_sneak_deception_and_unrelated_skills() {
    let weenie = bace_content::WeenieV1 {
        schema_version: 1,
        weenie_id: 1,
        class_name: "actor".into(),
        weenie_type: 10,
        last_modified: None,
        properties: Default::default(),
    };
    let skills = [
        (15, 123),
        (19, 100),
        (20, 200),
        (23, 999),
        (50, 888),
        (51, 300),
    ]
    .map(|(id, current)| {
        (
            id,
            bace_gameplay_api::weapon_combat::PhysicalSkill {
                advancement: 3,
                base: current,
                current,
            },
        )
    });
    let result = prepare_magic_damage_profile(MagicDamagePreparation {
        player: true,
        weenie: &weenie,
        equipment: &[],
        skills: &skills,
        base_attributes: [40, 50, 60, 70, 80, 90],
        base_shield_skill: 17,
    })
    .unwrap();
    assert_eq!(
        (
            result.magic_defense.current,
            result.assess_person.current,
            result.deception.current,
            result.sneak.current
        ),
        (123, 100, 200, 300)
    );
    assert_eq!((result.base_strength, result.base_endurance), (40, 50));
}

#[test]
fn ace_mana_conversion_prefers_weapon_and_keeps_held_wand_spell_cost() {
    use bace_content::Property;
    let actor = bace_content::WeenieV1 {
        schema_version: 1,
        weenie_id: 1,
        class_name: "actor".into(),
        weenie_type: 10,
        last_modified: None,
        properties: Default::default(),
    };
    let make_item = |id, modifier: f64| {
        let mut item = actor.clone();
        item.weenie_id = id;
        item.properties.floats.push(Property {
            id: 144,
            value: modifier,
        });
        item
    };
    let mut melee = make_item(2, 0.2);
    melee.properties.floats.push(Property {
        id: 150,
        value: 0.125,
    });
    melee.properties.ints.extend([
        Property { id: 311, value: 1 },
        Property {
            id: 179,
            value: 0x1000,
        },
        Property {
            id: 303,
            value: 0x1000,
        },
    ]);
    let missile = make_item(3, 0.3);
    let mut wand = make_item(4, 0.4);
    wand.properties
        .data_ids
        .push(Property { id: 28, value: 123 });
    let no_cost = wand.clone();
    wand.properties.ints.push(Property { id: 117, value: 7 });
    let equipped = [
        MagicDamageEquipment {
            entity: 4,
            revision: 1,
            location: 0x01000000,
            level: None,
            weenie: &wand,
        },
        MagicDamageEquipment {
            entity: 3,
            revision: 1,
            location: 0x00400000,
            level: None,
            weenie: &missile,
        },
        MagicDamageEquipment {
            entity: 2,
            revision: 1,
            location: 0x00100000,
            level: None,
            weenie: &melee,
        },
    ];
    let profile = prepare_magic_damage_profile(MagicDamagePreparation {
        player: true,
        weenie: &actor,
        equipment: &equipped,
        skills: &[],
        base_attributes: [0; 6],
        base_shield_skill: 0,
    })
    .unwrap();
    assert_eq!(profile.mana_conversion_weapon.unwrap().entity, 2);
    assert_eq!(
        profile.mana_conversion_weapon.unwrap().base_modifier,
        0.2f32
    );
    assert_eq!(profile.wand_spell_cost, Some((123, 7)));
    let prepare = |equipment: &[MagicDamageEquipment<'_>]| {
        prepare_magic_damage_profile(MagicDamagePreparation {
            player: true,
            weenie: &actor,
            equipment,
            skills: &[],
            base_attributes: [0; 6],
            base_shield_skill: 0,
        })
        .unwrap()
        .wand_spell_cost
    };
    assert_eq!(
        prepare(&equipped[1..]),
        None,
        "contained items are not equipped"
    );
    assert_eq!(
        prepare(&[MagicDamageEquipment {
            entity: 4,
            revision: 2,
            location: 0x01000000,
            level: None,
            weenie: &no_cost,
        }]),
        Some((123, 0))
    );
    // ACE Creature_Magic.GetEffectiveMagicDefense: one imbue per item.
    // 100 * 1.125 + 1 = 113.5, rounded to even once.
    assert_eq!(profile.effective_magic_defense(100, true), 114);
    assert_eq!(profile.effective_magic_defense(100, false), 100);
}
#[test]
fn raw_native_school_ids_do_not_reuse_internal_skill_array_discriminants() {
    let mut row = row();
    row.stat_mod_type = Some(0x9004);
    row.stat_mod_key = Some(350);
    row.stat_mod_val = Some(27.);
    for (native, expected) in [(3, MagicSchool::Item), (4, MagicSchool::Creature)] {
        let mut h = header(1);
        h.school = native;
        h.enchantment = Some((10., 0., 0.));
        assert_eq!(
            prepare_native_spell(h, &row, None).unwrap().spell.school,
            expected
        );
    }
}

#[test]
fn native_drain_preserves_signed_loss_and_uncapped_transfers() {
    let mut transfer = row();
    transfer.source = Some(2);
    transfer.destination = Some(2);
    transfer.transfer_bitfield = Some(6);
    transfer.proportion = Some(0.25);
    transfer.loss_percent = Some(-1.);
    let prepared = prepare_native_spell(header(4), &transfer, None).unwrap();
    assert!(matches!(
        prepared.spell.effect,
        SpellEffect::Transfer {
            source: Vital::Health,
            destination: Vital::Health,
            source_is_caster: false,
            destination_is_caster: true,
            loss: -1.,
            cap: 0,
            ..
        }
    ));
    transfer.transfer_cap = Some(-1);
    assert!(prepare_native_spell(header(4), &transfer, None).is_err());
    transfer.transfer_cap = Some(60);
    for invalid in [f32::NAN, f32::NEG_INFINITY, -10.01, 1.01] {
        transfer.loss_percent = Some(invalid);
        assert!(prepare_native_spell(header(4), &transfer, None).is_err());
    }
}

#[test]
fn mana_mod_counts_enchantable_clothing_and_shields_once_each() {
    // ACE WorldObject.IsShield, IsEnchantable and Creature.CalculateManaUsage.
    use bace_content::Property;
    let actor = bace_content::WeenieV1 {
        schema_version: 1,
        weenie_id: 1,
        class_name: "actor".into(),
        weenie_type: 10,
        last_modified: None,
        properties: Default::default(),
    };
    let item = |id, kind, shield, resistance| {
        let mut item = actor.clone();
        item.weenie_id = id;
        item.weenie_type = kind;
        item.properties.ints.extend([
            Property {
                id: 51,
                value: if shield { 4 } else { 0 },
            },
            Property {
                id: 36,
                value: resistance,
            },
        ]);
        item
    };
    let items = [
        item(2, 2, false, 0),
        item(3, 1, true, 0),
        item(4, 2, true, 9998),
        item(5, 2, false, 9999),
        item(6, 1, false, 0),
    ];
    let equipped: Vec<_> = items
        .iter()
        .enumerate()
        .map(|(i, item)| MagicDamageEquipment {
            entity: item.weenie_id,
            revision: 1,
            location: 1 << i,
            level: None,
            weenie: item,
        })
        .collect();
    let mut profile = prepare_magic_damage_profile(MagicDamagePreparation {
        player: true,
        weenie: &actor,
        equipment: &equipped,
        skills: &[],
        base_attributes: [0; 6],
        base_shield_skill: 0,
    })
    .unwrap();
    assert_eq!(profile.enchantable_armor_count, 3);
    assert!(!profile.shield_enchantable);
    // IsEnchantable is independent of the equipped shield's absorption
    // and of the other armor pieces counted by CalculateManaUsage.
    for (resistance, expected) in [(0, true), (9998, true), (9999, false)] {
        let shield = item(7, 2, true, resistance);
        let worn = prepare_magic_damage_profile(MagicDamagePreparation {
            player: true,
            weenie: &actor,
            equipment: &[MagicDamageEquipment {
                entity: 7,
                revision: 1,
                location: 0x00200000,
                level: None,
                weenie: &shield,
            }],
            skills: &[],
            base_attributes: [0; 6],
            base_shield_skill: 100,
        })
        .unwrap();
        assert_eq!(worn.shield_entity, Some(7));
        assert_eq!(worn.shield.unwrap().0.base, 100);
        assert_eq!(worn.shield_enchantable, expected);
        assert_eq!(worn.enchantable_armor_count, u32::from(expected));
    }
    profile.enchantable_armor_count = 65;
    assert!(validate_magic_damage_profile(&profile).is_err());
}

#[test]
fn native_dispel_bounds_follow_gdle_including_dispel_all() {
    // Source/SpellcastingManager.cpp Dispel and FellowDispel, F_EPSILON=0.0002.
    let mut r = row();
    r.min_power = Some(0);
    r.max_power = Some(285);
    r.power_variance = Some(1.);
    r.align = Some(1);
    r.dispel_school = Some(4);
    for (num, variance, expected) in [
        (-1, 1., (u32::MAX, u32::MAX)),
        (-1, 0., (u32::MAX, u32::MAX)),
        (3, 0.666, (1, 4)),
        (6, 0.666, (3, 9)),
        (4, 0.5, (2, 8)),
        (3, 1., (3, 3)),
    ] {
        r.number = Some(num);
        r.number_variance = Some(variance);
        for meta in [9, 14] {
            let d = prepare_native_spell(header(meta), &r, None).unwrap();
            let (SpellEffect::Dispel(spec) | SpellEffect::FellowshipDispel(spec)) = d.spell.effect
            else {
                panic!("dispel")
            };
            assert_eq!((spec.minimum_count, spec.maximum_count), expected);
            assert_eq!(spec.school, Some(MagicSchool::Creature));
            assert!(spec.beneficial && !spec.harmful);
        }
    }
    for invalid in [-0.5, 1.1, f32::NAN, f32::MIN_POSITIVE] {
        r.number_variance = Some(invalid);
        assert!(prepare_native_spell(header(9), &r, None).is_err());
    }
}
#[test]
fn native_clouded_soul_and_life_projectile_use_null_dimension_defaults() {
    use bace_geometry::Vec3;
    let mut r = row();
    r.wcid = Some(43233);
    r.e_type = Some(1024);
    r.base_intensity = Some(94);
    r.variance = Some(53);
    r.num_projectiles = Some(9);
    r.spread_angle = Some(360.);
    let motion = NativeProjectileMotion {
        template: 43233,
        radius: 0.1,
        speed: 2.,
        gravity: 0.,
    };
    let definition = prepare_native_spell(header(2), &r, Some(motion)).unwrap();
    let SpellEffect::Projectile(spec) = definition.spell.effect else {
        panic!("clouded soul")
    };
    assert_eq!(spec.dimensions, [9, 1, 1]);
    assert_eq!(spec.shape, ProjectileShape::Ring);
    r.num_projectiles = Some(1);
    r.spread_angle = None;
    r.e_type = Some(128);
    r.base_intensity = None;
    r.variance = None;
    r.drain_percentage = Some(0.25);
    r.damage_ratio = Some(2.);
    let definition = prepare_native_spell(header(10), &r, Some(motion)).unwrap();
    assert!(matches!(
        definition.spell.effect,
        SpellEffect::LifeProjectile {
            source: Vital::Health,
            ..
        }
    ));
    assert!(prepare_native_spell(header(2), &r, Some(motion)).is_err());
    let launch = ProjectileLaunch {
        position: Vec3::ZERO,
        velocity: Vec3::new(3., 0., 0.),
    };
    let offset = launch
        .collision_offset(Vec3::new(0., -0.165, 0.1045))
        .unwrap();
    assert!((offset - Vec3::new(-0.165, 0., 0.1045)).length_squared() < 1e-10);
    assert!(
        launch
            .collision_offset(Vec3::new(f32::NAN, 0., 0.))
            .is_err()
    );
}

#[test]
fn food_dispel_bounds_follow_pinned_ace_inclusive_counts() {
    // EnchantmentManager.cs 581–600, ThreadSafeRandom.cs 24–31.
    // The 3/0.666 vector is Chewy Center, spell 4206.
    let mut r = row();
    r.min_power = Some(0);
    r.max_power = Some(335);
    r.power_variance = Some(1.);
    r.align = Some(2);
    for (num, variance, expected) in [
        (-1, 0.5, (u32::MAX, u32::MAX)),
        (3, 0.666, (1, 3)),
        (5, 0.5, (2, 5)),
        (7, 0.5, (4, 7)),
        (3, 1., (3, 3)),
        (3, 0., (3, 3)),
    ] {
        r.number = Some(num);
        r.number_variance = Some(variance);
        let d = prepare_native_spell(header(9), &r, None).unwrap();
        let SpellEffect::Dispel(mut spec) = d.spell.effect else {
            panic!("dispel")
        };
        spec.apply_food_dispel_count(&r).unwrap();
        assert_eq!((spec.minimum_count, spec.maximum_count), expected);
        assert!(spec.harmful && !spec.beneficial);
    }
}

// ACE 47edade3 WorldObject_Magic.CalculateProjectileOrigins traverses z/y/x,
// ending at NumProjectiles. Fixed frames isolate that rule from asset loading.
#[test]
fn reviewed_partial_projectile_grids_emit_only_the_authored_origins() {
    use bace_geometry::Vec3;
    let caster = ProjectileActorFrame {
        position: Vec3::ZERO,
        velocity: Vec3::ZERO,
        heading: 0.,
        radius: 0.5,
        height: 1.5,
    };
    let target = ProjectileActorFrame {
        position: Vec3::new(0., 30., 0.),
        ..caster
    };
    for (id, template, category, declared, [x, y, z], spread, speed) in [
        (1836, 7304, 238, 12, [3., 3., 2.], 0., 24.),
        (3931, 33498, 223, 12, [9., 1., 1.], 360., 1.8),
        (4096, 1499, 121, 5, [1., 8., 1.], 0., 15.),
    ] {
        let mut h = header(2);
        h.id = id;
        h.category = category;
        let mut row = row();
        row.id = id;
        row.wcid = Some(template);
        row.num_projectiles = Some(declared);
        row.dims_origin_x = Some(x);
        row.dims_origin_y = Some(y);
        row.dims_origin_z = Some(z);
        row.spread_angle = Some(spread);
        row.base_intensity = Some(26);
        row.variance = Some(18);
        row.e_type = Some(16);
        let pad = if id == 1836 { 8. } else { 1. };
        row.padding_origin_x = Some(pad);
        row.padding_origin_y = Some(pad);
        row.padding_origin_z = Some(pad);
        if id == 1836 {
            row.create_offset_origin_y = Some(5.);
            row.create_offset_origin_z = Some(55.);
        }
        let motion = Some(NativeProjectileMotion {
            template,
            radius: 0.25,
            speed,
            gravity: 0.,
        });
        let prepared = prepare_native_spell(h, &row, motion).unwrap();
        let SpellEffect::Projectile(p) = prepared.spell.effect else {
            panic!()
        };
        assert!(p.valid_grid_count());
        match id {
            1836 => {
                let launches = ace_strike_projectiles(&p, caster, target, &[]).unwrap();
                assert_eq!(launches.len(), 12);
                for (i, origin) in [
                    (0, Vec3::new(0., 23.5, 56.)),
                    (1, Vec3::new(8.5, 23.5, 56.)),
                    (8, Vec3::new(-8.5, 6.5, 56.)),
                    (9, Vec3::new(0., 23.5, 64.5)),
                    (11, Vec3::new(-8.5, 23.5, 64.5)),
                ] {
                    assert!((launches[i].position - origin).length_squared() < 1e-8);
                    assert!(launches[i].velocity.z < 0.);
                }
            }
            3931 => {
                let shots = gdle_projectiles(&p, caster, caster, true, &[]).unwrap();
                assert_eq!(shots.len(), 9);
                for (i, shot) in shots.iter().enumerate() {
                    // All nine 40-degree sectors, including the wrap to the first.
                    let theta = (-shot.velocity.x).atan2(shot.velocity.y).to_degrees();
                    assert!((theta - (i as f32 - 4.) * 40.).abs() < 0.01);
                }
            }
            4096 => {
                let shots = gdle_projectiles(&p, caster, target, false, &[]).unwrap();
                assert_eq!(shots.len(), 5);
                for (shot, y) in shots.iter().zip([1.5, 3., 4.5, 6., 7.5]) {
                    assert_eq!(shot.position, Vec3::new(0., y, 1.));
                    assert!((shot.velocity - Vec3::new(0., 15., 0.)).length_squared() < 1e-8);
                }
                assert!(gdle_projectiles(&p, caster, caster, true, &[]).is_err());
            }
            _ => unreachable!(),
        }
        let invalid = NativeSpellError::Invalid("inconsistent projectile count");
        row.num_projectiles = Some(declared - 1);
        assert_eq!(prepare_native_spell(h, &row, motion).unwrap_err(), invalid);
        row.num_projectiles = Some(declared);
        h.id = 42;
        row.id = 42;
        assert_eq!(prepare_native_spell(h, &row, motion).unwrap_err(), invalid);
    }
}

#[test]
fn ace_test_streak_defaults_only_for_the_reviewed_empty_projectile() {
    // SpellId.TestStreakDoTMajor and SpellProperties at ACE 47edade3.
    let mut base = header(15);
    base.id = 5370;
    base.school = 5;
    base.category = 246;
    base.flags = 82051;
    base.power = 400;
    let mut data = row();
    data.id = base.id;
    data.wcid = Some(43231);
    data.num_projectiles = Some(1);
    data.e_type = Some(1024);
    data.base_intensity = Some(120);
    data.variance = Some(34);
    let motion = Some(NativeProjectileMotion {
        template: 43231,
        radius: 0.1,
        speed: 22.,
        gravity: 0.,
    });
    let definition = prepare_native_spell(base, &data, motion).unwrap();
    assert_eq!(definition.metadata.unwrap().enchantment_category, 15);
    let SpellEffect::Projectile(p) = definition.spell.effect else {
        panic!()
    };
    let spec = p.enchantment.unwrap();
    assert_eq!(
        (spec.duration, spec.stat_type, spec.stat_key, spec.value),
        (0., 0, 0, 0.)
    );
    assert!(!spec.beneficial);

    let missing = Err(NativeSpellError::Missing("dot_duration"));
    for variant in [
        NativeSpellHeader {
            category: 639,
            ..base
        },
        NativeSpellHeader {
            flags: 16515,
            ..base
        },
        NativeSpellHeader { school: 1, ..base },
    ] {
        assert_eq!(prepare_native_spell(variant, &data, motion), missing);
    }
    data.stat_mod_key = Some(330);
    assert_eq!(prepare_native_spell(base, &data, motion), missing);
    data.stat_mod_key = None;
    data.id = 6000;
    base.id = data.id;
    assert_eq!(prepare_native_spell(base, &data, motion), missing);
}
