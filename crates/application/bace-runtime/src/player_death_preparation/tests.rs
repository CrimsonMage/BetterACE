use super::{WeenieV1, needs_split};
use bace_content::Property;

#[test]
fn only_ranked_stacks_need_a_fresh_item_for_death() {
    // ACE Player_Death.cs. See bace-interactions/tests/death_items.rs
    // for the corresponding selection vectors.
    let mut state = WeenieV1 {
        schema_version: 1,
        weenie_id: 38849,
        class_name: "raiderlightningarrow".into(),
        weenie_type: 5,
        last_modified: None,
        properties: Default::default(),
    };
    state.properties.ints = vec![
        Property { id: 12, value: 10 },
        Property { id: 114, value: 1 },
    ];
    assert!(needs_split(&state));
    for (status, split) in [(-2, false), (-1, false), (0, true), (1, false), (2, false)] {
        state.properties.ints.push(Property {
            id: 33,
            value: status,
        });
        assert_eq!(needs_split(&state), split);
        state.properties.ints.pop();
    }
    state.weenie_id = 273;
    assert!(!needs_split(&state));
    state.weenie_id = 38849;
    state.properties.ints[0].value = 1;
    assert!(!needs_split(&state));
}
