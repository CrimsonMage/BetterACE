use bace_character::stamina_regeneration;

#[test]
fn ace_stamina_rate_and_fractional_carry_follow_heartbeat_stance() {
    assert_eq!(stamina_regeneration(3.0, false, 1.0, 0.0), Some((3, 0.0)));
    assert_eq!(stamina_regeneration(3.0, true, 1.0, 0.0), Some((1, 0.5)));
    assert_eq!(stamina_regeneration(3.0, true, 1.0, 0.5), Some((2, 0.0)));
    assert_eq!(stamina_regeneration(3.0, false, 1.5, 0.0), Some((4, 0.5)));
    assert_eq!(stamina_regeneration(3.0, false, f32::NAN, 0.0), None);
}

// ACE 47edade3 Creature_Vitals.cs. Base rate 2, no attribute or enchantment bonus.
#[test]
fn rest_stances_modify_health_and_stamina_but_only_sleeping_ranks_change_mana() {
    use bace_character::PlayerRegeneration;
    use bace_gameplay_api::VitalId::*;
    for (motion, rank, expected) in [
        (0, 2, [2, 2, 2]),
        (0x4400_0007, 2, [1, 1, 2]),
        (0x4100_0012, 2, [4, 4, 2]),
        (0x4300_00f7, 2, [4, 4, 2]),
        (0x4100_0013, 2, [5, 5, 2]),
        (0x4300_013d, 2, [5, 5, 2]),
        (0x4300_013e, 2, [5, 5, 2]),
        (0x4300_013f, 2, [5, 5, 2]),
        (0x4100_0014, 0, [6, 6, 2]),
        (0x4100_0014, 1, [12, 12, 4]),
        (0x4100_0014, 2, [18, 18, 6]),
        (0x4100_0014, 3, [6, 6, 2]),
        (0x1300_0092, 2, [2, 2, 2]), // one-shot Kneel emote
    ] {
        let player = PlayerRegeneration {
            forward_motion: motion,
            faster_regen: rank,
            ..Default::default()
        };
        assert_eq!(
            [MaxHealth, MaxStamina, MaxMana].map(|pool| player.tick(pool, 2., 1., 0.).unwrap().0),
            expected,
        );
    }
}

#[test]
fn health_attributes_are_base_only_capped_and_multiplied_before_fractional_carry() {
    use bace_character::PlayerRegeneration;
    use bace_gameplay_api::VitalId::*;
    let mut player = PlayerRegeneration {
        base_strength: 100,
        base_endurance: 200,
        forward_motion: 0x4100_0013,
        ..Default::default()
    };
    assert_eq!(player.tick(MaxHealth, 1., 1.5, 0.25), Some((5, 0.875)));
    assert_eq!(player.tick(MaxStamina, 1., 1.5, 0.25), Some((4, 0.0)));
    assert_eq!(player.tick(MaxMana, 1., 1.5, 0.25), Some((1, 0.75)));
    player.combat = true;
    assert_eq!(player.tick(MaxHealth, 1., 1., 0.), Some((0, 0.75)));
    player.base_endurance = 500;
    assert_eq!(player.tick(MaxHealth, 200., 1., 0.).unwrap().0, 209); // 2.1f32
    assert_eq!(player.tick(MaxHealth, f64::INFINITY, 1., 0.), None);
    assert_eq!(player.tick(MaxHealth, -1., 1., 0.), None);
    assert_eq!(player.tick(MaxMana, 5., 1., 1.), None);
}
