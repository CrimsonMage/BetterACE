use bace_inventory::{InventoryContainer, InventoryItem, InventoryView, ItemPlace};
use bace_types::EntityId;
fn item(id: u32, container: u32, slot: u32) -> InventoryItem {
    InventoryItem {
        structure: None,
        id: EntityId(id),
        revision: 1,
        template: 100,
        stack_key: 1,
        place: ItemPlace::Contained {
            container: EntityId(container),
            slot,
            equipped: 0,
        },
        stack: 1,
        maximum_stack: 10,
        unit_burden: 2,
        unit_value: 3,
        pack_slot: false,
        is_container: false,
        attuned: false,
        trade_reserved: false,
        active_pet: false,
        unique: false,
        quest_allowed: true,
        valid_wield: 0,
        incompatible_wield: 0,
        wield_requirements_met: false,
    }
}
fn container(id: u32, slots: u32) -> InventoryContainer {
    InventoryContainer {
        id: EntityId(id),
        revision: 3,
        root_owner: Some(EntityId(id)),
        slots,
        pack_slots: 2,
        burden_limit: 1000,
        accessible: true,
        open: false,
        generation: 1,
    }
}
use bace_gameplay_api::InventoryRejection as E;
const PARTIES: [EntityId; 2] = [EntityId(1), EntityId(2)];

#[test]
fn full_bags_exchange_atomically_and_stale_offers_fail() {
    let mut items = [item(10, 1, 0), item(11, 2, 0)];
    let containers = [container(1, 1), container(2, 1)];
    let view = InventoryView {
        items: &items,
        containers: &containers,
    };
    let offer = |i: usize| view.exchange_offer(PARTIES[i], items[i].id, None).unwrap();
    let a = [offer(0)];
    let b = [offer(1)];
    assert!(view.propose_exchange(PARTIES, [&a, &[]], None).is_err());
    let plan = view.propose_exchange(PARTIES, [&a, &b], None).unwrap();
    assert_eq!(
        plan.transfers,
        [(EntityId(10), EntityId(1)), (EntityId(11), EntityId(2))]
    );
    assert_eq!(plan.proposal.changes.len(), 2);
    for c in plan.proposal.changes {
        assert_eq!(c.after.revision, 2);
        assert_eq!(
            c.after.place,
            if c.after.id == items[0].id {
                items[1].place
            } else {
                items[0].place
            }
        );
    }
    items[0].revision += 1;
    let changed = InventoryView {
        items: &items,
        containers: &containers,
    };
    assert_eq!(
        changed
            .propose_exchange(PARTIES, [&a, &b], None)
            .unwrap_err(),
        E::StaleSnapshot
    );
}
#[test]
fn partial_gift_requires_fresh_exact_stack_and_enforces_receiver_burden() {
    let mut source = item(10, 1, 0);
    source.stack = 10;
    let items = [source];
    let mut containers = [container(1, 1), container(2, 1)];
    let view = InventoryView {
        items: &items,
        containers: &containers,
    };
    let gift = |n| view.exchange_offer(PARTIES[0], items[0].id, Some(n));
    for n in [0, 11, u32::MAX] {
        assert_eq!(gift(n), Err(E::InvalidCount))
    }
    let a = [gift(9).unwrap()];
    let proposal = |fresh| view.propose_exchange(PARTIES, [&a, &[]], fresh);
    assert_eq!(proposal(None).unwrap_err(), E::InvalidCount);
    let mut split = item(0x80000010, 2, 0);
    split.revision = 0;
    split.stack = 8;
    assert_eq!(proposal(Some(split.clone())).unwrap_err(), E::InvalidState);
    split.stack = 9;
    let plan = proposal(Some(split.clone())).unwrap();
    assert_eq!(plan.transfers, [(split.id, PARTIES[0])]);
    assert_eq!(plan.burden, [2, 18]);
    assert_eq!(
        plan.proposal
            .changes
            .iter()
            .map(|c| c.after.stack)
            .sum::<u32>(),
        10
    );
    containers[1].burden_limit = 17;
    let limited = InventoryView {
        items: &items,
        containers: &containers,
    };
    assert_eq!(
        limited
            .propose_exchange(PARTIES, [&a, &[]], Some(split))
            .unwrap_err(),
        E::Burden
    );
}
#[test]
fn restricted_offers_rejected_before_escrow() {
    let containers = [container(1, 2), container(2, 2)];
    let mut source = item(10, 1, 0);
    let check = |source: &InventoryItem, actor| {
        InventoryView {
            items: std::slice::from_ref(source),
            containers: &containers,
        }
        .exchange_offer(actor, source.id, None)
    };
    assert_eq!(check(&source, PARTIES[1]), Err(E::OwnershipMismatch));
    source.attuned = true;
    assert_eq!(check(&source, PARTIES[0]), Err(E::Attuned));
    let mut equipped = source.clone();
    if let ItemPlace::Contained { equipped, .. } = &mut equipped.place {
        *equipped = 1;
    }
    assert_eq!(check(&equipped, PARTIES[0]), Err(E::Attuned));
    assert_eq!(check(&equipped, PARTIES[1]), Err(E::OwnershipMismatch));
    source.attuned = false;
    source.active_pet = true;
    assert_eq!(check(&source, PARTIES[0]), Err(E::ActivePet));
    source.active_pet = false;
    source.trade_reserved = true;
    assert_eq!(check(&source, PARTIES[0]), Err(E::TradeReserved));
}

// ACE Container.IsAttunedOrContainsAttuned recurses before refusal.
#[test]
fn exchange_checks_nested_attunement_without_rejecting_unrelated_items() {
    let bag = |id, parent| InventoryItem {
        pack_slot: true,
        is_container: true,
        ..item(id, parent, 0)
    };
    let items = [
        bag(10, 1),
        bag(11, 10),
        InventoryItem {
            attuned: true,
            ..item(12, 11, 0)
        },
        item(13, 1, 1),
    ];
    let containers = [
        container(1, 3),
        container(2, 3),
        container(10, 3),
        container(11, 3),
    ];
    let view = InventoryView {
        items: &items,
        containers: &containers,
    };
    for id in [10, 11, 12] {
        assert_eq!(
            view.exchange_offer(PARTIES[0], EntityId(id), None),
            Err(E::Attuned)
        );
    }
    assert!(view.exchange_offer(PARTIES[0], EntityId(13), None).is_ok());
}

fn bag(id: u32, parent: u32, slot: u32) -> InventoryItem {
    InventoryItem {
        pack_slot: true,
        is_container: true,
        maximum_stack: 1,
        template: 7000 + id,
        ..item(id, parent, slot)
    }
}

fn nested_bag() -> (Vec<InventoryItem>, Vec<InventoryContainer>) {
    // Different insertion order and object ID order from placement order.
    let items = vec![
        InventoryItem {
            stack: 10,
            ..item(9, 20, 0)
        },
        item(13, 50, 1),
        bag(50, 1, 0),
        bag(20, 50, 0),
        item(14, 50, 0),
        bag(60, 2, 0),
        item(61, 60, 0),
    ];
    let containers = [1, 2, 20, 50, 60]
        .into_iter()
        .map(|id| container(id, 2))
        .collect();
    (items, containers)
}

#[test]
fn loaded_gift_moves_one_pack_and_every_private_descendant_in_place() {
    // ACE 47edade3 Player_Inventory.cs:3317–3359 and Container.cs:411–420,
    // 499–579. One backpack slot, no free main slots. The prior pack shifts.
    let (items, mut containers) = nested_bag();
    containers[1].slots = 0;
    let view = InventoryView {
        items: &items,
        containers: &containers,
    };
    let gift = [view
        .exchange_offer(PARTIES[0], EntityId(50), Some(1))
        .unwrap()];
    let plan = view.propose_exchange(PARTIES, [&gift, &[]], None).unwrap();
    assert_eq!(
        plan.transfers,
        [50, 14, 13, 20, 9].map(|id| (EntityId(id), PARTIES[0]))
    );
    assert_eq!(plan.burden, [0, 32]);
    assert_eq!(plan.proposal.changes.len(), 6);
    for change in plan.proposal.changes {
        let before = change.before.unwrap();
        assert_eq!(change.after.revision, 2);
        assert!(plan.proposal.participants.contains(&(before.id, 1)));
        assert_eq!(change.after.stack, before.stack);
        let expected = match before.id.0 {
            50 => bag(50, 2, 0).place,
            60 => bag(60, 2, 1).place,
            _ => before.place,
        };
        assert_eq!(change.after.place, expected);
    }
    containers[1].pack_slots = 1;
    let propose = |containers: &[InventoryContainer]| {
        InventoryView {
            items: &items,
            containers,
        }
        .propose_exchange(PARTIES, [&gift, &[]], None)
    };
    assert_eq!(propose(&containers).unwrap_err(), E::Capacity);
    containers[1].pack_slots = 2;
    containers[1].burden_limit = 31;
    assert_eq!(propose(&containers).unwrap_err(), E::Burden);
}

#[test]
fn full_pack_lanes_swap_loaded_roots_atomically_and_charge_the_final_burden() {
    let (items, mut containers) = nested_bag();
    for actor in &mut containers[..2] {
        actor.pack_slots = 1;
    }
    containers[0].burden_limit = 4;
    containers[1].burden_limit = 28;
    let view = InventoryView {
        items: &items,
        containers: &containers,
    };
    let outgoing = [view.exchange_offer(PARTIES[0], EntityId(50), None).unwrap()];
    let returning = [view.exchange_offer(PARTIES[1], EntityId(60), None).unwrap()];
    let plan = view
        .propose_exchange(PARTIES, [&outgoing, &returning], None)
        .unwrap();
    assert_eq!(plan.burden, [4, 28]);
    assert_eq!(plan.transfers.len(), 7);
    assert_eq!(
        &plan.transfers[5..],
        &[(EntityId(60), PARTIES[1]), (EntityId(61), PARTIES[1])]
    );
    assert_eq!(plan.proposal.changes.len(), items.len());
}

#[test]
fn changed_loaded_offer_requires_new_consent_even_if_root_revision_is_unchanged() {
    let (items, containers) = nested_bag();
    let view = InventoryView {
        items: &items,
        containers: &containers,
    };
    let offer = [view.exchange_offer(PARTIES[0], EntityId(50), None).unwrap()];
    let check = |items: &[InventoryItem]| {
        InventoryView {
            items,
            containers: &containers,
        }
        .propose_exchange(PARTIES, [&offer, &[]], None)
        .unwrap_err()
    };
    for change in [
        |items: &mut Vec<InventoryItem>| items[0].revision += 1,
        |items: &mut Vec<InventoryItem>| items[0].stack -= 1,
        |items: &mut Vec<InventoryItem>| items[0].place = item(9, 50, 2).place,
        |items: &mut Vec<InventoryItem>| items[0].place = item(9, 20, 1).place,
        |items: &mut Vec<InventoryItem>| items.push(item(15, 20, 1)),
        |items: &mut Vec<InventoryItem>| {
            items.remove(0);
        },
    ] {
        let mut changed = items.clone();
        change(&mut changed);
        assert_eq!(check(&changed), E::StaleSnapshot);
    }
    let overlap = [
        offer[0].clone(),
        view.exchange_offer(PARTIES[0], EntityId(9), None).unwrap(),
    ];
    assert_eq!(
        view.propose_exchange(PARTIES, [&overlap, &[]], None)
            .unwrap_err(),
        E::InvalidState
    );
}

#[test]
fn every_descendant_must_be_transferable_and_acceptable_to_the_recipient() {
    // ACE Container.cs:983–1002, Player_Trade.cs:140–158, Player_Inventory.cs:3835–3869.
    let (mut items, containers) = nested_bag();
    let offer = |items: &[InventoryItem]| {
        InventoryView {
            items,
            containers: &containers,
        }
        .exchange_offer(PARTIES[0], EntityId(50), None)
    };
    items[0].active_pet = true;
    assert_eq!(offer(&items), Err(E::ActivePet));
    items[0].active_pet = false;
    items[0].quest_allowed = false;
    assert_eq!(offer(&items), Err(E::Quest));
    items[0].quest_allowed = true;
    items[0].trade_reserved = true;
    assert_eq!(offer(&items), Err(E::TradeReserved));
    items[0].trade_reserved = false;
    items[0].unique = true;
    items[0].stack = 1;
    let view = InventoryView {
        items: &items,
        containers: &containers,
    };
    let gift = [offer(&items).unwrap()];
    assert_eq!(
        view.check_exchange_uniques(PARTIES[1], &gift[0]),
        Err(E::UniqueItem)
    );
    assert_eq!(
        view.propose_exchange(PARTIES, [&gift, &[]], None)
            .unwrap_err(),
        E::UniqueItem
    );
}

#[test]
fn carried_object_limit_counts_contents_even_if_only_one_pack_slot_is_needed() {
    let mut items = vec![bag(50, 1, 0), item(51, 50, 0)];
    let mut receiver = container(2, 1022);
    receiver.burden_limit = 10000;
    let containers = [container(1, 1), receiver, container(50, 1)];
    items.extend((0..1022).map(|slot| item(1000 + slot, 2, slot)));
    let gift = |items: &[InventoryItem]| {
        let view = InventoryView {
            items,
            containers: &containers,
        };
        let offer = view.exchange_offer(PARTIES[0], EntityId(50), None).unwrap();
        view.propose_exchange(PARTIES, [&[offer], &[]], None)
    };
    assert_eq!(gift(&items).unwrap_err(), E::Capacity);
    items.pop();
    assert!(gift(&items).is_ok());
}

// ACE 47edade3 Player_Inventory.RemoveItemForGive splits before it tests
// itemWasEquipped. Player_Trade.FinalizeTrade dequips each offered whole item.
#[test]
fn worn_stack_only_leaves_the_wielder_on_whole_transfer() {
    let mut arrows = item(10, 1, 0);
    arrows.stack = 10;
    arrows.valid_wield = 0x800000;
    arrows.place = ItemPlace::Contained {
        container: PARTIES[0],
        slot: 0,
        equipped: arrows.valid_wield,
    };
    let items = [arrows, item(11, 1, 0)];
    let containers = [container(1, 1), container(2, 1)];
    let view = InventoryView {
        items: &items,
        containers: &containers,
    };
    let source = &items[0];
    let all = [view.exchange_offer(PARTIES[0], source.id, None).unwrap()];
    let transfer = view.propose_exchange(PARTIES, [&all, &[]], None).unwrap();
    assert_eq!(transfer.proposal.changes.len(), 1);
    assert_eq!(
        transfer.proposal.changes[0].after.place,
        item(10, 2, 0).place
    );
    let part = [view.exchange_offer(PARTIES[0], source.id, Some(9)).unwrap()];
    let mut fresh = item(0x80000010, 2, 0);
    fresh.revision = 0;
    fresh.stack = 9;
    let transfer = view
        .propose_exchange(PARTIES, [&part, &[]], Some(fresh.clone()))
        .unwrap();
    let after = |id| {
        &transfer
            .proposal
            .changes
            .iter()
            .find(|c| c.after.id == id)
            .unwrap()
            .after
    };
    assert_eq!(after(source.id).place, source.place);
    assert_eq!(after(source.id).stack, 1);
    assert_eq!(after(fresh.id).place, fresh.place);
    assert_eq!(transfer.transfers, [(fresh.id, PARTIES[0])]);
}
