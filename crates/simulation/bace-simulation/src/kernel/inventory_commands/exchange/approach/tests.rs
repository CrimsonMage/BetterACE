use super::*;
use bace_gameplay_api::SessionId;
use bace_types::AccountId;

#[test]
fn cancel_and_disconnect_under_backpressure_only_finish_once() {
    let mut k = Kernel::new(Default::default(), 8).unwrap();
    k.inventory_commands.capacity = 1;
    let parties = [1, 2].map(|id| CharacterBinding {
        account: AccountId(u64::from(id)),
        session: SessionId(u64::from(id)),
        actor: EntityId(id),
    });
    let mut cancel = ExchangeCommand {
        parties,
        sequence: 1,
        action: A::CancelGiftApproach,
    };
    k.inventory_commands
        .gift_approaches
        .push_back(GiftApproach {
            correlation: 4,
            parties,
            sequence: 1,
            item: EntityId(5),
            amount: 1,
            revision: 1,
            epochs: [1; 2],
            movement: WorldApproach::new(0),
            cancelled: false,
            arrived: None,
        });
    cancel.parties[0].session = SessionId(3);
    assert_eq!(k.begin_gift_command(4, &cancel), Some(Ok(())));
    assert!(!k.inventory_commands.gift_approaches[0].cancelled);
    cancel.parties = parties;
    for _ in 0..2 {
        assert_eq!(k.begin_gift_command(4, &cancel), Some(Ok(())));
    }
    assert!(k.inventory_commands.gift_approaches[0].cancelled);
    k.restore_inventory_outcome(InventoryOutcome {
        correlation: 3,
        result: Err(E::Busy),
    })
    .unwrap();
    k.step_gift_approaches();
    assert_eq!(k.take_inventory_outcome().unwrap().correlation, 3);
    assert!(k.peek_inventory_outcome().is_none());
    k.step_gift_approaches();
    assert!(matches!(
        k.take_inventory_outcome(),
        Some(InventoryOutcome {
            correlation: 4,
            result: Err(E::StaleSnapshot)
        })
    ));
    k.step_gift_approaches();
    assert!(!k.has_inventory_command_state());
    // A cancelled request cannot be replayed as a cold callback.
    assert_eq!(
        k.consume_gift_approach(parties, 1, EntityId(5), 1),
        Err(E::StaleSnapshot)
    );
}
