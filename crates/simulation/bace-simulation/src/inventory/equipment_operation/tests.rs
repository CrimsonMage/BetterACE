use super::*;

fn source() -> InventoryItem {
    InventoryItem {
        structure: Some(12),
        id: EntityId(0x8000_0001),
        revision: 7,
        template: 900,
        stack_key: 33,
        place: ItemPlace::Contained {
            container: EntityId(1),
            slot: 0,
            equipped: 0,
        },
        stack: 10,
        maximum_stack: 100,
        unit_burden: 5,
        unit_value: 20,
        pack_slot: false,
        is_container: false,
        attuned: false,
        trade_reserved: false,
        active_pet: false,
        unique: false,
        quest_allowed: true,
        valid_wield: 0x100000,
        incompatible_wield: 0,
        wield_requirements_met: true,
    }
}

#[test]
fn fresh_split_to_wield_reserves_source_and_full_new_stack_until_exact_receipt() {
    let mut inventory = Inventory::new(8);
    inventory
        .register_container(InventoryContainer {
            id: EntityId(1),
            revision: 1,
            root_owner: Some(EntityId(1)),
            slots: 16,
            pack_slots: 0,
            burden_limit: 1000,
            accessible: true,
            open: true,
            generation: 1,
        })
        .unwrap();
    let source = source();
    inventory.register_item(source.clone()).unwrap();
    let fresh = InventoryItem {
        id: EntityId(0x8000_0002),
        revision: 0,
        stack: 1,
        ..source.clone()
    };
    let operation = inventory
        .apply_equipment(
            InventoryRequest::SplitToWield {
                item: source.id,
                location: 0x100000,
                amount: 3,
            },
            InventoryAuthority {
                actor: EntityId(1),
                busy: false,
                in_range: true,
                clear_path: true,
                geometry_ready: true,
                drop_validated: false,
                source_view: None,
                destination_view: None,
                new_item: Some(fresh.id),
            },
            Some(bace_inventory::StackSplitPreparation {
                fresh: fresh.clone(),
                source_stackable: true,
                source_stuck: false,
                source_vendor: false,
                destination_corpse: false,
            }),
            false,
        )
        .unwrap();
    let ticket = inventory.pending_ticket(operation).unwrap();
    assert_eq!(ticket.proposal.changes.len(), 2);
    assert_eq!(inventory.item(source.id), Some(&source));
    assert!(inventory.item(fresh.id).is_none());
    assert!(inventory.reserved(source.id));
    assert!(inventory.reserved(fresh.id));
    let receipt = InventoryReceipt {
        operation,
        revisions: ticket
            .proposal
            .changes
            .iter()
            .map(|change| (change.after.id, change.after.revision))
            .collect(),
    };
    inventory.claim(operation).unwrap();
    let mut incomplete = receipt.clone();
    incomplete.revisions.pop();
    assert_eq!(inventory.confirm(&incomplete), Err(Error::InvalidState));
    assert_eq!(inventory.item(source.id), Some(&source));
    assert!(inventory.item(fresh.id).is_none());
    inventory.confirm(&receipt).unwrap();
    let remainder = inventory.item(source.id).unwrap();
    assert_eq!((remainder.stack, remainder.revision), (7, 8));
    let wielded = inventory.item(fresh.id).unwrap();
    assert_eq!((wielded.stack, wielded.revision), (3, 1));
    assert_eq!(wielded.structure, fresh.structure);
    assert_eq!(wielded.stack_key, fresh.stack_key);
    assert_eq!(wielded.unit_burden, fresh.unit_burden);
    assert_eq!(wielded.unit_value, fresh.unit_value);
    assert!(
        matches!(wielded.place, ItemPlace::Contained { container, equipped: 0x100000, .. } if container == EntityId(1))
    );
    assert_eq!(
        inventory
            .equipped_items(EntityId(1))
            .map(|i| i.id)
            .collect::<Vec<_>>(),
        vec![fresh.id]
    );
    assert!(!inventory.reserved(source.id));
    assert!(!inventory.reserved(fresh.id));
}

#[test]
fn ground_equipment_is_one_transfer_and_rejects_stale_or_overweight_requests() {
    let actor = EntityId(1);
    let mut inventory = Inventory::new(8);
    inventory
        .register_container(InventoryContainer {
            id: actor,
            revision: 1,
            root_owner: Some(actor),
            slots: 1,
            pack_slots: 0,
            burden_limit: 50,
            accessible: true,
            open: true,
            generation: 1,
        })
        .unwrap();
    let mut item = source();
    item.place = ItemPlace::World;
    inventory.register_item(item.clone()).unwrap();
    let authority = InventoryAuthority {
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
    let request = InventoryRequest::Equip {
        item: item.id,
        location: 0x100000,
    };
    assert_eq!(
        inventory.apply_equipment(request, authority, None, false),
        Err(Error::OwnershipMismatch)
    );
    let operation = inventory
        .apply_equipment(request, authority, None, true)
        .unwrap();
    let ticket = inventory.pending_ticket(operation).unwrap();
    assert_eq!(ticket.proposal.changes.len(), 1);
    let change = &ticket.proposal.changes[0];
    assert_eq!(change.before.as_ref(), Some(&item));
    assert_eq!(ticket.proposal.actor_burden, 50);
    assert!(matches!(
        change.after.place,
        ItemPlace::Contained {
            container: EntityId(1),
            equipped: 0x100000,
            ..
        }
    ));
    inventory.claim(operation).unwrap();
    let mut receipt = InventoryReceipt {
        operation,
        revisions: vec![(item.id, item.revision)],
    };
    assert!(inventory.confirm(&receipt).is_err());
    assert_eq!(inventory.item(item.id), Some(&item));
    receipt.revisions[0].1 += 1;
    inventory.confirm(&receipt).unwrap();
    assert_eq!(inventory.equipped_items(actor).count(), 1);
    let mut heavy = item;
    heavy.id.0 += 1;
    inventory.register_item(heavy.clone()).unwrap();
    let request = InventoryRequest::Equip {
        item: heavy.id,
        location: 0x01000000,
    };
    assert!(
        inventory
            .apply_equipment(request, authority, None, true)
            .is_err()
    );
    assert_eq!(inventory.item(heavy.id), Some(&heavy));
}

#[test]
fn full_pack_equipment_expiry_fences_other_gear_and_requires_an_exact_receipt() {
    let actor = EntityId(1);
    let mut inventory = Inventory::new(8);
    inventory
        .register_container(InventoryContainer {
            id: actor,
            revision: 1,
            root_owner: Some(actor),
            slots: 1,
            pack_slots: 0,
            burden_limit: 1000,
            accessible: true,
            open: true,
            generation: 1,
        })
        .unwrap();
    let packed = source();
    let worn = |id, location| InventoryItem {
        id: EntityId(id),
        valid_wield: location,
        place: ItemPlace::Contained {
            container: actor,
            slot: location,
            equipped: location,
        },
        ..source()
    };
    let spent = worn(0x8000_0002, 0x100000);
    let retained = worn(0x8000_0003, 0x0100_0000);
    for item in [&packed, &spent, &retained] {
        inventory.register_item(item.clone()).unwrap();
    }

    let ordinary = inventory.apply_equipment(
        InventoryRequest::Move {
            item: spent.id,
            container: actor,
            placement: 0,
        },
        InventoryAuthority {
            actor,
            busy: false,
            in_range: true,
            clear_path: true,
            geometry_ready: true,
            drop_validated: false,
            source_view: None,
            destination_view: None,
            new_item: None,
        },
        None,
        false,
    );
    assert_eq!(ordinary, Err(Error::Capacity));
    assert_eq!(
        inventory.expire_equipment(actor, packed.id, packed.revision),
        Err(Error::InvalidEquip)
    );
    assert_eq!(
        inventory.expire_equipment(actor, spent.id, spent.revision - 1),
        Err(Error::InvalidEquip)
    );

    let operation = inventory
        .expire_equipment(actor, spent.id, spent.revision)
        .unwrap();
    assert!(inventory.reserved(retained.id));
    assert!(inventory.reserved(spent.id));
    let ticket = inventory.pending_ticket(operation).unwrap();
    assert_eq!(ticket.proposal.actor_burden, 100);
    assert_eq!(ticket.proposal.changes.len(), 1);
    let change = &ticket.proposal.changes[0];
    assert_eq!(change.before.as_ref(), Some(&spent));
    assert_eq!(change.after.place, ItemPlace::Removed);
    assert_eq!(change.after.stack, 0);

    inventory.claim(operation).unwrap();
    inventory.reject(operation).unwrap();
    assert_eq!(inventory.item(spent.id), Some(&spent));
    assert!(!inventory.reserved(retained.id));
    let operation = inventory
        .expire_equipment(actor, spent.id, spent.revision)
        .unwrap();
    inventory.claim(operation).unwrap();
    let mut receipt = InventoryReceipt {
        operation,
        revisions: vec![(spent.id, spent.revision)],
    };
    assert_eq!(inventory.confirm(&receipt), Err(Error::InvalidState));
    assert_eq!(inventory.item(spent.id), Some(&spent));
    receipt.revisions[0].1 += 1;
    inventory.confirm(&receipt).unwrap();
    assert!(inventory.item(spent.id).is_none());
    assert!(!inventory.reserved(retained.id));
    assert_eq!(inventory.item(retained.id), Some(&retained));
    assert_eq!(inventory.item(packed.id), Some(&packed));
}
