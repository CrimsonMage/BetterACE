use super::*;
use bace_simulation::{
    DeathDestroyedReceipt, DeathDropOrigin, DeathDropReceipt, DeathInventoryTranscript,
};

#[test]
fn equipped_slippery_and_destroyed_tree_freeze_together_or_reject_stale_sources() {
    let (player, mut ticket, mut items, positions) = fixture();
    let bag = EntityId(ITEM.0 + 1);
    let child = EntityId(ITEM.0 + 2);
    let destroyed = EntityId(ITEM.0 + 3);
    let mask = 0x0010_0000;
    let drop = &mut ticket.inventory.proposal.changes[0];
    let before = drop.before.as_mut().unwrap();
    before.attuned = true;
    before.stack = 5;
    before.maximum_stack = 10;
    before.place = ItemPlace::Contained {
        container: PLAYER,
        slot: 0,
        equipped: mask,
    };
    drop.after.attuned = true;
    drop.after.stack = 5;
    drop.after.maximum_stack = 10;
    items[0].placement = Some(ItemPlacementV2::Contained {
        container: PLAYER.0,
        slot: 0,
        equipped: mask,
        pack_slot: false,
    });
    items[0].entity.state.properties.ints = vec![
        Property { id: 12, value: 5 },
        Property { id: 33, value: -1 },
        Property { id: 114, value: 1 },
    ];
    for (id, parent, equipped, bonded) in [
        (bag, PLAYER, 0, -2),
        (child, bag, 0, 0),
        (destroyed, PLAYER, 1, -2),
    ] {
        let mut source = items[0].clone();
        source.entity.object_id = id.0;
        source.placement = Some(ItemPlacementV2::Contained {
            container: parent.0,
            slot: 0,
            equipped,
            pack_slot: id == bag,
        });
        source.entity.state.properties.ints = vec![Property {
            id: 33,
            value: bonded,
        }];
        items.push(source);
        let prior = item(
            id,
            ItemPlace::Contained {
                container: parent,
                slot: 0,
                equipped,
            },
            id == bag,
            2,
        );
        let mut after = item(id, ItemPlace::Removed, id == bag, 3);
        after.stack = 0;
        ticket.inventory.proposal.changes.push(ItemChange {
            before: Some(prior),
            after,
        });
        ticket.inventory.proposal.participants.push((id, 2));
    }
    ticket.inventory_transcript = Some(DeathInventoryTranscript {
        drops: vec![DeathDropReceipt {
            source: ITEM,
            dropped: ITEM,
            amount: 5,
            origin: DeathDropOrigin::SlipperyWield,
            wielded_location: mask,
            burden_after: 0,
        }],
        destroyed: vec![
            DeathDestroyedReceipt {
                item: bag,
                burden_after: 6,
            },
            DeathDestroyedReceipt {
                item: destroyed,
                burden_after: 5,
            },
        ],
        coin_sources: vec![],
        coin_drops: vec![],
        coin_amount: 0,
        pyreals_destroyed: false,
    });
    let frozen = freeze(&player, &ticket, &items, &positions).unwrap();
    assert_eq!(frozen.operation.snapshots.len(), 6);
    let saved = |id: EntityId| {
        let row = frozen
            .operation
            .snapshots
            .iter()
            .find(|r| r.object_id == id.0)
            .unwrap();
        assert_eq!((row.expected_version, row.mutation_revision), (1, 3));
        ItemSaveV5::decode(&row.bytes).unwrap()
    };
    assert!(
        matches!(saved(ITEM).placement, ItemPlacementV2::Contained{container,equipped:0,..} if container==CORPSE.0)
    );
    for (id, value) in [(12, 5), (33, -1), (114, 1)] {
        assert!(
            saved(ITEM)
                .entity
                .state
                .properties
                .ints
                .iter()
                .any(|p| p.id == id && p.value == value)
        );
    }
    for id in [destroyed, bag, child] {
        assert_eq!(saved(id).placement, ItemPlacementV2::Removed);
    }
    // A stale Bonded decision cannot be used to move or destroy the item.
    items[0].entity.state.properties.ints[1].value = 1;
    assert!(freeze(&player, &ticket, &items, &positions).is_err());
    items[0].entity.state.properties.ints[1].value = -1;
    items[2].entity.state.properties.ints[0].value = 2;
    assert!(freeze(&player, &ticket, &items, &positions).is_err());
    items[2].entity.state.properties.ints[0].value = -2;
    ticket
        .inventory
        .proposal
        .changes
        .retain(|c| c.after.id != child);
    assert!(freeze(&player, &ticket, &items, &positions).is_err());
}
