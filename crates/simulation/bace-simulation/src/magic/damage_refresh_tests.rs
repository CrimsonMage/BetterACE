//! Wand identity is cached by a spell; source GDLE looks up current object
//! qualities and current wielder at collision, independently of later equips.
use super::*;
fn wand(entity: u32, revision: u64, elemental: f64) -> bace_magic::MagicWand {
    bace_magic::MagicWand {
        entity,
        revision,
        damage_type: 16,
        elemental_modifier: elemental,
        elemental_present: true,
        inherit_wielder: true,
        imbues: 0,
        biting: 1.,
        double_enchant_biting: true,
        crushing: 0.,
        double_enchant_crushing: true,
        slayer_type: 0,
        slayer_bonus: 0.,
        resistance_cleaving: None,
        ignore_magic_resistance: false,
    }
}
fn damage(magic: &Magic, world: &World) -> u32 {
    projectile_damage(magic, world, EntityId(90), 4)
}
fn projectile_damage(magic: &Magic, world: &World, shot: EntityId, base: u32) -> u32 {
    let flying = &magic.flying[&EntityId(90)];
    let mut random = flying.random.clone();
    let spec = ProjectileSpec {
        template: 1,
        shape: bace_magic::ProjectileShape::Bolt,
        count: 1,
        radius: 0.1,
        speed: 20.,
        gravity: 0.,
        tracking: false,
        perturbation: Vec3::ZERO,
        lifetime: 30.,
        spread_degrees: 0.,
        padding: Vec3::ZERO,
        offset: Vec3::ZERO,
        dimensions: [1, 1, 1],
        minimum_damage: base,
        maximum_damage: base,
        damage_type: 16,
        enchantment: None,
    };
    magic
        .resolved_projectile_damage(flying, EntityId(1), shot, &spec, &mut random, world)
        .unwrap()
}
#[test]
fn current_wand_revision_follows_same_identity_without_switching_to_new_weapon() {
    let (mut magic, _) = super::projectile_tests::fixture(true);
    let mut world = super::periodic_tests::world(true, 100);
    world.combatant_mut(EntityId(2)).unwrap().set_mode(8);
    for id in [1, 2, 10] {
        magic
            .register_registry(
                EntityId(id),
                EnchantmentRegistry::new(16).unwrap(),
                false,
                0.,
            )
            .unwrap();
    }
    magic
        .register_damage_profile(EntityId(1), bace_magic::MagicDamageProfile::neutral(true))
        .unwrap();
    let mut source = bace_magic::MagicDamageProfile::neutral(false);
    source.wand = Some(wand(10, 1, 1.));
    magic
        .register_damage_profile(EntityId(2), source.clone())
        .unwrap();
    magic.flying.get_mut(&EntityId(90)).unwrap().launch_wand = source.wand.clone();
    magic.damage_spell_levels.insert(123, 4);
    assert_eq!(damage(&magic, &world), 3);
    source.wand = Some(wand(10, 2, 3.));
    magic
        .refresh_damage_profile(EntityId(2), source.clone())
        .unwrap();
    assert_eq!(damage(&magic, &world), 9);
    world.combatant_mut(EntityId(2)).unwrap().set_mode(1);
    assert!(
        damage(&magic, &world) <= 3,
        "peace before impact disables the launch wand"
    );
    world.combatant_mut(EntityId(2)).unwrap().set_mode(8);
    source.elemental_modifier = 5.;
    source.wand = Some(wand(20, 1, 9.));
    magic.refresh_damage_profile(EntityId(2), source).unwrap();
    assert_eq!(
        damage(&magic, &world),
        9,
        "old unequipped wand no longer inherits former owner aura"
    );
    let mut new_owner = bace_magic::MagicDamageProfile::neutral(true);
    new_owner.elemental_modifier = 2.;
    new_owner.wand = Some(wand(10, 2, 3.));
    magic
        .refresh_damage_profile(EntityId(1), new_owner)
        .unwrap();
    assert_eq!(
        damage(&magic, &world),
        15,
        "actual current wielder supplies the aura"
    );
    magic.refresh_damage_wand(wand(10, 3, 4.)).unwrap();
    assert_eq!(damage(&magic, &world), 18);
    assert!(magic.refresh_damage_wand(wand(10, 2, 99.)).is_err());
    assert_eq!(damage(&magic, &world), 18);
    magic.reserve_registry(EntityId(10), true, 0.).unwrap();
    magic.retire_item_registry(EntityId(10), 0.).unwrap();
    assert!(
        damage(&magic, &world) <= 3,
        "deleted wand cannot buff remaining projectile"
    );
}

#[test]
fn native_spell_shield_uses_impact_bearing_and_live_mode() {
    let (mut magic, mut world) = super::projectile_tests::fixture(true);
    for id in [1, 2] {
        magic
            .register_registry(
                EntityId(id),
                EnchantmentRegistry::new(16).unwrap(),
                false,
                0.,
            )
            .unwrap();
    }
    world.combatant_mut(EntityId(2)).unwrap().set_mode(8);
    let mut source = bace_magic::MagicDamageProfile::neutral(false);
    source.wand = Some(wand(10, 1, 1.));
    magic.flying.get_mut(&EntityId(90)).unwrap().launch_wand = source.wand.clone();
    magic.register_damage_profile(EntityId(2), source).unwrap();
    magic.damage_spell_levels.insert(123, 4);
    let mut defender = bace_magic::MagicDamageProfile::neutral(false);
    let skill = bace_gameplay_api::weapon_combat::PhysicalSkill {
        advancement: 3,
        base: 300,
        current: 400,
    };
    defender.shield = Some((skill, 0.5));
    defender.missile_absorption = true;
    defender.magic_defense.current = 500;
    magic
        .register_damage_profile(EntityId(1), defender)
        .unwrap();
    // Caster behind, projectile 90 in front and 91 behind. Monster critical
    // gives 300. ACE SpellProjectile.GetShieldMod uses base 300 even with
    // a buff to 400, absorbing 30% in front.
    for (mode, shot, expected) in [
        (2, 90, 210),
        (2, 91, 300),
        (1, 90, 300),
        (4, 90, 225),
        (8, 90, 300),
    ] {
        world.combatant_mut(EntityId(1)).unwrap().set_mode(mode);
        assert_eq!(
            projectile_damage(&magic, &world, EntityId(shot), 400),
            expected,
            "mode {mode}, shot {shot}"
        );
    }
}

#[test]
fn magic_defense_rejects_invalid_raw_skill_but_rolls_against_boosted_maximum() {
    let mut magic = Magic::new(16);
    let mut world = super::specialization_tests::world();
    let target = EntityId(1);
    let actor = world.combatant_mut(target).unwrap();
    let mana = bace_entity::VitalPool {
        current: 100,
        maximum: 100,
    };
    *actor = bace_entity::Combatant::new(actor.profile().clone())
        .unwrap()
        .with_resources(None, Some(mana))
        .unwrap();
    actor.set_mode(8);
    let mut caster = MagicCaster {
        player: true,
        known_spells: Default::default(),
        school_skills: [0; 5],
        magic_defense: i32::MAX as u32 + 1,
        mana_conversion: 0,
        components_required: false,
        safe_components: true,
    };
    assert_eq!(
        magic.register_caster(target, caster.clone(), &world),
        Err(CastRejection::InvalidState)
    );
    assert!(!magic.casters.contains_key(&target));
    assert!(!magic.registries.contains_key(&target));

    caster.magic_defense = i32::MAX as u32;
    magic.register_caster(target, caster, &world).unwrap();
    let mut profile = bace_magic::MagicDamageProfile::neutral(true);
    magic
        .register_damage_profile(target, profile.clone())
        .unwrap();
    let neutral = magic.effective_magic_defense(&world, target);
    assert!(neutral >= i32::MAX as u32);
    profile.weapon_magic_defense = 1.5;
    magic.refresh_damage_profile(target, profile).unwrap();
    let boosted = magic.effective_magic_defense(&world, target);
    assert!(boosted > neutral);

    let mut random = RandomRoot::new([1; 32], 1)
        .unwrap()
        .event_stream([2; 16], Domain::Magic)
        .unwrap();
    for defense in [neutral, boosted] {
        assert!(super::validation::spell_resisted(0, defense, &mut random).unwrap());
        // The smallest positive draw on the live 53-bit stream must still hit.
        let draw = 1.0 / (1_u64 << 53) as f64;
        let (resisted, chance) = bace_magic::resisted_effective(0, defense, draw).unwrap();
        assert!(!resisted);
        assert!(chance < 1.0);
    }
}
