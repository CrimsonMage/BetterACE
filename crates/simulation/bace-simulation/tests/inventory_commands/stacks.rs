//! ACE 47edade3 Player_Inventory.cs:2354–2403 and 3010–3042 recheck the
//! source after approach and pickup. Exercise the simulation decision and
//! durable receipt boundaries with multiple outstanding inspections.
use super::*;
use bace_gameplay_api::{InventoryRejection as Error, InventoryRequest as Request};
use bace_simulation::{InventoryInspection, InventoryLivePrepared};

const ACTOR: EntityId = EntityId(1);
pub(super) const CHEST: EntityId = EntityId(0x8000_0020);
const EXTERNAL: EntityId = EntityId(0x8000_0021);

fn enqueue(k: &mut Kernel, correlation: u64, kind: InventoryCommandKind) {
    k.try_enqueue(Command::Inventory(Box::new(InventoryCommand {
        correlation,
        kind,
    })))
    .ok()
    .unwrap();
}

fn submit(
    k: &mut Kernel,
    correlation: u64,
    kind: InventoryCommandKind,
) -> Result<InventoryDecision, Error> {
    enqueue(k, correlation, kind);
    k.step().unwrap();
    let outcome = k.take_inventory_outcome().unwrap();
    assert_eq!(outcome.correlation, correlation);
    outcome.result
}

fn split(source: EntityId, amount: i32) -> Request {
    Request::SplitToContainer {
        item: source,
        container: ACTOR,
        placement: 0,
        amount,
    }
}
fn prepared(sequence: u32, request: Request, fresh: Option<EntityId>) -> InventoryPreparedRequest {
    let mut authority = authority();
    authority.new_item = fresh;
    InventoryPreparedRequest {
        context: context(sequence),
        request,
        authority,
        split: fresh.map(|id| {
            let mut split = preparation();
            split.fresh.id = id;
            if let Request::SplitToContainer { amount, .. } = request {
                split.fresh.stack = amount as u32;
            }
            split
        }),
        drop: None,
    }
}
fn owned(sequence: u32, request: Request, fresh: Option<EntityId>) -> InventoryCommandKind {
    InventoryCommandKind::ProposeOwned(Box::new(prepared(sequence, request, fresh)))
}
fn live(evidence: InventoryInspection, fresh: Option<EntityId>) -> InventoryCommandKind {
    InventoryCommandKind::ProposeLive(Box::new(InventoryLivePrepared {
        speech: None,
        request: prepared(evidence.context.sequence, evidence.request, fresh),
        evidence,
        motions: pickup_chains(),
        constructed_acquisition: false,
        item_quests: None,
        drop_shape: None,
        use_radius: 0.6,
    }))
}

pub(super) fn external_container() -> Kernel {
    // This fixture exercises an explicitly opened chest. A dropped backpack
    // no longer inherits its previous owner's private inventory view.
    let mut physical = drop(&fixture(), 1);
    physical.spawn.position = Vec3::new(0., 4., 0.);
    let mut k = physical_fixture_with_world_item(Some((CHEST, physical.spawn)));
    let mut chest = item(CHEST);
    chest.template = 501;
    chest.place = ItemPlace::World;
    chest.is_container = true;
    chest.pack_slot = true;
    chest.stack = 1;
    chest.maximum_stack = 1;
    k.register_inventory_item(chest).unwrap();
    let mut container = *k.inventory_container(ACTOR).unwrap();
    container.id = CHEST;
    container.root_owner = None;
    container.open = true;
    k.register_inventory_container(container).unwrap();
    let mut external = item(EXTERNAL);
    external.place = ItemPlace::Contained {
        container: CHEST,
        slot: 0,
        equipped: 0,
    };
    k.register_inventory_item(external).unwrap();
    assert_eq!(k.inventory_count(ACTOR, 500), 10);
    k
}

fn proposal_after_approach(
    k: &mut Kernel,
    correlation: u64,
    rejected: usize,
) -> InventoryOperation {
    let mut blocked = 0;
    for _ in 0..300 {
        k.step().unwrap();
        while let Some(outcome) = k.take_inventory_outcome() {
            if outcome.correlation != correlation {
                assert!(matches!(outcome.result, Err(Error::Busy)), "{outcome:?}");
                blocked += 1;
                continue;
            }
            match outcome.result.unwrap() {
                InventoryDecision::MotionStarted | InventoryDecision::Motion(_) => {}
                InventoryDecision::Proposed(operation) => {
                    assert_eq!(blocked, rejected);
                    return *operation;
                }
                other => panic!("{other:?}"),
            }
        }
    }
    panic!("missing pickup proposal")
}

#[test]
fn overlapping_external_put_and_incrementing_splits_commit_only_the_winner() {
    for split_first in [false, true] {
        let mut k = external_container();
        let put = Request::Move {
            item: EXTERNAL,
            container: ACTOR,
            placement: 0,
        };
        let first = if split_first { split(EXTERNAL, 3) } else { put };
        let evidence = inspect(&mut k, 3, first);
        assert_eq!(evidence.target, Some(CHEST));
        let later: Vec<_> = (1..=9)
            .map(|n| inspect(&mut k, 4 + n, split(EXTERNAL, n as i32)))
            .collect();
        let move_later = inspect(&mut k, 14, put);
        let delayed = inspect(&mut k, 15, split(EXTERNAL, 1));
        enqueue(&mut k, 3, live(evidence, split_first.then_some(FRESH)));
        for (i, inspected) in later.into_iter().enumerate() {
            enqueue(
                &mut k,
                5 + i as u64,
                live(inspected, Some(EntityId(0x8000_0030 + i as u32))),
            );
        }
        enqueue(&mut k, 14, live(move_later, None));
        let operation = proposal_after_approach(&mut k, 3, 10);
        assert_eq!(k.inventory_item(EXTERNAL).unwrap().stack, 10);
        assert!(k.inventory_item(FRESH).is_none());
        assert_eq!(k.inventory_count(ACTOR, 500), 10);
        commit(&mut k, &operation, 16);
        for _ in 0..20 {
            k.step().unwrap();
        }
        assert_eq!(
            submit(&mut k, 17, live(delayed, Some(EntityId(0x8000_0040)))).unwrap_err(),
            Error::InvalidState
        );
        assert_eq!(
            submit(
                &mut k,
                18,
                InventoryCommandKind::Commit(receipt(&operation))
            )
            .unwrap_err(),
            Error::InvalidState
        );
        let external = k.inventory_item(EXTERNAL).unwrap();
        let remaining = if split_first { 7 } else { 0 };
        assert_eq!(external.stack, if split_first { 7 } else { 10 });
        assert!(
            matches!(external.place,ItemPlace::Contained { container,.. } if container == if split_first { CHEST } else { ACTOR })
        );
        assert_eq!(k.inventory_count(ACTOR, 500) + remaining, 20);
        assert_eq!(
            k.inventory_item(FRESH).map(|i| i.stack),
            split_first.then_some(3)
        );
        assert!(!k.has_inventory_command_state());
    }
}

#[test]
fn split_never_reuses_an_identity_outside_the_carried_graph() {
    for container_only in [false, true] {
        let mut k = fixture();
        if container_only {
            let mut other = *k.inventory_container(ACTOR).unwrap();
            other.id = FRESH;
            other.root_owner = None;
            k.register_inventory_container(other).unwrap();
        } else {
            let mut other = *k.inventory_container(ACTOR).unwrap();
            other.id = EntityId(2);
            other.root_owner = Some(other.id);
            k.register_inventory_container(other).unwrap();
            let mut occupied = item(FRESH);
            occupied.place = ItemPlace::Contained {
                container: other.id,
                slot: 0,
                equipped: 0,
            };
            k.register_inventory_item(occupied).unwrap();
        }
        assert_eq!(
            submit(&mut k, 1, owned(1, split(SOURCE, 3), Some(FRESH))).unwrap_err(),
            Error::InvalidState
        );
        assert_eq!(k.inventory_item(SOURCE).unwrap().stack, 10);
        assert!(!k.has_inventory_command_state());
    }
}
