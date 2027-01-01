use super::*;

#[test]
fn pinned_ace_armor_modifiers_match_the_compiled_methods() {
    let mut count = 0;
    for row in include_str!("../../../tests/fixtures/armor_bypass.csv")
        .lines()
        .filter(|l| !l.starts_with('#'))
    {
        let fields: Vec<_> = row.split(',').collect();
        let level = |i: usize| match fields[i] {
            "-1" => None,
            value => Some(value.parse::<u8>().unwrap()),
        };
        let actual = match fields[0] {
            "Melee" | "Missile" => {
                let kind = if fields[0] == "Melee" {
                    PhysicalKind::Melee
                } else {
                    PhysicalKind::Missile
                };
                retained_armor(kind, fields[1].parse().unwrap(), true, None, None)
            }
            "Cleave" => retained_armor(PhysicalKind::Melee, 0, false, level(1), level(2)),
            _ => panic!("{row}"),
        };
        let expected = f32::from_bits(fields[3].parse().unwrap());
        assert_eq!(actual.unwrap_or(1.), f64::from(expected), "{row}");
        count += 1;
    }
    assert_eq!(count, 70);
}
