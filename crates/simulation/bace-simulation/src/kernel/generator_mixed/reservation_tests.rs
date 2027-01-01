use super::*;
use bace_gameplay_api::GeneratorIdentity;

const UNRELATED_ROWS: u32 = 14_000;

fn item_row(id: u32, shape: &Arc<bace_physics::CollisionShape>) -> InventoryItem {
    let Root::Item { mut items, .. } = item(id, shape.clone()) else {
        unreachable!();
    };
    items.pop().unwrap()
}

fn fixture() -> (Kernel, GeneratorIdentity, EntityId, EntityId, EntityId) {
    let (mut kernel, key, shape) = setup();
    kernel.inventory =
        crate::inventory::Inventory::with_row_capacity(16, UNRELATED_ROWS as usize + 3);
    let mut root = item_row(100, &shape);
    root.is_container = true;
    let mut middle = item_row(101, &shape);
    middle.is_container = true;
    middle.place = ItemPlace::Contained {
        container: root.id,
        slot: 0,
        equipped: 0,
    };
    let mut leaf = item_row(102, &shape);
    leaf.place = ItemPlace::Contained {
        container: middle.id,
        slot: 0,
        equipped: 0,
    };
    let (root_id, middle_id, leaf_id) = (root.id, middle.id, leaf.id);
    let receipt = kernel
        .admit_generated_mixed_trees(
            key,
            vec![Root::Item {
                root: root_id,
                items: vec![root, middle, leaf],
                containers: vec![container(root_id), container(middle_id)],
                shape: shape.clone(),
            }],
        )
        .unwrap();
    assert_eq!(receipt.roots, [root_id]);
    assert_eq!(receipt.entities, [root_id, middle_id, leaf_id]);
    for id in 1000..1000 + UNRELATED_ROWS {
        kernel
            .register_inventory_item(item_row(id, &shape))
            .unwrap();
    }
    (kernel, key.generator, root_id, middle_id, leaf_id)
}

#[test]
fn exact_held_descendants_fence_only_the_matching_generator() {
    let (mut kernel, identity, root, middle, leaf) = fixture();
    let unrelated = EntityId(0x8000_0000 | 1000);
    kernel.inventory.hold_region_items(&[unrelated], 1).unwrap();
    let npc_source = EntityId(99);
    kernel
        .inventory
        .hold_npc_source_items(npc_source, 2, &[])
        .unwrap();
    assert!(!kernel.generator_inventory_busy(identity));

    kernel.inventory.hold_region_items(&[leaf], 3).unwrap();
    assert!(!kernel.inventory.reserved(root));
    assert!(!kernel.inventory.reserved(middle));
    assert!(kernel.generator_inventory_busy(identity));
    assert!(!kernel.generator_inventory_busy(GeneratorIdentity {
        incarnation: identity.incarnation + 1,
        ..identity
    }));
    kernel.inventory.release_region_items(3);
    assert!(!kernel.generator_inventory_busy(identity));

    kernel.inventory.release_npc_source_items(npc_source, 2);
    kernel
        .inventory
        .hold_npc_source_items(npc_source, 4, &[leaf])
        .unwrap();
    assert!(kernel.generator_inventory_busy(identity));
    kernel.inventory.release_npc_source_items(npc_source, 4);
    assert!(!kernel.generator_inventory_busy(identity));
    assert!(kernel.inventory.reserved(unrelated));
}

#[test]
#[ignore = "reports isolated generator reservation query time"]
fn generator_reservation_cost_with_14000_unrelated_rows() {
    use std::{hint::black_box, time::Instant};
    let (mut kernel, identity, ..) = fixture();
    let unrelated = (1000..1008)
        .map(|id| EntityId(0x8000_0000 | id))
        .collect::<Vec<_>>();
    kernel.inventory.hold_region_items(&unrelated, 1).unwrap();
    let machine = &kernel.generators.machines[&identity.entity];
    // All reserved rows in this fixture are unrelated world roots. The old
    // probe checked every item and these roots require no parent traversal.
    let scalar = || {
        kernel
            .inventory
            .items()
            .any(|item| kernel.inventory.reserved(item.id) && machine.owns_member(item.id))
    };
    let indexed = || kernel.generator_inventory_busy(identity);
    assert!(!scalar());
    assert!(!indexed());
    let repeated = |probe: &dyn Fn() -> bool| {
        let start = Instant::now();
        for _ in 0..1000 {
            assert!(!black_box(probe)());
        }
        start.elapsed()
    };
    let baseline = repeated(&scalar);
    let held_rows = repeated(&indexed);
    eprintln!(
        "1000 probes, 14003 resident items and 8 holds: scalar {baseline:?}, held rows {held_rows:?}"
    );
}
