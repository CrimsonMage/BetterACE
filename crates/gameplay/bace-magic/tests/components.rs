use bace_magic::{MagicFormulaError, component_burn_rate, foci_formula};

#[test]
fn component_savings_slow_down_after_the_last_half_percent() {
    // One-quarter loss, power 10 and full destruction reach 1 in 200 at 500.
    let rate = |skill| component_burn_rate(0.25, 1., 10, skill).unwrap();
    assert_eq!(rate(5), 0.25);
    assert_eq!(rate(250), f64::from(0.01_f32));
    assert_eq!(rate(500), 0.005);
    assert!((rate(1000) - 0.002886751345948129).abs() < 1e-15);
    let mut reduction = rate(499) - rate(500);
    for skill in 501..=10_000 {
        let saving = rate(skill - 1) - rate(skill);
        assert!(saving > 0. && saving < reduction, "{skill}");
        reduction = saving;
    }
    assert!(rate(u32::MAX) < rate(u32::MAX - 1));
    assert!(1.0 - rate(u32::MAX) < 1.0);
    assert_eq!(component_burn_rate(0.5, 0.5, 10, 1000), Ok(rate(1000)));
}

#[test]
fn authored_zeros_stay_free_and_tiny_positive_components_still_burn() {
    for (base, modifier, power) in [(0., 1., 10), (0.25, 0., 10), (0.25, 1., 0)] {
        assert_eq!(component_burn_rate(base, modifier, power, 100), Ok(0.));
    }
    let tiny = f32::MIN_POSITIVE;
    assert!(component_burn_rate(tiny, tiny, 1, u32::MAX).unwrap() > 0.);
    assert_eq!(
        component_burn_rate(0.25, 1., 10, 0),
        Err(MagicFormulaError::InvalidSkill)
    );
    assert!(component_burn_rate(f32::INFINITY, 1., 10, 100).is_err());
}

#[test]
fn original_ace_foci_formula_vectors() {
    for row in include_str!("fixtures/foci.csv")
        .lines()
        .filter(|l| !l.starts_with('#'))
    {
        let (input, expected) = row.split_once('=').unwrap();
        let parse = |s: &str| {
            s.split(';')
                .filter(|v| !v.is_empty())
                .map(|v| v.parse::<u32>().unwrap())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            foci_formula(&parse(input)).unwrap(),
            parse(expected),
            "{row}"
        );
    }
    assert!(foci_formula(&[1; 9]).is_err());
}
