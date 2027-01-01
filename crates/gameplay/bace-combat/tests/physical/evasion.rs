use super::*;

#[test]
fn melee_and_missiles_can_land_even_against_extreme_defense() {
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
    let mut selected = select_melee(&a, 2, 0.5, false).unwrap();
    selected.skill_level = 300;
    let mut d = prepared(true);
    d.skills.insert(1, (7, d.skills[0].1));
    for (defense, multiplier, hit, miss) in [
        (476, 1.0, 0.00506, 0.00507),
        (477, 1.0, 0.004917, 0.004918),
        (500, 1.0, 0.002472, 0.002473),
        (530, 1.0, 0.001006, 0.001007),
        (531, 1.0, 0.0009773, 0.0009774),
        (1300, 1.0, 0.0000415, 0.0000416),
        (i32::MAX as u32, 1.0, 1.55e-11, 1.56e-11),
        // Both exceed signed skill storage. The second also exceeds u32.
        (1_500_000_000, 1.5, 1.48e-11, 1.49e-11),
        (i32::MAX as u32, 100.0, 1.55e-13, 1.56e-13),
    ] {
        d.melee_defense_modifier = multiplier;
        d.missile_defense_modifier = multiplier;
        for kind in [PhysicalKind::Melee, PhysicalKind::Missile] {
            // Only the defense corresponding to this attack has the high value.
            d.skills[0].1.current = if kind == PhysicalKind::Melee {
                defense
            } else {
                1
            };
            d.skills[1].1.current = if kind == PhysicalKind::Missile {
                defense
            } else {
                1
            };
            for (evade, expected) in [(hit, false), (miss, true)] {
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
                    defender_in_combat: true,
                    defender_pose: Default::default(),
                    rolls: PhysicalRolls { evade, ..rolls() },
                })
                .unwrap();
                assert_eq!(contact.evaded(), expected, "{kind:?} {defense} {evade}");
            }
        }
    }
}
