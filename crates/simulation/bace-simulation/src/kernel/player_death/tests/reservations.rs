use super::*;

#[test]
fn registry_conflict_returns_the_same_death_without_claiming_inventory_or_publishing_twice() {
    let mut k = fixture();
    let prepared = prepare(&mut k);
    let corpse = prepared.corpse.id;
    let operation = prepared.operation;
    k.magic.reserve_registry(ACTOR, true, 0.).unwrap();
    let result = k.apply_player_death_service(crate::PlayerDeathServiceCommand {
        correlation: 41,
        command: crate::PlayerDeathCommand::Prepare(Box::new(prepared)),
    });
    let Err((error, command)) = result.result else {
        panic!("a different owner still holds the registry");
    };
    assert_eq!(
        error,
        E::Registry(bace_gameplay_api::InventoryRejection::DurabilityPending)
    );
    assert!(k.magic.registry_reserved(ACTOR));
    assert!(k.inventory.reserved(ACTOR));
    assert!(k.inventory.take_proposal().is_none());
    assert!(k.take_player_death_proposal().is_none());
    assert!(!k.world.contains_identity(corpse));

    k.magic.reserve_registry(ACTOR, false, 0.).unwrap();
    let retry = k.apply_player_death_service(crate::PlayerDeathServiceCommand {
        correlation: 42,
        command: *command,
    });
    assert!(retry.result.is_ok());
    let ticket = k.take_player_death_proposal().unwrap();
    assert_eq!((ticket.operation, ticket.corpse), (operation, corpse));
    assert!(k.take_player_death_proposal().is_none());
    assert!(!k.world.contains_identity(corpse));
}

#[test]
fn trusted_death_rejection_returns_exact_corpse_and_retries_after_output_pressure() {
    let mut k = fixture();
    let mut prepared = prepare(&mut k);
    let corpse = prepared.corpse.id;
    let position = prepared.corpse.body.accepted().position();
    prepared.animation_seconds = f64::NAN;
    k.enqueue(crate::Command::PlayerDeathService(
        crate::PlayerDeathServiceCommand {
            correlation: 41,
            command: crate::PlayerDeathCommand::Prepare(Box::new(prepared)),
        },
    ))
    .unwrap();
    k.enqueue(crate::Command::PlayerDeathService(
        crate::PlayerDeathServiceCommand {
            correlation: 42,
            command: crate::PlayerDeathCommand::Retry {
                operation: u64::MAX,
            },
        },
    ))
    .unwrap();
    k.step().unwrap();
    assert!(k.player_death_pending(ACTOR));
    assert!(!k.world.contains_identity(corpse));
    let first = k.take_player_death_service_outcome().unwrap();
    assert_eq!(first.correlation, 41);
    let Err((E::MissingAssets, command)) = first.result else {
        panic!("expected retained invalid preparation")
    };
    let crate::PlayerDeathCommand::Prepare(mut prepared) = *command else {
        panic!("lost prepared body")
    };
    assert_eq!(prepared.corpse.id, corpse);
    assert_eq!(prepared.corpse.body.accepted().position(), position);
    // The second command stayed queued while the single outcome slot was full.
    assert!(k.take_player_death_service_outcome().is_none());
    k.step().unwrap();
    let second = k.take_player_death_service_outcome().unwrap();
    assert_eq!(second.correlation, 42);
    assert!(second.result.is_err());
    prepared.animation_seconds = 0.;
    let result = k.apply_player_death_service(crate::PlayerDeathServiceCommand {
        correlation: 43,
        command: crate::PlayerDeathCommand::Prepare(prepared),
    });
    assert!(result.result.is_ok());
    assert_eq!(k.peek_player_death_proposal().unwrap().corpse, corpse);
}
