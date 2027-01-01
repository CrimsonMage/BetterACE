use bace_gameplay_api::DefenseCheck;

#[test]
fn the_curve_has_no_cap_or_jump_at_the_transition() {
    assert!(!DefenseCheck::uses_extended_curve(300, 530));
    assert!(DefenseCheck::uses_extended_curve(300, 531));
    for kind in [DefenseCheck::Physical, DefenseCheck::Magic] {
        let mut previous = kind.hit_chance(0, 230);
        assert!(previous > 0.001);
        let mut last_gain = kind.hit_chance(0, 229) - previous;
        for lead in 231..=100_000 {
            let hit = kind.hit_chance(0, lead);
            let gain = previous - hit;
            assert!(hit < 0.001 && gain > 0.0 && gain < last_gain, "{lead}");
            last_gain = gain;
            previous = hit;
        }
        let extreme = kind.hit_chance(0, u32::MAX);
        assert!(extreme < kind.hit_chance(0, u32::MAX - 1));
        assert!(extreme > f64::EPSILON && 1.0 - extreme < 1.0);
    }
}
