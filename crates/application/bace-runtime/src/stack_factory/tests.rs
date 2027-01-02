use super::*;
use crate::game_inventory::set;

#[test]
fn merging_cannot_refresh_rebind_or_erase_credit() {
    let mut original = WeenieV1 {
        schema_version: 1,
        weenie_id: 100,
        class_name: "arrows".into(),
        weenie_type: 51,
        last_modified: None,
        properties: Default::default(),
    };
    set(&mut original.properties.ints, 11, 100);
    set(&mut original.properties.ints, 98, 1000);
    let mut newer = original.clone();
    set(&mut newer.properties.ints, 98, 1001);
    assert!(same_stack_bindings(&original, &newer));
    set(&mut original.properties.ints, 267, 600);
    assert!(!same_stack_bindings(&original, &newer));
    set(&mut newer.properties.ints, 267, 600);
    assert!(!same_stack_bindings(&original, &newer));

    let prepare = |state: &WeenieV1, id| {
        prepare_split_stack(state, 1, EntityId(id), 3, ItemPlace::World, true)
            .unwrap()
            .frozen
    };
    let source = EntityId(0x80000001);
    let target = EntityId(0x80000002);
    let check = |other: &WeenieV1| {
        let rows = [prepare(&original, source.0), prepare(other, target.0)];
        check_stack_bindings(&rows, source, target)
    };
    assert!(check(&original).is_ok());
    assert!(check(&newer).is_err());
    for id in [17, 31, 38] {
        let mut bound = original.clone();
        set(&mut bound.properties.instance_ids, id, 0x50000009);
        assert!(check(&bound).is_err());
        let mut transferred = bound.clone();
        set(&mut transferred.properties.instance_ids, id, 0x50000010);
        assert!(!same_stack_bindings(&bound, &transferred));
    }
    let mut signed = original.clone();
    set(&mut signed.properties.strings, 25, "Ada".into());
    assert!(check(&signed).is_err());
}
