use super::*;
use bace_simulation::CharacterRegistrationError;

#[test]
fn moving_death_capture_retries_the_same_operation_without_latching_a_failure() {
    let mut runtime = DeathRuntime::new();
    let actor = EntityId(0x50000001);
    runtime.pending = Some(Pending {
        request: Request {
            operation: 11,
            actor,
            before: 6,
            killer: None,
            killer_is_olthoi: false,
            olthoi: None,
        },
        key: SessionKey {
            id: 1,
            generation: 7,
        },
        binding: CharacterBinding {
            actor,
            account: bace_types::AccountId(1),
            session: bace_gameplay_api::SessionId(7),
        },
        phase: Phase::Capturing(23),
        proof: None,
        cold: None,
        command: None,
        ticket: None,
        equipment_job: None,
        equipment_submitted: false,
        retry: Default::default(),
        ids: vec![],
        loot_clock: None,
        regions: Default::default(),
    });
    let outcome = |correlation, error| PlayerSnapshotOutcome {
        correlation,
        result: Err(error),
    };
    assert!(
        runtime
            .accept_capture(
                outcome(22, CharacterRegistrationError::DurabilityPending),
                100
            )
            .is_err()
    );
    assert!(
        runtime
            .accept_capture(
                outcome(23, CharacterRegistrationError::DurabilityPending),
                100
            )
            .is_ok()
    );
    assert!(runtime.blocked.is_none());
    let p = runtime.pending.as_mut().unwrap();
    assert!(matches!(p.phase, Phase::Capture));
    assert_eq!(p.request.operation, 11);
    p.phase = Phase::Capturing(24);
    assert!(
        runtime
            .accept_capture(
                outcome(24, CharacterRegistrationError::OwnershipMismatch),
                101
            )
            .is_ok()
    );
    assert!(runtime.blocked.is_some());
}
