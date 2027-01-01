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
