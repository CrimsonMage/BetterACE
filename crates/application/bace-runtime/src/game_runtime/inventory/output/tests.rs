use super::{EntityId, InventoryRejection, InventoryRequest::*, rejection_code};

#[test]
fn attuned_replies_match_ace_player_inventory() {
    // ACE 47edade3 Player_Inventory.cs:870,1391,2328,2524,2666,2980.
    let item = EntityId(8);
    let container = EntityId(9);
    for (action, expected) in [
        (
            Move {
                item,
                container,
                placement: 0,
            },
            0x426,
        ),
        (Drop { item }, 0x426),
        (
            SplitToContainer {
                item,
                container,
                placement: 0,
                amount: 1,
            },
            0,
        ),
        (SplitToWorld { item, amount: 1 }, 0x426),
        (
            SplitToWield {
                item,
                location: 1,
                amount: 1,
            },
            0,
        ),
        (
            Merge {
                source: item,
                target: container,
                amount: 1,
            },
            0,
        ),
    ] {
        assert_eq!(
            rejection_code(action, InventoryRejection::Attuned),
            expected
        );
        assert_eq!(
            rejection_code(action, InventoryRejection::OwnershipMismatch),
            0
        );
    }
}
