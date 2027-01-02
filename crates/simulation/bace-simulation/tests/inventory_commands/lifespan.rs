//! ACE Container_Tick.Inventory_Tick removes a complete stack. BetterACE
//! additionally fences custody and all shifted rows until the durable receipt.
use super::*;
use bace_gameplay_api::InventoryRejection as Error;
use bace_inventory::lifespan::Lifespan;

const PLAYER: CharacterBinding = CharacterBinding {
    actor: EntityId(1),
    account: AccountId(1),
    session: SessionId(7),
};

fn entered(source: InventoryItem) -> Kernel {
    let mut kernel = fixture_with_source(source);
    kernel
        .register_character_ui(
            PLAYER,
            bace_simulation::OwnedUiState {
                state: Default::default(),
                known_spells: vec![],
                component_templates: vec![],
                entered: true,
            },
        )
        .unwrap();
    kernel
}

fn attempt(k: &mut Kernel, kind: InventoryCommandKind) -> Result<InventoryDecision, Error> {
    k.try_enqueue(Command::Inventory(Box::new(InventoryCommand {
        correlation: 7,
        kind,
    })))
    .ok()
    .unwrap();
    k.step().unwrap();
    k.take_inventory_outcome().unwrap().result
}

fn expire(binding: CharacterBinding, revision: u64, unix_millis: u64) -> InventoryCommandKind {
    let mut source = bace_content::WeenieV1 {
        schema_version: 1,
        weenie_id: 500,
        class_name: "expired".into(),
        weenie_type: 1,
        last_modified: None,
        properties: Default::default(),
    };
    source
        .properties
        .ints
        .push(bace_content::Property { id: 267, value: 60 });
    bace_inventory::lifespan::stamp_new(&mut source, 100_000);
    InventoryCommandKind::ExpireItem {
        binding,
        item: SOURCE,
        revision,
        lifespan: Lifespan::from_item(&source).unwrap(),
        unix_millis,
    }
}

#[test]
fn expiry_rechecks_binding_deadline_and_revision_before_reserving_slots() {
    let mut k = entered(item(SOURCE));
    let mut sibling = item(FRESH);
    sibling.place = ItemPlace::Contained {
        container: PLAYER.actor,
        slot: 1,
        equipped: 0,
    };
    k.register_inventory_item(sibling.clone()).unwrap();
    for (command, error) in [
        (expire(PLAYER, 1, 159_000), Error::InvalidState),
        (expire(PLAYER, 2, 159_001), Error::StaleSnapshot),
        (
            expire(
                CharacterBinding {
                    session: SessionId(1),
                    ..PLAYER
                },
                1,
                160_000,
            ),
            Error::NotBound,
        ),
    ] {
        assert_eq!(attempt(&mut k, command).unwrap_err(), error);
    }
    let InventoryDecision::Expiring(ticket) = attempt(&mut k, expire(PLAYER, 1, 159_001)).unwrap()
    else {
        panic!("expected spent item reservation")
    };
    assert!(k.take_inventory_proposal().is_none());
    assert_eq!(k.inventory_item(SOURCE), Some(&item(SOURCE)));
    assert_eq!(k.inventory_item(FRESH), Some(&sibling));
    assert_eq!(ticket.proposal.changes.len(), 2);
    assert!(attempt(&mut k, expire(PLAYER, 1, 159_001)).is_err());
    assert!(
        attempt(
            &mut k,
            InventoryCommandKind::Commit(InventoryReceipt {
                operation: ticket.operation,
                revisions: vec![(SOURCE, 2)],
            })
        )
        .is_err()
    );
    assert_eq!(k.inventory_item(SOURCE), Some(&item(SOURCE)));
    attempt(
        &mut k,
        InventoryCommandKind::Reject {
            operation: ticket.operation,
        },
    )
    .unwrap();
    assert_eq!(k.inventory_item(FRESH), Some(&sibling));
    let InventoryDecision::Expiring(retry) = attempt(&mut k, expire(PLAYER, 1, 900_000)).unwrap()
    else {
        panic!("expiry retry was lost")
    };
    let revisions = retry
        .proposal
        .changes
        .iter()
        .map(|c| (c.after.id, c.after.revision))
        .collect();
    attempt(
        &mut k,
        InventoryCommandKind::Commit(InventoryReceipt {
            operation: retry.operation,
            revisions,
        }),
    )
    .unwrap();
    assert!(k.inventory_item(SOURCE).is_none());
    assert!(matches!(
        k.inventory_item(FRESH).unwrap().place,
        ItemPlace::Contained { slot: 0, .. }
    ));
}

#[test]
fn expiry_cannot_skip_dequip_or_destroy_an_active_device() {
    for worn in [true, false] {
        let mut source = item(SOURCE);
        if worn {
            source.valid_wield = 0x0100_0000;
            source.place = ItemPlace::Contained {
                container: PLAYER.actor,
                slot: 0,
                equipped: 0x0100_0000,
            };
        } else {
            source.active_pet = true;
        }
        let mut k = entered(source.clone());
        assert!(attempt(&mut k, expire(PLAYER, 1, 900_000)).is_err());
        assert_eq!(k.inventory_item(SOURCE), Some(&source));
    }
}

// A timer is a request to recheck custody. It cannot spend a stale revision
// or bypass either the inventory proposal or its world placement receipt.
#[test]
fn ground_expiry_refuses_stale_pickup_and_waits_for_exact_receipt() {
    use bace_gameplay_api::InventoryRequest;
    let mut k = fixture();
    let physical = drop(&k, 1);
    let operation = propose(
        &mut k,
        1,
        InventoryRequest::Drop { item: SOURCE },
        Some(physical),
    );
    commit(&mut k, &operation, 2);
    let _ = k.take_stack_world_placement();
    let revision = k.inventory_item(SOURCE).unwrap().revision;
    let expire = |revision, unix_millis| InventoryCommandKind::ExpireGround {
        root: SOURCE,
        revision,
        due_millis: 305000,
        unix_millis,
    };
    assert!(
        !InventoryCommand {
            correlation: 7,
            kind: expire(revision, 304999)
        }
        .valid_bounds()
    );
    assert_eq!(
        attempt(&mut k, expire(revision - 1, 305000)).unwrap_err(),
        Error::StaleSnapshot
    );
    let InventoryDecision::Expiring(ticket) = attempt(&mut k, expire(revision, 305000)).unwrap()
    else {
        panic!("expected ground reservation")
    };
    assert!(attempt(&mut k, expire(revision, 305000)).is_err());
    assert!(
        attempt(
            &mut k,
            InventoryCommandKind::Propose(Box::new(InventoryPreparedRequest {
                context: context(3),
                request: InventoryRequest::Move {
                    item: SOURCE,
                    container: EntityId(1),
                    placement: 0
                },
                authority: authority(),
                split: None,
                drop: None,
            }))
        )
        .is_err()
    );
    let operation = ticket.operation;
    assert!(
        attempt(
            &mut k,
            InventoryCommandKind::Commit(InventoryReceipt {
                operation,
                revisions: vec![(SOURCE, revision)]
            })
        )
        .is_err()
    );
    assert!(k.world().contains_identity(SOURCE));
    assert!(matches!(
        attempt(&mut k, InventoryCommandKind::Reject { operation }),
        Ok(InventoryDecision::Rejected { .. })
    ));
    assert_eq!(k.inventory_item(SOURCE).unwrap().revision, revision);
    assert!(k.world().contains_identity(SOURCE));
    let InventoryDecision::Expiring(ticket) = attempt(&mut k, expire(revision, 305100)).unwrap()
    else {
        panic!("expiry retry")
    };
    let receipt = InventoryReceipt {
        operation: ticket.operation,
        revisions: vec![(SOURCE, revision + 1)],
    };
    assert!(matches!(
        attempt(&mut k, InventoryCommandKind::Commit(receipt.clone())),
        Ok(InventoryDecision::Committed(_))
    ));
    assert!(k.inventory_item(SOURCE).is_none());
    assert!(!k.world().contains_identity(SOURCE));
    assert!(attempt(&mut k, InventoryCommandKind::Commit(receipt)).is_err());
}

#[test]
fn dropped_pack_loses_private_open_state_but_a_real_open_view_defers_decay() {
    let mut k = physical_fixture();
    let bag = EntityId(0x80000021);
    let mut pack = item(bag);
    pack.is_container = true;
    pack.pack_slot = true;
    pack.stack = 1;
    pack.maximum_stack = 1;
    let mut container = *k.inventory_container(PLAYER.actor).unwrap();
    container.id = bag;
    k.register_inventory_item(pack).unwrap();
    k.register_inventory_container(container).unwrap();
    let physical = drop(&k, 1);
    let operation = propose(
        &mut k,
        1,
        bace_gameplay_api::InventoryRequest::Drop { item: bag },
        Some(physical),
    );
    commit(&mut k, &operation, 2);
    let container = k.inventory_container(bag).unwrap();
    assert!(!container.open);
    assert_eq!(container.root_owner, None);

    let mut k = super::stacks::external_container();
    let root = super::stacks::CHEST;
    assert!(k.inventory_container(root).unwrap().open);
    let revision = k.inventory_item(root).unwrap().revision;
    assert_eq!(
        attempt(
            &mut k,
            InventoryCommandKind::ExpireGround {
                root,
                revision,
                due_millis: 100,
                unix_millis: 100
            }
        )
        .unwrap_err(),
        Error::DurabilityPending
    );
    assert!(k.world().contains_identity(root));
}

#[test]
fn timed_carried_pack_cannot_orphan_contents_and_can_retire_when_empty() {
    for loaded in [true, false] {
        let mut pack = item(SOURCE);
        pack.stack = 1;
        pack.maximum_stack = 1;
        pack.pack_slot = true;
        pack.is_container = true;
        let mut k = entered(pack);
        let mut container = *k.inventory_container(PLAYER.actor).unwrap();
        container.id = SOURCE;
        k.register_inventory_container(container).unwrap();
        if loaded {
            let mut child = item(FRESH);
            child.place = ItemPlace::Contained {
                container: SOURCE,
                slot: 0,
                equipped: 0,
            };
            k.register_inventory_item(child.clone()).unwrap();
            assert_eq!(
                attempt(&mut k, expire(PLAYER, 1, 160000)).unwrap_err(),
                Error::InvalidState
            );
            assert_eq!(k.inventory_item(FRESH), Some(&child));
            assert!(k.inventory_container(SOURCE).is_some());
            continue;
        }
        let InventoryDecision::Expiring(ticket) =
            attempt(&mut k, expire(PLAYER, 1, 160000)).unwrap()
        else {
            panic!("empty pack reservation")
        };
        let receipt = InventoryReceipt {
            operation: ticket.operation,
            revisions: vec![(SOURCE, 2)],
        };
        assert!(matches!(
            attempt(&mut k, InventoryCommandKind::Commit(receipt)),
            Ok(InventoryDecision::Committed(_))
        ));
        assert!(k.inventory_container(SOURCE).is_none());
        assert!(k.inventory_item(SOURCE).is_none());
    }
}
