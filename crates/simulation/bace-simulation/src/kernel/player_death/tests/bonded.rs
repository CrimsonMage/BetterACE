//! Pinned ACE 47edade3 Player_Death.CalculateDeathItems, HandleDestroyBonded,
//! HandleSlippery and WorldObject.Destroy. The simulation must reserve every
//! mutation and publish a single corpse only on the exact receipt.
use super::*;
use crate::{DeathDropOrigin, InventoryReceipt, PlayerDeathReceipt, PlayerDeathTicket};
use bace_interactions::DeathPossession;

fn add(k: &mut Kernel, id: u32, slot: u32, mask: u32, stack: u32, bonded: i32) -> DeathPossession {
    let mut i = item(
        id,
        ItemPlace::Contained {
            container: ACTOR,
            slot,
            equipped: mask,
        },
        false,
    );
    i.valid_wield = mask;
    i.stack = stack;
    i.attuned = id == 21;
    if id == 28 {
        i.template = 273;
    }
    let p = DeathPossession {
        id: i.id,
        template: i.template,
        item_type: 1,
        value: 100,
        stack,
        wielded: mask != 0,
        bonded,
    };
    k.register_inventory_item(i).unwrap();
    p
}

pub(super) fn commit(k: &mut Kernel, t: &PlayerDeathTicket) {
    let mut receipt = PlayerDeathReceipt {
        operation: t.operation,
        actor: ACTOR,
        after_revision: t.after_revision,
        inventory: InventoryReceipt {
            operation: t.inventory.operation,
            revisions: t
                .inventory
                .proposal
                .changes
                .iter()
                .map(|c| (c.after.id, c.after.revision))
                .collect(),
        },
    };
    let missing = receipt.inventory.revisions.pop().unwrap();
    assert_eq!(
        k.confirm_player_death_committed_at(&receipt, 100000),
        Err(E::Receipt)
    );
    assert!(k.world.corpse(t.corpse).is_none());
    for c in &t.inventory.proposal.changes {
        assert_eq!(k.inventory_item(c.after.id), c.before.as_ref());
    }
    receipt.inventory.revisions.push(missing);
    k.confirm_player_death_committed_at(&receipt, 100000)
        .unwrap();
    for _ in 0..50 {
        k.step().unwrap();
        drain(k);
    }
    assert!(k.world.corpse(t.corpse).is_some());
}

#[test]
fn mixed_gear_split_slippery_attuned_only_and_currency_preserve_exact_owners() {
    let mut k = fixture();
    k.death_policy.destroy_pyreals = false;
    let extras = [
        add(&mut k, 21, 1, 0, 1, 0), // Attuned only is still a death item.
        add(&mut k, 22, 0, 1, 3, -2),
        add(&mut k, 23, 0, 2, 4, -1),
        add(&mut k, 24, 0, 4, 1, 1),
        add(&mut k, 25, 0, 8, 1, 2),
        add(&mut k, 26, 0, 16, 4, 0),
        add(&mut k, 27, 2, 0, 2, -1),
        add(&mut k, 28, 3, 0, 4, 0),
    ];
    let mut p = prepare(&mut k);
    p.possessions[0].bonded = -2;
    p.possessions.extend(extras);
    p.equipped_health
        .extend((22..=26).map(|id| (EntityId(id), 0)));
    let mut fresh = item(31, ItemPlace::World, false);
    fresh.template = 126;
    p.fresh_stacks.push((EntityId(26), fresh));
    let mut coin = item(32, ItemPlace::World, false);
    coin.template = 273;
    p.coin_stacks.push(coin);
    k.prepare_player_death(p).map_err(|e| e.0).unwrap();
    let t = k.take_player_death_proposal().unwrap();
    let tx = t.inventory_transcript.as_ref().unwrap();
    assert_eq!(tx.coin_amount, 2);
    assert_eq!(
        tx.destroyed.iter().map(|d| d.item.0).collect::<Vec<_>>(),
        [20, 22]
    );
    assert_eq!(
        tx.drops
            .iter()
            .map(|d| (d.source.0, d.amount, d.origin, d.wielded_location))
            .collect::<Vec<_>>(),
        [
            (21, 1, DeathDropOrigin::Pack, 0),
            (26, 1, DeathDropOrigin::Split, 16),
            (23, 4, DeathDropOrigin::SlipperyWield, 2),
            (27, 2, DeathDropOrigin::SlipperyPack, 0),
        ]
    );
    assert_eq!(t.corpse_items, [32, 21, 31, 23, 27].map(EntityId));
    assert_eq!(t.inventory.proposal.actor_burden, 7);
    commit(&mut k, &t);
    for id in [20, 22] {
        assert!(k.inventory_item(EntityId(id)).is_none());
    }
    for id in [24, 25, 26] {
        let held = k.inventory_item(EntityId(id)).unwrap();
        assert!(
            matches!(held.place,ItemPlace::Contained{container:ACTOR,equipped,..} if equipped!=0)
        );
        assert_eq!(held.stack, if id == 26 { 3 } else { 1 });
    }
    for (id, qty) in [(32, 2), (21, 1), (31, 1), (23, 4), (27, 2)] {
        let dropped = k.inventory_item(EntityId(id)).unwrap();
        assert_eq!(dropped.stack, qty);
        assert!(
            matches!(dropped.place,ItemPlace::Contained{container,equipped:0,..} if container==t.corpse)
        );
    }
    assert!(k.inventory_item(EntityId(21)).unwrap().attuned);
    let coins = k.inventory_item(EntityId(28)).unwrap();
    assert_eq!(coins.stack, 2);
    assert!(matches!(
        coins.place,
        ItemPlace::Contained {
            container: ACTOR,
            slot: 0,
            ..
        }
    ));
}

#[test]
fn destroy_container_reserves_all_children_and_never_duplicates_them_as_drops() {
    let mut k = fixture();
    let bag = EntityId(21);
    k.register_inventory_item(item(
        bag.0,
        ItemPlace::Contained {
            container: ACTOR,
            slot: 0,
            equipped: 0,
        },
        true,
    ))
    .unwrap();
    k.register_inventory_container(container(bag, Some(ACTOR)))
        .unwrap();
    for id in 22..=24 {
        k.register_inventory_item(item(
            id,
            ItemPlace::Contained {
                container: bag,
                slot: id - 22,
                equipped: 0,
            },
            false,
        ))
        .unwrap();
    }
    let mut p = prepare(&mut k);
    p.possessions[0].bonded = 2;
    for (id, bonded) in [(21, -2), (22, 0), (23, -1), (24, -2)] {
        p.possessions.push(DeathPossession {
            id: EntityId(id),
            template: 100 + id,
            bonded,
            ..p.possessions[0]
        });
    }
    k.prepare_player_death(p).map_err(|e| e.0).unwrap();
    let t = k.take_player_death_proposal().unwrap();
    let tx = t.inventory_transcript.as_ref().unwrap();
    assert_eq!(tx.destroyed.len(), 1);
    assert_eq!(tx.destroyed[0].burden_after, 1);
    assert!(tx.drops.is_empty() && t.corpse_items.is_empty());
    assert_eq!(
        t.inventory
            .proposal
            .changes
            .iter()
            .filter(|c| c.after.place == ItemPlace::Removed)
            .count(),
        4
    );
    commit(&mut k, &t);
    for id in 21..=24 {
        assert!(k.inventory_item(EntityId(id)).is_none());
    }
    assert!(k.inventory_container(bag).is_none());
}

#[test]
fn pklite_suppresses_even_destroy_and_slippery_wield() {
    let mut k = fixture();
    k.player_deaths.states.get_mut(&ACTOR).unwrap().pk_status = 64;
    let e = add(&mut k, 21, 0, 1, 5, -1);
    let coin = add(&mut k, 28, 1, 0, 4, 0);
    let mut p = prepare_with_killer(&mut k, Some(EntityId(0x50000002)));
    p.possessions[0].bonded = -2;
    p.possessions.extend([e, coin]);
    p.equipped_health.push((e.id, 0));
    k.prepare_player_death(p).map_err(|e| e.0).unwrap();
    let t = k.take_player_death_proposal().unwrap();
    assert_eq!(t.kind, bace_interactions::PlayerDeathKind::Pkl);
    assert_eq!(t.inventory.proposal.changes.len(), 1);
    assert!(t.corpse_items.is_empty());
    commit(&mut k, &t);
    assert_eq!(k.inventory_item(e.id).unwrap().stack, 5);
    assert_eq!(k.inventory_item(coin.id).unwrap().stack, 4);
    assert!(k.inventory_item(EntityId(20)).is_some());
}

#[test]
fn attuned_split_requires_a_fresh_instance_with_the_same_restriction() {
    let mut k = fixture();
    let stack = add(&mut k, 21, 1, 0, 4, 0);
    let mut p = prepare(&mut k);
    p.possessions[0].bonded = 1;
    p.possessions.push(stack);
    let mut fresh = item(31, ItemPlace::World, false);
    fresh.template = stack.template;
    p.fresh_stacks.push((stack.id, fresh));
    let (error, mut retry) = k.prepare_player_death(p).unwrap_err();
    assert_eq!(error, E::Invalid);
    assert_eq!(k.inventory_item(stack.id).unwrap().stack, 4);
    assert!(k.take_player_death_proposal().is_none());
    retry.fresh_stacks[0].1.attuned = true;
    k.prepare_player_death(*retry).map_err(|e| e.0).unwrap();
    let t = k.take_player_death_proposal().unwrap();
    assert_eq!(t.corpse_items, [EntityId(31)]);
    commit(&mut k, &t);
    for (id, quantity) in [(stack.id, 3), (EntityId(31), 1)] {
        let i = k.inventory_item(id).unwrap();
        assert_eq!(i.stack, quantity);
        assert!(i.attuned);
    }
}

#[path = "sets.rs"]
mod sets;
