//! Exercise live offer locks and exact placement receipts independently of
//! the authenticated network replay. ACE Player_Trade.cs:109–111,182–193.
use super::*;
use bace_gameplay_api::SessionId;
use bace_inventory::{InventoryAuthority, InventoryContainer, InventoryItem};
use bace_types::AccountId;

const OWNER: EntityId = EntityId(1);
const PEER: EntityId = EntityId(2);
const PACK: EntityId = EntityId(0x8000_0003);
const STACK: EntityId = EntityId(0x8000_0004);
const OTHER: EntityId = EntityId(0x8000_0005);

fn fixture() -> (Kernel, [CharacterBinding; 2], ExchangeOffer) {
    let mut kernel = Kernel::new(bace_world::World::default(), 16).unwrap();
    let parties = [OWNER, PEER].map(|actor| CharacterBinding {
        actor,
        session: SessionId(u64::from(actor.0)),
        account: AccountId(u64::from(actor.0)),
    });
    let containers = [OWNER, PEER, PACK].map(|id| InventoryContainer {
        id,
        revision: 1,
        root_owner: Some(if id == PACK { OWNER } else { id }),
        slots: 8,
        pack_slots: 2,
        burden_limit: 100,
        accessible: true,
        open: false,
        generation: 1,
    });
    let items = [PACK, STACK, OTHER].map(|id| InventoryItem {
        id,
        structure: None,
        revision: 1,
        template: id.0,
        stack_key: 1,
        place: ItemPlace::Contained {
            container: if id == STACK { PACK } else { OWNER },
            slot: 0,
            equipped: 0,
        },
        stack: if id == STACK { 10 } else { 1 },
        maximum_stack: if id == STACK { 100 } else { 1 },
        unit_burden: 1,
        unit_value: 1,
        pack_slot: id == PACK,
        is_container: id == PACK,
        attuned: false,
        trade_reserved: false,
        active_pet: false,
        unique: false,
        quest_allowed: true,
        valid_wield: 0,
        incompatible_wield: 0,
        wield_requirements_met: true,
    });
    for container in containers {
        kernel.register_inventory_container(container).unwrap();
    }
    for item in &items {
        kernel.register_inventory_item(item.clone()).unwrap();
    }
    let offer = InventoryView {
        items: &items,
        containers: &containers,
    }
    .exchange_offer(OWNER, PACK, None)
    .unwrap();
    (kernel, parties, offer)
}

#[test]
fn loaded_offer_reserves_parent_and_contents_until_the_bound_partner_closes() {
    let (mut k, parties, offer) = fixture();
    k.inventory_commands.trades.open(parties, 1).unwrap();
    k.reserve_offer(parties, offer).unwrap();
    for id in [PACK, STACK] {
        assert!(k.inventory.item(id).unwrap().trade_reserved);
    }
    assert_eq!(k.inventory.take(OWNER, STACK, 1), Err(E::Busy));
    let move_into_pack = |k: &mut Kernel| {
        k.inventory.apply(
            InventoryRequest::Move {
                item: OTHER,
                container: PACK,
                placement: 1,
            },
            InventoryAuthority {
                actor: OWNER,
                busy: false,
                in_range: true,
                clear_path: true,
                geometry_ready: true,
                drop_validated: false,
                source_view: None,
                destination_view: None,
                new_item: None,
            },
        )
    };
    assert_eq!(move_into_pack(&mut k), Err(E::TradeReserved));
    let close = |parties| ExchangeCommand {
        parties,
        sequence: 0,
        action: A::Close,
    };
    let mut stale = parties;
    stale[0].session = SessionId(99);
    assert!(k.exchange_command(close(stale)).is_err());
    assert!(k.inventory.item(STACK).unwrap().trade_reserved);
    assert!(matches!(
        k.exchange_command(close([parties[1], parties[0]])),
        Ok(D::Notice(N::Closed))
    ));
    for id in [PACK, STACK] {
        assert!(!k.inventory.item(id).unwrap().trade_reserved);
    }
    let operation = move_into_pack(&mut k).unwrap();
    k.inventory.reject(operation).unwrap();
    let operation = k.inventory.take(OWNER, STACK, 1).unwrap();
    k.inventory.reject(operation).unwrap();
}

#[test]
fn bag_and_stack_change_custody_only_after_complete_receipt() {
    let (mut k, _, offer) = fixture();
    let items = k.inventory.items().cloned().collect::<Vec<_>>();
    let containers = k.inventory.containers().copied().collect::<Vec<_>>();
    let plan = InventoryView {
        items: &items,
        containers: &containers,
    }
    .propose_exchange([OWNER, PEER], [&[offer], &[]], None)
    .unwrap();
    assert_eq!(k.inventory.actor_burden(OWNER), Ok(12));
    assert_eq!(k.inventory.actor_burden(PEER), Ok(0));
    let operation = k.inventory.reserve(OWNER, plan.proposal.clone()).unwrap();
    k.inventory.reject(operation).unwrap();
    assert!(k.inventory.owned(OWNER, STACK));
    let operation = k.inventory.reserve(OWNER, plan.proposal).unwrap();
    k.inventory.claim(operation).unwrap();
    let mut receipt = crate::InventoryReceipt {
        operation,
        revisions: vec![(PACK, 2)],
    };
    assert!(k.inventory.confirm(&receipt).is_err());
    assert!(k.inventory.owned(OWNER, PACK));
    assert!(k.inventory.owned(OWNER, STACK));
    assert!(k.inventory.reserved(STACK));
    receipt.revisions.push((STACK, 2));
    k.inventory.confirm(&receipt).unwrap();
    assert_eq!(k.inventory.container(PACK).unwrap().root_owner, Some(PEER));
    assert!(k.inventory.owned(PEER, STACK));
    assert_eq!(k.inventory.actor_burden(OWNER), Ok(1));
    assert_eq!(k.inventory.actor_burden(PEER), Ok(11));
    assert_eq!(k.inventory.count(PEER, STACK.0), 10);
    assert_eq!(k.inventory.count(OWNER, STACK.0), 0);
}

fn set_metadata() -> crate::PreparedItemSet {
    let entry = bace_magic::EnchantmentEntry {
        spell: 2575,
        caster: STACK.0,
        school: bace_magic::MagicSchool::Creature,
        spec: bace_magic::EnchantmentSpec {
            category: 2575,
            power: 100,
            duration: 60.,
            layer: 1,
            stat_type: 4 | 0x8000,
            stat_key: 1,
            value: 1.,
            beneficial: true,
            set_id: Some(5),
        },
        start_time: 0.,
        is_set_spell: true,
        is_level8_aura: false,
        metadata: bace_magic::EnchantmentMetadata {
            has_spell_set_id: true,
            spell_set_id: 5,
            ..Default::default()
        },
    };
    let entries = [OWNER, STACK].map(|target| crate::PreparedGeneratorEnchantment {
        target,
        entry: entry.clone(),
    });
    crate::PreparedItemSet {
        id: 5,
        tiers: BTreeMap::from([(2, entries.to_vec())]),
    }
}

#[test]
fn carried_bag_receipt_must_not_leave_previous_owner_item_metadata() {
    let (mut k, parties, offer) = fixture();
    // Put another pack at the receiver's first slot. Its placement must
    // shift without changing any of its equipment metadata.
    let existing = EntityId(PACK.0 + 100);
    let mut pack = k.inventory.item(PACK).unwrap().clone();
    pack.id = existing;
    pack.place = ItemPlace::Contained {
        container: PEER,
        slot: 0,
        equipped: 0,
    };
    let mut container = *k.inventory.container(PACK).unwrap();
    container.id = existing;
    container.root_owner = Some(PEER);
    k.register_inventory_container(container).unwrap();
    k.register_inventory_item(pack).unwrap();
    for (actor, item, equipment_order) in [(OWNER, PACK, 1), (OWNER, STACK, 2), (PEER, existing, 2)]
    {
        k.register_item_experience(crate::PreparedItemExperience {
            item,
            actor,
            name: "Probe".into(),
            experience: (item == STACK).then_some(bace_character::ItemExperience {
                total: 12,
                base: 100,
                maximum_level: 6,
                style: bace_character::ItemExperienceStyle::Fixed,
                revision: 1,
            }),
            set: (item == STACK).then(set_metadata),
            set_uses_item_levels: false,
            equipment_order,
        })
        .unwrap();
    }
    for actor in [OWNER, PEER] {
        k.equipment_mana.players.insert(
            actor,
            crate::equipment_mana::EquipmentManaPlayer {
                entry_cleanup: false,
                heartbeat: 5.,
                rating: 0,
                next: 1.,
                items: Default::default(),
                removals: Default::default(),
                changes: vec![],
                due: vec![],
            },
        );
    }
    let mana = crate::EquipmentManaItem {
        item: STACK,
        name: "Probe".into(),
        current: Some(12),
        maximum: Some(50),
        rate: Some(-1.0),
        affecting: None,
        removals: vec![(OWNER, 2575), (STACK, 2576)],
        accumulator: 0.25,
        warned: false,
        removal_remaining: None,
    };
    k.equipment_mana
        .players
        .get_mut(&OWNER)
        .unwrap()
        .items
        .insert(STACK, mana.clone());
    let before = k.item_experience(existing).unwrap().clone();
    let items = k.inventory.items().cloned().collect::<Vec<_>>();
    let containers = k.inventory.containers().copied().collect::<Vec<_>>();
    let plan = InventoryView {
        items: &items,
        containers: &containers,
    }
    .propose_exchange([OWNER, PEER], [&[offer], &[]], None)
    .unwrap();
    let reserve = |k: &mut Kernel| {
        let hold = k
            .prepare_exchange_ownership(parties, false, &plan.transfers)
            .unwrap();
        let operation = k
            .stage_inventory(OWNER, |inventory| {
                inventory.reserve(OWNER, plan.proposal.clone())
            })
            .unwrap();
        k.inventory.claim(operation).unwrap();
        k.inventory_commands.exchange_holds.insert(operation, hold);
        operation
    };
    let command = |action| ExchangeCommand {
        parties,
        sequence: 0,
        action,
    };
    let operation = reserve(&mut k);
    assert!(matches!(
        k.exchange_command(command(A::Reject(operation))),
        Ok(D::Notice(N::RolledBack))
    ));
    assert_eq!(k.item_experience(STACK).unwrap().actor, OWNER);
    let operation = reserve(&mut k);
    let mut receipt = crate::InventoryReceipt {
        operation,
        revisions: vec![(PACK, 2), (STACK, 2)],
    };
    assert!(
        k.exchange_command(command(A::Commit(receipt.clone())))
            .is_err()
    );
    assert_eq!(k.item_experience(STACK).unwrap().actor, OWNER);
    assert_eq!(
        k.equipment_mana_snapshot(OWNER).unwrap().items,
        std::slice::from_ref(&mana)
    );
    receipt.revisions.push((existing, 2));
    assert!(matches!(
        k.exchange_command(command(A::Commit(receipt))),
        Ok(D::Notice(N::Committed))
    ));
    assert!(k.inventory.owned(PEER, STACK) && k.inventory.owned(PEER, PACK));
    assert_eq!(k.item_experience(existing), Some(&before));
    let mut orders = std::collections::BTreeSet::from([before.equipment_order]);
    for id in [STACK, PACK] {
        let meta = k.item_experience(id).unwrap();
        assert_eq!(meta.actor, PEER);
        assert!(orders.insert(meta.equipment_order));
        meta.validate(k.inventory.item(id).unwrap()).unwrap();
    }
    let child = k.item_experience(STACK).unwrap();
    let xp = child.experience.unwrap();
    assert_eq!((xp.total, xp.revision), (12, 2));
    let spells = &child.set.as_ref().unwrap().tiers[&2];
    assert_eq!([spells[0].target, spells[1].target], [PEER, STACK]);
    assert!(k.equipment_mana_snapshot(OWNER).unwrap().items.is_empty());
    let mut expected = mana;
    expected.removals[0].0 = PEER;
    assert_eq!(k.equipment_mana_snapshot(PEER).unwrap().items, [expected]);
}

#[test]
fn loaded_trade_feedback_counts_pack_lane_and_descendant_burden_for_either_party() {
    let (k, _, offer) = fixture();
    let items = k.inventory.items().cloned().collect::<Vec<_>>();
    let mut containers = k.inventory.containers().copied().collect::<Vec<_>>();
    let recipient = containers.iter().position(|c| c.id == PEER).unwrap();
    let limits = |containers: &[InventoryContainer], reverse| {
        let mut actors = [OWNER, PEER];
        let mut offers = [vec![offer.clone()], vec![]];
        if reverse {
            actors.reverse();
            offers.reverse();
        }
        feedback::inventory_limit(
            InventoryView {
                items: &items,
                containers,
            },
            actors,
            &offers,
        )
    };
    containers[recipient].slots = 0;
    assert_eq!(limits(&containers, false), None);
    containers[recipient].pack_slots = 0;
    for reverse in [false, true] {
        assert_eq!(limits(&containers, reverse), Some(N::NoSlots(PEER)));
    }
    containers[recipient].burden_limit = 10;
    for reverse in [false, true] {
        assert_eq!(limits(&containers, reverse), Some(N::Overburdened(PEER)));
    }
}
