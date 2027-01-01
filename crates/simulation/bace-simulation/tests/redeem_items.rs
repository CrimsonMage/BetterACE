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
    setup_with(41718)
}
fn setup_with(template: u32) -> Kernel {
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
    k.register_inventory_item(item(INGOT, template, 10))
        .unwrap();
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

const QUEST: &str = "SandMiniOne_CanEnter_0511";
fn tablet_setup(full: bool) -> Kernel {
    let mut k = setup_with(44293);
    k.register_quest_registry(OWNER, bace_quests::QuestRegistry::new(32).unwrap())
        .unwrap();
    k.configure_npc_services_with_quests(
        std::sync::Arc::new(bace_random::RandomRoot::new([7; 32], 1).unwrap()),
        1000,
        vec![(
            QUEST.into(),
            bace_quests::QuestDefinition::new(QUEST, 72000, -1),
        )],
    )
    .unwrap();
    let entries = if full {
        (101..=200)
            .map(|id| bace_quests::ContractState { id, display: false })
            .collect()
    } else {
        vec![]
    };
    k.register_npc_character_services(
        OWNER,
        bace_character::CharacterServiceState {
            level: 1,
            total_experience: 0,
            total_skill_credits: None,
            titles: vec![],
            enlightenment: 0,
            sanctuary: None,
        },
        bace_quests::ContractRegistry::restore(entries).unwrap(),
    )
    .unwrap();
    k.register_npc_contract_definitions(vec![50]).unwrap();
    k
}

fn tablet(sequence: u32, source: EntityId) -> C {
    C::ActivateContract {
        correlation: sequence.into(),
        context: context(sequence),
        item: source,
        item_revision: 1,
        profile: Box::new(bace_simulation::PreparedItemContract {
            template: 44293,
            contract: 50,
            quest: QUEST.into(),
            group: 100,
            seconds: 2.,
        }),
    }
}

#[test]
fn full_contract_list_preserves_the_tablet_and_quest() {
    let mut k = tablet_setup(true);
    assert!(matches!(send(&mut k, tablet(1, INGOT)), Err(E::Capacity)));
    assert_eq!(k.inventory_item(INGOT), Some(&item(INGOT, 44293, 10)));
    assert_eq!(k.npc_quest(OWNER, QUEST), None);
    assert_eq!(k.npc_contracts(OWNER).unwrap().entries().len(), 100);
    assert!(k.magic_registry(OWNER).unwrap().entries().is_empty());
}
#[test]
fn tablet_quest_membership_consumption_and_cooldown_share_the_receipt() {
    let mut k = tablet_setup(false);
    let D::Proposed(ticket) = send(&mut k, tablet(1, INGOT)).unwrap() else {
        panic!()
    };
    send(
        &mut k,
        C::Reject {
            correlation: 2,
            operation: ticket.operation,
        },
    )
    .unwrap();
    assert_eq!(k.inventory_item(INGOT), Some(&item(INGOT, 44293, 10)));
    assert_eq!(k.npc_quest(OWNER, QUEST), None);
    assert!(k.npc_contracts(OWNER).unwrap().entries().is_empty());
    assert!(k.magic_registry(OWNER).unwrap().entries().is_empty());
    let D::Proposed(ticket) = send(&mut k, tablet(3, INGOT)).unwrap() else {
        panic!()
    };
    let operation = ticket.operation;
    assert_eq!(k.npc_quest(OWNER, QUEST), None);
    let commit = C::Commit {
        operation,
        correlation: 4,
        receipt: Some(InventoryReceipt {
            operation,
            revisions: ticket
                .inventory
                .unwrap()
                .proposal
                .changes
                .iter()
                .map(|c| (c.after.id, c.after.revision))
                .collect(),
        }),
    };
    assert!(matches!(send(&mut k, commit.clone()), Ok(D::Committed(_))));
    assert!(matches!(send(&mut k, commit), Err(E::Receipt)));
    assert_eq!(k.npc_quest(OWNER, QUEST).unwrap().completions, 1);
    assert_eq!(
        k.npc_contracts(OWNER).unwrap().entries(),
        &[bace_quests::ContractState {
            id: 50,
            display: false
        }]
    );
    assert!(
        k.magic_registry(OWNER)
            .unwrap()
            .entries()
            .iter()
            .any(|e| e.spell == 0x8064)
    );
    let another = EntityId(12);
    k.register_inventory_item(item(another, 44293, 10)).unwrap();
    assert!(matches!(send(&mut k, tablet(5, another)), Err(E::Cooldown)));
    assert_eq!(k.inventory_item(another), Some(&item(another, 44293, 10)));
    assert_eq!(k.npc_quest(OWNER, QUEST).unwrap().completions, 1);
}
