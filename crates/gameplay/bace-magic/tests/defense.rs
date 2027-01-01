use bace_magic::{MagicFormulaError, item_resisted, resisted};

#[test]
fn magic_defense_keeps_the_ace_threshold_and_extends_the_last_half_percent() {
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
        (177, 0.004918, 0.004919),
        (200, 0.00293, 0.00294),
        (1000, 0.00019, 0.00020),
        (i32::MAX as u32, 7.7e-11, 7.9e-11),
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
    assert_eq!(item_resisted(100, 400, 0.0005), Ok(true));
    assert!(!resisted(100, 400, 0.0005).unwrap().0);
}
