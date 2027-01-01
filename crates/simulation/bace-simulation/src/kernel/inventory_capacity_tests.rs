use super::*;
use bace_gameplay_api::{InventoryRejection, InventoryRequest};
use bace_inventory::{InventoryAuthority, InventoryContainer, InventoryItem, ItemPlace};

fn starter_item(actor: EntityId, slot: u32) -> InventoryItem {
    InventoryItem {
        id: EntityId(0x8000_0000 + actor.0 * 16 + slot),
        revision: 1,
        template: 12748,
        structure: None,
        stack_key: 1,
        place: ItemPlace::Contained {
            container: actor,
            slot,
            equipped: 0,
        },
        stack: 1,
        maximum_stack: 1,
        unit_burden: 1,
        unit_value: 1,
        pack_slot: false,
        is_container: false,
        attuned: false,
        trade_reserved: false,
        active_pet: false,
        unique: false,
        quest_allowed: true,
        valid_wield: 0,
        incompatible_wield: 0,
        wield_requirements_met: true,
    }
}

#[test]
fn hosted_starter_inventories_keep_item_metadata_without_growing_event_queues() {
    let mut kernel = Kernel::new_hosted(World::default(), 8, 1000).unwrap();
    for actor in (1..=1000).map(EntityId) {
        let root = InventoryContainer {
            id: actor,
            revision: 1,
            root_owner: Some(actor),
            slots: 14,
            pack_slots: 0,
            burden_limit: 100,
            accessible: true,
            open: true,
            generation: 1,
        };
        let items: Vec<_> = (0..14).map(|slot| starter_item(actor, slot)).collect();
        let prepared = kernel
            .inventory
            .prepare_player_admission(actor, &items, &[root])
            .unwrap();
        kernel.inventory.adopt_player_admission(prepared);
        for (order, item) in items.iter().enumerate() {
            kernel
                .register_magic_registry(
                    item.id,
                    bace_magic::EnchantmentRegistry::new(512).unwrap(),
                    true,
                )
                .unwrap();
            kernel
                .register_item_experience(crate::item_experience::PreparedItemExperience {
                    item: item.id,
                    actor,
                    name: "Starter item".into(),
                    experience: None,
                    set: None,
                    set_uses_item_levels: false,
                    equipment_order: order as u64 + 1,
                })
                .unwrap();
        }
    }
    assert_eq!(kernel.inventory.items().count(), 14_000);
    assert_eq!(kernel.item_experience.items.len(), 14_000);
    assert_eq!(kernel.item_experience.event_capacity, 4096);
    let newest = starter_item(EntityId(1000), 13).id;
    assert!(kernel.magic.registry(newest).unwrap().entries().is_empty());
    assert_eq!(
        kernel.item_experience(newest).unwrap().actor,
        EntityId(1000)
    );

    let authority = |actor| InventoryAuthority {
        actor,
        busy: false,
        in_range: true,
        clear_path: true,
        geometry_ready: true,
        drop_validated: false,
        source_view: None,
        destination_view: None,
        new_item: None,
    };
    let first = EntityId(1);
    let last = EntityId(1000);
    assert_eq!(
        kernel.inventory.apply_owned(
            InventoryRequest::Move {
                item: starter_item(last, 13).id,
                container: first,
                placement: 0,
            },
            authority(first),
            None,
        ),
        Err(InventoryRejection::MissingItem)
    );
    for (index, actor) in [1, 1000, 200, 800, 300, 700, 400, 600, 500]
        .into_iter()
        .map(EntityId)
        .enumerate()
    {
        let move_item = InventoryRequest::Move {
            item: starter_item(actor, 13).id,
            container: actor,
            placement: 0,
        };
        let result = kernel
            .inventory
            .apply_owned(move_item, authority(actor), None);
        if index < 8 {
            result.unwrap();
        } else {
            assert_eq!(result, Err(InventoryRejection::Capacity));
        }
    }
    assert_eq!(kernel.inventory.items().count(), 14_000);
}

#[test]
fn hosted_and_fixture_row_bounds_still_reject_overflow() {
    let mut hosted = Kernel::new_hosted(World::default(), 2, 1).unwrap();
    let mut fixture = Kernel::new(World::default(), 2).unwrap();
    for (owner, limit) in [(&mut hosted, 34), (&mut fixture, 2)] {
        for slot in 0..limit {
            let mut item = starter_item(EntityId(1), slot);
            item.place = ItemPlace::World;
            owner.register_inventory_item(item).unwrap();
        }
        let mut overflow = starter_item(EntityId(1), limit);
        overflow.place = ItemPlace::World;
        assert_eq!(
            owner.register_inventory_item(overflow),
            Err(InventoryRejection::Capacity)
        );
    }
}

#[test]
fn live_pickup_and_drop_use_exact_local_rows_in_a_large_inventory_owner() {
    const UNRELATED_ROWS: u32 = 14_000;
    let mut kernel = Kernel::new_hosted(World::default(), 64, 1000).unwrap();
    let actor = EntityId(1);
    let corpse = EntityId(0x8000_0001);
    let root = InventoryContainer {
        id: actor,
        revision: 1,
        root_owner: Some(actor),
        slots: 20,
        pack_slots: 0,
        burden_limit: 100,
        accessible: true,
        open: true,
        generation: 1,
    };
    kernel.register_inventory_container(root).unwrap();
    kernel
        .register_inventory_container(InventoryContainer {
            id: corpse,
            root_owner: None,
            generation: 7,
            ..root
        })
        .unwrap();
    for id in 0x9000_0000..0x9000_0000 + UNRELATED_ROWS {
        let mut unrelated = starter_item(actor, 0);
        unrelated.id = EntityId(id);
        unrelated.place = ItemPlace::World;
        kernel.register_inventory_item(unrelated).unwrap();
    }
    let mut body = starter_item(actor, 0);
    body.id = corpse;
    body.place = ItemPlace::World;
    body.is_container = true;
    kernel.register_inventory_item(body.clone()).unwrap();
    let [token, sibling] = [0, 1].map(|slot| {
        let mut row = starter_item(actor, slot);
        row.place = ItemPlace::Contained {
            container: corpse,
            slot,
            equipped: 0,
        };
        kernel.register_inventory_item(row.clone()).unwrap();
        row
    });
    let request = InventoryRequest::Move {
        item: token.id,
        container: actor,
        placement: 0,
    };
    let mut authority = InventoryAuthority {
        actor,
        busy: false,
        in_range: true,
        clear_path: true,
        geometry_ready: true,
        drop_validated: false,
        source_view: Some(7),
        destination_view: None,
        new_item: None,
    };
    assert_eq!(
        kernel.inventory.apply_live_pickup(
            request,
            authority,
            None,
            corpse,
            &[body.clone(), token.clone()],
        ),
        Err(InventoryRejection::StaleSnapshot)
    );
    let inspected = [body, token.clone(), sibling.clone()];
    authority.source_view = Some(6);
    assert_eq!(
        kernel
            .inventory
            .apply_live_pickup(request, authority, None, corpse, &inspected),
        Err(InventoryRejection::StaleView)
    );
    authority.source_view = Some(7);
    let operation = kernel
        .inventory
        .apply_live_pickup(request, authority, None, corpse, &inspected)
        .unwrap();
    let ticket = kernel.inventory.pending_ticket(operation).unwrap();
    assert_eq!(ticket.proposal.changes.len(), 2);
    let revisions = ticket
        .proposal
        .changes
        .iter()
        .map(|change| (change.after.id, change.after.revision))
        .collect();
    kernel.inventory.claim(operation).unwrap();
    kernel
        .inventory
        .confirm(&crate::InventoryReceipt {
            operation,
            revisions,
        })
        .unwrap();
    assert_eq!(
        kernel.inventory_item(token.id).unwrap().place,
        ItemPlace::Contained {
            container: actor,
            slot: 0,
            equipped: 0
        }
    );
    assert_eq!(
        kernel.inventory_item(sibling.id).unwrap().place,
        ItemPlace::Contained {
            container: corpse,
            slot: 0,
            equipped: 0
        }
    );
    authority.source_view = None;
    authority.drop_validated = true;
    let drop = kernel
        .inventory
        .apply_owned(InventoryRequest::Drop { item: token.id }, authority, None)
        .unwrap();
    let ticket = kernel.inventory.pending_ticket(drop).unwrap();
    assert_eq!(ticket.proposal.changes[0].after.place, ItemPlace::World);
    assert_eq!(
        kernel.inventory.items().count(),
        UNRELATED_ROWS as usize + 3
    );
}
