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
