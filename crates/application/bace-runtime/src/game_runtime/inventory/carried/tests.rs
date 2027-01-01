use super::*;
use bace_gameplay_api::SessionId;
use bace_types::AccountId;

fn intent(slot: u16, sequence: u32, accepted_at: Duration) -> CarriedIntent {
    let actor = EntityId(0x5000_0000 + u32::from(slot));
    let key = SessionKey {
        id: slot,
        generation: u64::from(slot) + 1,
    };
    let binding = CharacterBinding {
        actor,
        account: AccountId(u64::from(slot)),
        session: SessionId(key.generation),
    };
    CarriedIntent {
        key,
        binding,
        context: ActionContext {
            actor,
            account: binding.account,
            session: binding.session,
            sequence,
        },
        request: InventoryRequest::Move {
            item: EntityId(0x8000_0000 + u32::from(slot)),
            container: actor,
            placement: 0,
        },
        accepted_at,
    }
}

#[test]
fn retained_carried_moves_admit_in_order_before_earlier_slots_can_reacquire() {
    let mut moves = CarriedMoves::default();
    for (index, slot) in [5, 6, 2, 3].into_iter().enumerate() {
        moves.enqueue(intent(slot, 1, Duration::ZERO), 2).unwrap();
        moves
            .admit_next(index, index as u64 + 1, Duration::ZERO)
            .unwrap();
    }
    let first = intent(90, 3, Duration::from_secs(1));
    let second = intent(1, 4, Duration::from_secs(2));
    moves.enqueue(first, 2).unwrap();
    assert!(moves.contains(first.key));
    assert!(!moves.contains_active(first.key));
    assert!(moves.enqueue(first, 2).is_err());
    moves.enqueue(second, 2).unwrap();
    assert!(moves.queue_full(2));
    assert!(
        moves
            .enqueue(intent(18, 1, Duration::from_secs(3)), 2)
            .is_err()
    );

    let completed = moves.lanes[0].take().unwrap().0;
    moves.admit_next(0, 5, Duration::from_secs(5)).unwrap();
    let (key, lane) = moves.lanes[0].as_ref().unwrap();
    assert_eq!(*key, first.key);
    assert_eq!(lane.timing.queued, Duration::from_secs(4));
    assert_eq!(lane.binding, first.binding);
    let Phase::Submitting(Some(command)) = &lane.phase else {
        panic!("queued owner must retain its exact proposal command");
    };
    let InventoryCommandKind::ProposeOwned(prepared) = &command.kind else {
        panic!("ordinary carried proposal");
    };
    assert_eq!(command.correlation, 5);
    assert_eq!(prepared.context, first.context);
    assert_eq!(prepared.request, first.request);

    let repeat = intent(completed.id, 2, Duration::from_secs(6));
    moves.enqueue(repeat, 2).unwrap();
    moves.lanes[1].take().unwrap();
    moves.admit_next(1, 6, Duration::from_secs(7)).unwrap();
    assert!(moves.contains_active(second.key));
    assert!(moves.contains(repeat.key));
    assert!(!moves.contains_active(repeat.key));
}

#[test]
fn carried_move_cannot_credit_stack_units_or_adopt_a_replayed_proposal() {
    use bace_inventory::{InventoryProposal, ItemChange};
    let mut moves = CarriedMoves::default();
    let request = intent(3, 1, Duration::ZERO);
    let InventoryRequest::Move {
        item, container, ..
    } = request.request
    else {
        unreachable!()
    };
    moves.enqueue(request, 1).unwrap();
    moves.admit_next(0, 15, Duration::ZERO).unwrap();
    let (_, lane) = moves.lanes[0].as_mut().unwrap();
    lane.phase = Phase::AwaitingProposal(15);
    let state = super::super::tests::item(item.0, container.0, 0)
        .entity
        .state;
    let mut source = crate::stack_factory::prepare_split_stack(
        &state,
        1,
        item,
        10,
        ItemPlace::Contained {
            container,
            slot: 1,
            equipped: 0,
        },
        false,
    )
    .unwrap()
    .item;
    source.revision = 3;
    let mut moved = source.clone();
    moved.place = ItemPlace::Contained {
        container,
        slot: 0,
        equipped: 0,
    };
    moved.revision += 1;
    let ticket = bace_simulation::InventoryTicket {
        actor: container,
        operation: 11,
        proposal: InventoryProposal {
            changes: vec![ItemChange {
                before: Some(source),
                after: moved,
            }],
            participants: vec![(container, 1), (item, 3)],
            actor_burden: 0,
            requires_pickup_motion: false,
        },
    };
    let operation = InventoryOperation {
        speech: None,
        item_scripts: Vec::new(),
        item_quests: None,
        storage_fence: None,
        request: request.request,
        binding: request.binding,
        actor_revision: 4,
        ticket,
        corpse_decay: vec![],
        equipment: None,
        equipment_vitals: None,
        equipment_health_update: false,
        equipment_mode_after: None,
        transient: vec![],
        positions: Default::default(),
        world_placement: None,
        enchantments: Default::default(),
    };
    let result = |operation| InventoryOutcome {
        correlation: 15,
        result: Ok(InventoryDecision::Proposed(Box::new(operation))),
    };
    let mut inflated = operation.clone();
    inflated.ticket.proposal.changes[0].after.stack += 1;
    assert!(moves.route_outcome(result(inflated), 1).is_err());
    let mut stale = operation.clone();
    stale.binding.session = SessionId(request.key.generation + 1);
    assert!(moves.route_outcome(result(stale), 1).is_err());
    assert!(moves.route_outcome(result(operation.clone()), 1).is_ok());
    assert!(moves.route_outcome(result(operation), 1).is_err());
}
