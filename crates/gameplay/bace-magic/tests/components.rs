use bace_magic::{MagicFormulaError, component_burn_rate, foci_formula};

#[test]
fn component_savings_slow_down_above_99_9_percent_conservation() {
    // One-quarter loss, power 10 and full destruction reach 1 in 1,000 at 2,500.
    let rate = |skill| component_burn_rate(0.25, 1., 10, skill).unwrap();
    assert_eq!(rate(5), 0.25);
    assert_eq!(rate(250), f64::from(0.01_f32));
    assert_eq!(rate(500), f64::from(0.005_f32));
    assert_eq!(rate(1000), f64::from(0.0025_f32));
    assert_eq!(rate(2500), 0.001);
    assert!((rate(5000) - 0.0005773502691896258).abs() < 1e-15);
    let mut reduction = rate(2499) - rate(2500);
    for skill in 2501..=10_000 {
        let saving = rate(skill - 1) - rate(skill);
        assert!(saving > 0. && saving < reduction, "{skill}");
        reduction = saving;
    }
    assert!(rate(u32::MAX) < rate(u32::MAX - 1));
    assert!(1.0 - rate(u32::MAX) < 1.0);
    assert_eq!(component_burn_rate(0.5, 0.5, 10, 5000), Ok(rate(5000)));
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
