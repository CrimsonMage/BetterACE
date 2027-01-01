use bace_magic::{MagicFormulaError, item_resisted, resisted};

#[test]
fn magic_defense_keeps_the_ace_roll_comparison_and_slows_above_99_9_percent() {
    // SkillCheck.GetSkillChance from ACE 47edade3, bace-combat's skill.csv.
    for (defense, hit) in [
        (0, 0.5),
        (50, 0.18242552380635635),
        (150, 0.010986942630593188),
    ] {
        assert_eq!(resisted(0, defense, hit), Ok((true, 1.0 - hit)));
        assert!(!resisted(0, defense, hit - 1e-12).unwrap().0);
    }
    for (lead, low, high) in [
        (176, 0.00506, 0.00507),
        (177, 0.004917, 0.004918),
        (200, 0.002472, 0.002473),
        (230, 0.001006, 0.001007),
        (231, 0.0009773, 0.0009774),
        (1000, 0.0000415, 0.0000416),
        (i32::MAX as u32, 1.55e-11, 1.56e-11),
    ] {
        let (blocked, chance) = resisted(0, lead, low).unwrap();
        assert!(!blocked && chance < 1.0);
        assert!(resisted(0, lead, high).unwrap().0);
    }
    assert_eq!(
        resisted(0, u32::MAX, 0.),
        Err(MagicFormulaError::InvalidSkill)
    );
    assert_eq!(
        resisted(1, 1, f64::NAN),
        Err(MagicFormulaError::InvalidDraw)
    );
}

#[test]
fn inherent_item_resistance_still_uses_the_original_skill_check() {
    assert_eq!(item_resisted(100, 400, 0.0002), Ok(true));
    assert!(!resisted(100, 400, 0.0002).unwrap().0);
}
