//! Deterministic vectors from the pinned ACE C# source (oracle/mana_generate.py).
#[test]
fn mana_conversion_matches_ace_cost_and_draw_count() {
    let mut count = 0;
    for line in include_str!("fixtures/mana.csv")
        .lines()
        .filter(|row| !row.starts_with('#'))
    {
        let cells: Vec<_> = line.split(',').collect();
        let int = |i: usize| cells[i].parse::<u32>().unwrap();
        let draw = |i: usize| cells[i].parse::<f32>().unwrap();
        let draws = [draw(3), draw(4), draw(5)];
        let used = int(7) as usize;
        assert_eq!(
            bace_magic::mana_cost(int(0), int(1), int(2), &draws[..used]),
            Ok((int(6), used)),
            "{line}"
        );
        count += 1;
    }
    assert_eq!(count, 144);
}
