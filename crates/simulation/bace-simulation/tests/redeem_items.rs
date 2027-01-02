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
    with_source(item(INGOT, template, 10), 1)
}
fn with_source(source: InventoryItem, slots: u32) -> Kernel {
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
        slots,
        pack_slots: 0,
        burden_limit: 1000,
        accessible: true,
        open: false,
        generation: 1,
    })
    .unwrap();
    k.register_inventory_item(source).unwrap();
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
        kind: bace_simulation::ItemRewardKind::ToolEmote,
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
    let entries = if full {
        (101..=200)
            .map(|id| bace_quests::ContractState { id, display: false })
            .collect()
    } else {
        vec![]
    };
    contract_setup(44293, entries)
}

fn contract_setup(template: u32, entries: Vec<bace_quests::ContractState>) -> Kernel {
    let mut k = setup_with(template);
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
    k.register_npc_contract_definitions(vec![49, 50]).unwrap();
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
            quest: Some(QUEST.into()),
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

// ACE Gem.UseGem and ContractManager.Add. A duplicate before the cap is
// successful, leaves the display flag untouched and still consumes the gem.
fn contract_gem(sequence: u32, contract: u32) -> C {
    C::ActivateContract {
        correlation: sequence.into(),
        context: context(sequence),
        item: INGOT,
        item_revision: 1,
        profile: Box::new(bace_simulation::PreparedItemContract {
            template: 44142,
            contract,
            quest: None,
            group: 100,
            seconds: 2.,
        }),
    }
}

#[test]
fn direct_contract_gem_new_and_duplicate_are_one_atomic_use() {
    for duplicate in [false, true] {
        let state = bace_quests::ContractState {
            id: 49,
            display: duplicate,
        };
        let before = if duplicate { vec![state] } else { vec![] };
        let mut k = contract_setup(44142, before.clone());
        let D::Proposed(ticket) = send(&mut k, contract_gem(1, 49)).unwrap() else {
            panic!()
        };
        let contract = ticket.contract.as_ref().unwrap();
        assert_eq!(contract.membership.before, before);
        assert_eq!(contract.membership.after, vec![state]);
        assert!(contract.stamp.is_none());
        let operation = ticket.operation;
        let changes = &ticket.inventory.as_ref().unwrap().proposal.changes;
        assert_eq!(changes.len(), 1);
        let mut commit = C::Commit {
            correlation: 2,
            operation,
            receipt: Some(InventoryReceipt {
                operation,
                revisions: vec![],
            }),
        };
        assert!(matches!(send(&mut k, commit.clone()), Err(E::Receipt)));
        assert_eq!(k.inventory_item(INGOT), Some(&item(INGOT, 44142, 10)));
        assert_eq!(k.npc_contracts(OWNER).unwrap().entries(), before.as_slice());
        assert!(k.magic_registry(OWNER).unwrap().entries().is_empty());
        let C::Commit {
            receipt: Some(receipt),
            ..
        } = &mut commit
        else {
            unreachable!()
        };
        receipt
            .revisions
            .push((changes[0].after.id, changes[0].after.revision));
        assert!(matches!(send(&mut k, commit.clone()), Ok(D::Committed(_))));
        assert!(matches!(send(&mut k, commit), Err(E::Receipt)));
        assert_eq!(k.npc_contracts(OWNER).unwrap().entries(), &[state]);
        assert_eq!(k.npc_quest(OWNER, QUEST), None);
        assert!(
            k.inventory_item(INGOT)
                .is_none_or(|i| i.place == ItemPlace::Removed)
        );
        assert!(
            k.magic_registry(OWNER)
                .unwrap()
                .entries()
                .iter()
                .any(|e| e.spell == 0x8064)
        );
    }
}

#[test]
fn direct_contract_gem_rejected_full_missing_or_rolled_back_is_unspent() {
    // The cap check in ContractManager.Add precedes even a duplicate lookup.
    let entries = (1..=100)
        .map(|id| bace_quests::ContractState { id, display: false })
        .collect();
    let mut full = contract_setup(44142, entries);
    assert!(matches!(
        send(&mut full, contract_gem(1, 49)),
        Err(E::ContractListFull(49))
    ));
    assert_eq!(full.inventory_item(INGOT), Some(&item(INGOT, 44142, 10)));
    assert!(full.magic_registry(OWNER).unwrap().entries().is_empty());
    let mut k = contract_setup(44142, vec![]);
    assert!(matches!(send(&mut k, contract_gem(1, 51)), Err(E::Content)));
    let D::Proposed(ticket) = send(&mut k, contract_gem(2, 49)).unwrap() else {
        panic!()
    };
    send(
        &mut k,
        C::Reject {
            correlation: 3,
            operation: ticket.operation,
        },
    )
    .unwrap();
    assert!(k.npc_contracts(OWNER).unwrap().entries().is_empty());
    assert_eq!(k.inventory_item(INGOT), Some(&item(INGOT, 44142, 10)));
    assert!(k.magic_registry(OWNER).unwrap().entries().is_empty());
}

fn create_reward(sequence: u32, reward: InventoryItem) -> C {
    C::Redeem {
        context: context(sequence),
        correlation: sequence.into(),
        item: INGOT,
        item_revision: 1,
        template: 43902,
        reward: Box::new(reward),
        kind: bace_simulation::ItemRewardKind::UseCreateItem,
    }
}

#[test]
fn use_create_item_checks_space_and_burden_before_consuming_the_wrapper() {
    let mut full = setup_with(43902);
    let reward = item(WEAPON, 43142, 10);
    assert!(matches!(
        send(&mut full, create_reward(1, reward.clone())),
        Err(E::RewardPackFull)
    ));
    let mut heavy = reward.clone();
    heavy.unit_burden = 995;
    assert!(matches!(
        send(&mut full, create_reward(2, heavy.clone())),
        Err(E::RewardBurden)
    ));
    let mut room = with_source(item(INGOT, 43902, 10), 2);
    assert!(matches!(
        send(&mut room, create_reward(1, heavy)),
        Err(E::RewardBurden)
    ));
    let D::Proposed(ticket) = send(&mut room, create_reward(2, reward)).unwrap() else {
        panic!()
    };
    send(
        &mut room,
        C::Reject {
            correlation: 3,
            operation: ticket.operation,
        },
    )
    .unwrap();
    for k in [&full, &room] {
        assert_eq!(k.inventory_item(INGOT), Some(&item(INGOT, 43902, 10)));
        assert!(k.inventory_item(WEAPON).is_none());
    }
}

#[test]
fn use_create_item_debits_one_box_and_grants_one_ten_marker_stack() {
    let mut boxes = item(INGOT, 43902, 10);
    boxes.maximum_stack = 100;
    boxes.stack = 3;
    let mut k = with_source(boxes.clone(), 2);
    let mut markers = item(WEAPON, 43142, 1);
    markers.stack = 10;
    markers.maximum_stack = 100;
    let D::Proposed(ticket) = send(&mut k, create_reward(1, markers.clone())).unwrap() else {
        panic!()
    };
    assert_eq!(k.inventory_item(INGOT), Some(&boxes));
    assert!(k.inventory_item(WEAPON).is_none());
    let operation = ticket.operation;
    let proposal = ticket.inventory.unwrap().proposal;
    assert_eq!(proposal.actor_burden, 30);
    let commit = C::Commit {
        correlation: 2,
        operation,
        receipt: Some(InventoryReceipt {
            operation,
            revisions: proposal
                .changes
                .iter()
                .map(|c| (c.after.id, c.after.revision))
                .collect(),
        }),
    };
    assert!(matches!(send(&mut k, commit.clone()), Ok(D::Committed(_))));
    assert!(matches!(send(&mut k, commit), Err(E::Receipt)));
    boxes.stack = 2;
    boxes.revision += 1;
    boxes.place = ItemPlace::Contained {
        container: OWNER,
        slot: 1,
        equipped: 0,
    };
    assert_eq!(k.inventory_item(INGOT), Some(&boxes));
    assert_eq!(k.inventory_item(WEAPON), Some(&markers));
}

// Container.TryAddToInventory must select the side pack while the last
// wrapper still occupies main slot zero. Grant and debit use one receipt.
#[test]
fn use_create_item_keeps_the_pre_consumption_side_pack_destination() {
    let container = |id| InventoryContainer {
        id,
        revision: 1,
        root_owner: Some(OWNER),
        slots: 1,
        pack_slots: 1,
        burden_limit: 1000,
        accessible: true,
        open: false,
        generation: 1,
    };
    let mut bag = item(EntityId(20), 136, 10);
    bag.is_container = true;
    bag.pack_slot = true;
    let containers = [container(OWNER), container(bag.id)];
    let items = [item(INGOT, 43902, 10), bag];
    let reward = item(WEAPON, 43142, 10);
    let proposal = bace_inventory::propose_use_create_item(
        OWNER,
        INGOT,
        &reward,
        bace_inventory::InventoryView {
            items: &items,
            containers: &containers,
        },
    )
    .unwrap();
    let placement = |id| {
        proposal
            .changes
            .iter()
            .find(|change| change.after.id == id)
            .unwrap()
            .after
            .place
    };
    assert_eq!(placement(INGOT), ItemPlace::Removed);
    assert_eq!(
        placement(WEAPON),
        ItemPlace::Contained {
            container: EntityId(20),
            slot: 0,
            equipped: 0
        }
    );
    assert!(proposal.participants.contains(&(EntityId(20), 1)));
}
