//! A one-slot bag can exchange its existing singleton for one fresh object.
//! The old item and new item are a single durable receipt.
#[allow(dead_code, unused_imports)]
mod magic_common;
use bace_inventory::{InventoryContainer, InventoryItem, ItemPlace};
use bace_simulation::{
    HealingKitCommand as C, HealingKitDecision as D, HealingKitError as E, InventoryReceipt,
    OwnedUiState,
};
use magic_common::*;
const OWNER: EntityId = EntityId(1);
const INGOT: EntityId = EntityId(10);
const WEAPON: EntityId = EntityId(0x80000011);
fn item(id: EntityId, template: u32, burden: u32) -> InventoryItem {
    InventoryItem {
        id,
        template,
        revision: 1,
        stack_key: u64::from(template),
        place: ItemPlace::Contained {
            container: OWNER,
            slot: 0,
            equipped: 0,
        },
        stack: 1,
        structure: None,
        maximum_stack: 1,
        unit_burden: burden,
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
fn setup() -> Kernel {
    let mut k = kernel_fixture(32, false, false);
    k.register_character_ui(
        CharacterBinding {
            actor: OWNER,
            account: AccountId(1),
            session: SessionId(7),
        },
        OwnedUiState {
            state: Default::default(),
            known_spells: vec![],
            component_templates: vec![],
            entered: true,
        },
    )
    .unwrap();
    k.register_inventory_container(InventoryContainer {
        id: OWNER,
        revision: 1,
        root_owner: Some(OWNER),
        slots: 1,
        pack_slots: 0,
        burden_limit: 1000,
        accessible: true,
        open: false,
        generation: 1,
    })
    .unwrap();
    k.register_inventory_item(item(INGOT, 41718, 10)).unwrap();
    k
}
fn use_item(sequence: u32, reward: InventoryItem) -> C {
    C::Redeem {
        context: context(sequence),
        correlation: u64::from(sequence),
        item: INGOT,
        item_revision: 1,
        template: 41718,
        reward: Box::new(reward),
        gem: false,
    }
}
fn send(k: &mut Kernel, c: C) -> Result<D, E> {
    k.enqueue(Command::HealingKit(c)).unwrap();
    k.step().unwrap();
    k.take_healing_kit_outcome().unwrap().result
}
#[test]
fn an_overweight_or_malformed_prize_cannot_spend_the_source() {
    let mut k = setup();
    assert!(matches!(
        send(&mut k, use_item(1, item(WEAPON, 33111, u32::MAX))),
        Err(E::Capacity)
    ));
    let mut duplicate = item(WEAPON, 33111, 1);
    duplicate.stack = 2;
    assert!(
        k.enqueue(Command::HealingKit(use_item(2, duplicate)))
            .is_err()
    );
    assert_eq!(k.inventory_item(INGOT), Some(&item(INGOT, 41718, 10)));
    assert!(k.inventory_item(WEAPON).is_none());
    assert!(k.take_inventory_proposal().is_none());
}

#[test]
fn give_and_delete_rollback_retry_and_commit_exactly_once() {
    let mut k = setup();
    let weapon = item(WEAPON, 33111, 200);
    let D::Proposed(ticket) = send(&mut k, use_item(1, weapon.clone())).unwrap() else {
        panic!()
    };
    assert!(k.inventory_item(WEAPON).is_none());
    assert!(k.inventory_item(INGOT).is_some());
    assert!(send(&mut k, use_item(2, weapon.clone())).is_err());
    send(
        &mut k,
        C::Reject {
            correlation: 3,
            operation: ticket.operation,
        },
    )
    .unwrap();
    assert_eq!(k.inventory_item(INGOT), Some(&item(INGOT, 41718, 10)));
    assert!(k.inventory_item(WEAPON).is_none());
    let D::Proposed(ticket) = send(&mut k, use_item(4, weapon.clone())).unwrap() else {
        panic!()
    };
    let operation = ticket.operation;
    let receipt = InventoryReceipt {
        operation,
        revisions: ticket
            .inventory
            .as_ref()
            .unwrap()
            .proposal
            .changes
            .iter()
            .map(|c| (c.after.id, c.after.revision))
            .collect(),
    };
    assert_eq!(receipt.revisions.len(), 2);
    let mut partial = receipt.clone();
    partial.revisions.pop();
    assert!(matches!(
        send(
            &mut k,
            C::Commit {
                operation,
                correlation: 5,
                receipt: Some(partial)
            }
        ),
        Err(E::Receipt)
    ));
    assert!(k.inventory_item(WEAPON).is_none());
    let commit = C::Commit {
        operation,
        correlation: 6,
        receipt: Some(receipt),
    };
    assert!(matches!(send(&mut k, commit.clone()), Ok(D::Committed(_))));
    assert!(matches!(send(&mut k, commit), Err(E::Receipt)));
    assert!(
        k.inventory_item(INGOT)
            .is_none_or(|i| i.place == ItemPlace::Removed)
    );
    assert_eq!(k.inventory_item(WEAPON), Some(&weapon));
    assert!(send(&mut k, use_item(7, item(EntityId(0x80000012), 33111, 200))).is_err());
    assert!(k.inventory_item(EntityId(0x80000012)).is_none());
}
