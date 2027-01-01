//! Pinned ACE Creature_Combat.GetShieldMod, GetEffectiveDefenseSkill and
//! WorldObject_Weapon.GetWeapon{Melee,Missile}DefenseModifier.
use super::*;

#[test]
fn peace_bypasses_equipped_weapon_defense_and_shield_but_preserves_body_armor() {
    let mut attacker = prepared(false);
    attacker.launcher = attacker.main.clone();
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
    let mut defender = prepared(true);
    let selected = select_melee(&attacker, 2, 0.5, false).unwrap();
    defender.skills[0].1.current = selected.skill_level;
    defender.skills.insert(1, (7, defender.skills[0].1));
    defender.melee_defense_modifier = 1.25;
    defender.missile_defense_modifier = 1.25;
    defender.armor[0].armor = [quality(30.); 8];
    let mut equipped = defender.clone();
    equipped.shield_skill = PhysicalSkill {
        advancement: 3,
        base: 250,
        current: 250,
    };
    equipped.shield = Some(PhysicalArmorLayer {
        armor: quality(150.),
        modifiers: [quality(1.); 8],
        clothing: false,
        coverage: 0,
        shield: true,
    });
    let mut naked = defender.clone();
    naked.armor[0].armor = [quality(0.); 8];
    for kind in [PhysicalKind::Melee, PhysicalKind::Missile] {
        let strike = |target: &PhysicalCombatProfile, combat, angle, evade| {
            resolve_physical(PhysicalDamageInput {
                pk_override: None,
                rating_override: None,
                attacker: &attacker,
                defender: target,
                selected,
                kind,
                hook_part: 0,
                height: 2,
                original_power: 0.5,
                power: 0.5,
                target_angle_degrees: angle,
                defender_stamina: 100,
                defender_burden_modifier: 1.,
                defender_pose: Default::default(),
                defender_in_combat: combat,
                rolls: PhysicalRolls { evade, ..rolls() },
            })
            .unwrap()
        };
        // Equal skills, so an unmodified defense has exactly 50% evasion.
        assert!(!strike(&equipped, false, 0., 0.4).evaded);
        assert!(strike(&equipped, true, 0., 0.4).evaded);
        assert!(!strike(&equipped, false, 0., 0.4).evaded);
        let base = strike(&defender, true, 0., 0.).damage;
        assert!(base < strike(&naked, false, 0., 0.).damage);
        let blocked = strike(&equipped, true, 0., 0.).damage;
        assert!(blocked < base);
        for angle in [0., -90., 90., 270., 360.] {
            assert_eq!(strike(&equipped, true, angle, 0.).damage, blocked);
            assert_eq!(strike(&equipped, false, angle, 0.).damage, base);
        }
        for angle in [-90.001, 90.001, 180., 269.999] {
            assert_eq!(strike(&equipped, true, angle, 0.).damage, base);
        }
    }
}

// Indexed retail ItemExamineUI.cpp:2825-2842 halves trained current skill
// using integer division. GDLE applies that cap before the type multiplier.
#[test]
fn shield_buffs_increase_protection_up_to_the_live_skill_cap() {
    let mut attacker = prepared(true);
    attacker.main.as_mut().unwrap().damage = 2000.;
    let mut target = prepared(false);
    target.armor[0].armor = [quality(0.); 8];
    let strike = |target: &PhysicalCombatProfile| hit(&attacker, target, 0.5, 2, rolls()).damage;
    let expected = |amount| {
        let mut body = target.clone();
        body.armor[0].armor = [quality(amount); 8];
        strike(&body)
    };
    let shield = |advancement, bonus, modifier| {
        let mut d = target.clone();
        d.shield_skill = PhysicalSkill {
            advancement,
            base: 200,
            current: 363,
        };
        d.shield = Some(PhysicalArmorLayer {
            armor: PhysicalQuality {
                additive_increasing: bonus,
                ..quality(250.)
            },
            modifiers: [quality(modifier); 8],
            clothing: false,
            coverage: 0,
            shield: true,
        });
        strike(&d)
    };
    assert_eq!(shield(2, 0., 1.), expected(181.));
    assert_eq!(shield(2, 80., 1.), expected(181.));
    assert_eq!(shield(3, 0., 1.), expected(250.));
    assert_eq!(shield(3, 80., 1.), expected(330.));
    assert!(shield(3, 80., 1.) < shield(3, 0., 1.));
    assert_eq!(shield(3, 180., 1.), expected(363.));
    assert_eq!(shield(2, 80., 1.5), expected(271.5));
    assert_eq!(shield(3, 180., 0.5), expected(181.5));
}
