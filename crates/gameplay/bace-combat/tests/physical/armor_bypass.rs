use super::*;

#[test]
fn ace_bypass_uses_base_skill_and_keeps_gdle_layer_and_debuff_order() {
    let mut attacker = prepared(true);
    attacker.skills[1].1.base = 250;
    attacker.skills[1].1.current = 425;
    let weapon = attacker.main.as_mut().unwrap();
    weapon.damage = 2000.;
    weapon.offense = 1.5;
    let mut d = prepared(false);
    d.armor[0].armor = [quality(300.); 8];
    d.shield_skill = PhysicalSkill {
        advancement: 3,
        base: 150,
        current: 150,
    };
    d.shield = Some(PhysicalArmorLayer {
        armor: quality(100.),
        modifiers: [quality(1.); 8],
        clothing: false,
        coverage: 0,
        shield: true,
    });
    let strike =
        |a: &PhysicalCombatProfile, d: &PhysicalCombatProfile| hit(a, d, 0.5, 2, rolls()).damage;
    let with_armor = |amount| {
        let mut target = d.clone();
        target.shield = None;
        target.armor[0].armor = [quality(amount); 8];
        target
    };
    let plain = attacker.clone();
    attacker.main.as_mut().unwrap().imbues = 4;
    // 250 base melee ignores 22.5% of the combined 300 body + 100 shield.
    assert_eq!(strike(&attacker, &d), strike(&plain, &with_armor(310.)));
    assert!(strike(&attacker, &d) > strike(&plain, &d));
    attacker.main.as_mut().unwrap().imbues = 0;
    attacker.main.as_mut().unwrap().armor_cleaving = Some(6);
    assert_eq!(strike(&attacker, &d), strike(&plain, &with_armor(240.)));
    // A creature's innate cleaving also works with no weapon marker.
    let mut innate = plain.clone();
    innate.innate_armor_cleaving = Some(6);
    assert_eq!(strike(&innate, &d), strike(&attacker, &d));
    // GDLE uses the strongest decreasing factor, then adds armor effects.
    let mut debuffed = d.clone();
    for part in &mut debuffed.armor[0].armor {
        part.decreasing = 0.5;
        part.additive_increasing = 20.;
    }
    assert_eq!(
        strike(&attacker, &debuffed),
        strike(&plain, &with_armor(220.))
    );
    attacker.main.as_mut().unwrap().ignore_magic_armor = true;
    // Hollow weapons also change the attribute bonus. Hold that constant.
    let mut hollow = plain.clone();
    hollow.main.as_mut().unwrap().ignore_magic_armor = true;
    assert_eq!(strike(&attacker, &debuffed), strike(&hollow, &d));
}

#[test]
fn launcher_rending_uses_base_missile_skill_and_leaves_ammo_damage_alone() {
    let mut attacker = prepared(true);
    attacker.launcher = attacker.main.clone();
    let launcher = attacker.launcher.as_mut().unwrap();
    launcher.skill = 47;
    launcher.damage = 2000.;
    attacker.ammunition = Some(launcher.clone());
    attacker.missile = Some(PhysicalMissileSpec {
        ammunition_count: 1,
        speed: 20.,
        radius: 0.1,
        gravity: false,
        tracking: false,
        attack_motion: 0x4000001e,
        launch_seconds: 0.,
        duration_seconds: 0.5,
        damage_modifier: 1.,
    });
    attacker.skills.push((
        47,
        PhysicalSkill {
            advancement: 3,
            base: 324,
            current: 460,
        },
    ));
    let mut selected = select_melee(&attacker, 2, 0.5, false).unwrap();
    selected.skill = 47;
    selected.skill_level = 460;
    let strike = |a: &PhysicalCombatProfile, armor| {
        let mut defender = prepared(false);
        defender.armor[0].armor = [quality(armor); 8];
        resolve_physical(PhysicalDamageInput {
            pk_override: None,
            rating_override: None,
            attacker: a,
            defender: &defender,
            selected,
            kind: PhysicalKind::Missile,
            hook_part: 0,
            height: 2,
            original_power: 0.5,
            power: 0.5,
            target_angle_degrees: 0.,
            defender_stamina: 100,
            defender_burden_modifier: 1.,
            defender_in_combat: true,
            defender_pose: Default::default(),
            rolls: rolls(),
        })
        .unwrap()
        .damage
    };
    let plain = attacker.clone();
    attacker.launcher.as_mut().unwrap().imbues = 4;
    assert_eq!(strike(&attacker, 400.), strike(&plain, 200.));
    assert!(strike(&attacker, 400.) > strike(&plain, 400.));
    assert_eq!(strike(&attacker, 0.), strike(&plain, 0.));
    attacker.launcher.as_mut().unwrap().imbues = 0;
    attacker.launcher.as_mut().unwrap().armor_cleaving = Some(0);
    assert_eq!(strike(&attacker, 400.), strike(&plain, 360.));
}
