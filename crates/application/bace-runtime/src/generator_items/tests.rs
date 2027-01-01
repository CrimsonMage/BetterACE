use super::*;
use bace_types::EntityId;

fn project(wcid: u32, kind: u32, ints: &[(u32, i32)]) -> Result<InventoryContainer, String> {
    let mut template = WeenieV1 {
        schema_version: 1,
        weenie_id: wcid,
        class_name: "capacity_test".into(),
        weenie_type: kind,
        last_modified: None,
        properties: Default::default(),
    };
    template.properties.ints = ints
        .iter()
        .map(|&(id, value)| Property { id, value })
        .collect();
    let (_, container) =
        prepare_inventory_item(&template, EntityId(0x80000001), 1, ItemPlace::World)?;
    Ok(container.expect("container subtype"))
}

#[test]
fn outdoor_containers_accept_authored_capacity_sentinels() {
    // Patches v0.9.295 rottingcorpse and chestglitterlow. Pinned ACE
    // WorldObject_Properties.cs casts Int6/7 to byte? before the comparisons
    // in Container.TryAddToInventory (Container.cs:517,527).
    for (wcid, kind) in [(4180, 21), (1918, 20)] {
        let container = project(wcid, kind, &[(6, -1), (7, -1)]).unwrap();
        assert_eq!((container.slots, container.pack_slots), (255, 255));
    }
    let chest = project(1918, 20, &[]).unwrap();
    assert_eq!((chest.slots, chest.pack_slots), (120, 10));
    let chest = project(1918, 20, &[(6, 0), (7, 3)]).unwrap();
    assert_eq!((chest.slots, chest.pack_slots), (0, 3));
}

#[test]
fn capacity_sentinel_is_scoped_to_specific_fields_and_types() {
    let corpse = project(21, 14, &[(6, -1), (7, -1)]).unwrap();
    assert_eq!((corpse.slots, corpse.pack_slots), (120, 10));
    let creature = project(1, 10, &[(6, -1), (7, -1)]).unwrap();
    assert_eq!((creature.slots, creature.pack_slots), (0, 0));
    for field in [6, 7] {
        assert!(project(1918, 20, &[(field, -2)]).is_err());
        assert!(project(4180, 21, &[(field, i32::MIN)]).is_err());
    }
    assert!(project(4180, 21, &[(12, -1)]).is_err());
}
