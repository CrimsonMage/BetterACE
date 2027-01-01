//! ACE 47edade3 Player_Combat.GetDefenseStanceMod and
//! Creature_Combat.GetEffectiveDefenseSkill. For a 100-skill defender with no
//! equipment/encumbrance modifiers, the 50% hit boundary is 40/30/20 by pose.
use super::*;

#[test]
fn resting_pose_changes_both_melee_and_missile_contact_before_any_proc() {
    let mut a = prepared(false);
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
    let mut d = prepared(true);
    d.skills.insert(
        1,
        (
            7,
            PhysicalSkill {
                advancement: 2,
                base: 100,
                current: 100,
            },
        ),
    );
    let mut selected = select_melee(&a, 2, 0.5, false).unwrap();
    for (motion, boundary) in [
        (0x41000003, 100),
        (0x41000012, 40),
        (0x430000f7, 40),
        (0x41000013, 30),
        (0x4300013d, 30),
        (0x4300013e, 30),
        (0x4300013f, 30),
        (0x41000014, 20),
        (0x13000092, 100),
    ] {
        for kind in [PhysicalKind::Melee, PhysicalKind::Missile] {
            for (level, evades) in [(boundary - 1, true), (boundary, false)] {
                selected.skill_level = level;
                let contact = prepare_physical_contact(PhysicalDamageInput {
                    pk_override: None,
                    rating_override: None,
                    attacker: &a,
                    defender: &d,
                    selected,
                    kind,
                    hook_part: 0,
                    height: 2,
                    original_power: 0.5,
                    power: 0.5,
                    target_angle_degrees: 0.,
                    defender_stamina: 100,
                    defender_burden_modifier: 1.,
                    defender_in_combat: false,
                    defender_pose: DefensePose {
                        forward_motion: motion,
                        ..Default::default()
                    },
                    rolls: PhysicalRolls {
                        evade: 0.5,
                        ..rolls()
                    },
                })
                .unwrap();
                assert_eq!(contact.evaded(), evades, "{motion:x} {kind:?} {level}");
            }
        }
    }
}

#[test]
fn only_player_noncombat_rest_penalizes_defense_and_jump_takes_priority() {
    let pose = DefensePose {
        forward_motion: 0x41000014,
        ..Default::default()
    };
    assert_eq!(pose.modifier(true, true, PkStatus::Npk), 1.);
    assert_eq!(pose.modifier(false, false, PkStatus::Npk), 1.);
    let air = DefensePose {
        airborne: true,
        ..Default::default()
    };
    assert_eq!(air.modifier(true, false, PkStatus::Npk), 1.);
    for status in [PkStatus::Pk, PkStatus::PkLite] {
        assert_eq!(air.modifier(true, true, status), 0.5);
    }
    let jump = DefensePose {
        moving: true,
        ..air
    };
    assert_eq!(jump.modifier(true, true, PkStatus::Npk), 0.5);
    assert_eq!(jump.modifier(false, false, PkStatus::Npk), 1.);
}
