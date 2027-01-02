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
