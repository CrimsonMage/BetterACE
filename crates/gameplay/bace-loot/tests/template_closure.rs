//! Expected WCIDs come from original C# field initializers executed by .NET,
//! independently of the declaration walker and Rust table-dispatch implementation.
mod table_support;
#[test]
fn cold_template_closure_covers_original_csharp_wcid_and_gem_leaves() {
    table_support::install_tables();
    // Pinned ACE WeenieClassName.coinstack and the encapsulated spirit in
    // the C# RollWcid selection fixture bypass the typed leaf tables.
    let mut expected = std::collections::BTreeSet::from([273, 49485]);
    for line in include_str!("fixtures/ace-tables.csv")
        .lines()
        .filter(|line| !line.starts_with('#'))
    {
        let fields: Vec<_> = line.split('|').collect();
        if fields[0] == "gem"
            || (matches!(fields[0], "chance" | "sequence")
                && fields[1].split('.').next().unwrap().contains("Wcids")
                && fields[1] != "SpellComponentWcids.level8SpellComponentChance")
        {
            expected.insert(fields[2].parse::<u32>().unwrap());
        }
    }
    let actual = bace_loot::pinned_treasure_templates().unwrap();
    assert!(actual.len() > 1400 && actual.len() < 2000);
    assert_eq!(actual, expected.into_iter().collect::<Vec<_>>());
    assert!(
        !actual.contains(&1),
        "Boolean chance selectors are not template IDs"
    );
}

#[test]
fn every_nonempty_csharp_selection_has_a_prepared_template() {
    table_support::install_tables();
    let actual = bace_loot::pinned_treasure_templates().unwrap();
    for row in include_str!("fixtures/selection.csv")
        .lines()
        .filter(|line| !line.starts_with('#') && !line.is_empty())
    {
        let id = row.split('|').nth(8).unwrap().parse::<u32>().unwrap();
        assert!(id == 0 || actual.binary_search(&id).is_ok(), "{row}");
    }
}
