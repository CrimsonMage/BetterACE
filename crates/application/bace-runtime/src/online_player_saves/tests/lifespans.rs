use super::*;

#[test]
fn index_preserves_offline_age_retries_busy_items_and_drops_retired_or_detached_rows() {
    let mut service = service();
    let actor = 0x50000007;
    let first = 0x80000008;
    let second = first + 1;
    let make = |id, slot| {
        let mut row = ItemSaveV4::migrate_v2(ItemSaveV2 {
            entity: entity(id, 1),
            placement: ItemPlacementV2::Contained {
                container: actor,
                slot,
                pack_slot: false,
                equipped: 0,
            },
        })
        .unwrap();
        crate::game_inventory::set(&mut row.entity.state.properties.ints, 267, 60);
        bace_inventory::lifespan::stamp_new(&mut row.entity.state, 10_000);
        row
    };
    let mut last = make(second, 1);
    service
        .register_inventory(actor, vec![(make(first, 0), 1), (last.clone(), 1)])
        .unwrap();
    assert_eq!(service.due_item(69_000), None);
    assert_eq!(service.due_item(69_001), Some((actor, first)));
    assert_eq!(service.due_item(69_001), Some((actor, second)));
    assert_eq!(service.due_item(74_000), None);
    service.begin_critical(&[actor]).unwrap();
    last.entity.mutation_revision += 1;
    last.placement = ItemPlacementV2::Removed;
    service
        .finish_critical_for(
            &[actor],
            &[SaveSnapshot {
                object_id: second,
                expected_version: 2,
                mutation_revision: 2,
                bytes: last.encode().unwrap(),
            }],
        )
        .unwrap();
    assert_eq!(service.due_item(74_001), Some((actor, first)));
    assert_eq!(service.due_item(74_001), None);
    service.forget_clean(actor).unwrap();
    assert_eq!(service.due_item(200_000), None);
}
