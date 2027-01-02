use super::*;
use bace_gameplay_api::SessionId;
use bace_types::{AccountId, EntityId};
fn runtime() -> CraftingRuntime {
    let mut runtime = CraftingRuntime::new();
    let context = ActionContext {
        actor: EntityId(0x50000001),
        account: AccountId(1),
        session: SessionId(7),
        sequence: 99,
    };
    runtime.pending = Some(Pending {
        key: SessionKey {
            id: 1,
            generation: 7,
        },
        context,
        binding: CharacterBinding {
            actor: context.actor,
            account: context.account,
            session: context.session,
        },
        source: 2,
        target: 3,
        operation: [3; 16],
        confirm: false,
        motion: None,
        phase: Phase::Submitted,
        submitted: Some(41),
        pending_operation: None,
        rejection: None,
        input: None,
        native: None,
        ticket: None,
        assets: None,
        completion: None,
        salvage: None,
    });
    runtime
}
#[test]
fn quote_and_durable_outcome_correlation_cannot_be_guessed_or_replayed() {
    let mut runtime = runtime();
    let wrong = CraftingOutcome {
        correlation: 40,
        result: Ok(CraftingResult::Pending(5)),
    };
    assert_eq!(*runtime.accept_owner(wrong.clone()).unwrap_err(), wrong);
    assert!(matches!(
        runtime.pending.as_ref().unwrap().phase,
        Phase::Submitted
    ));
    let right = CraftingOutcome {
        correlation: 41,
        result: Ok(CraftingResult::Pending(5)),
    };
    runtime.accept_owner(right.clone()).unwrap();
    let pending = runtime.pending.as_ref().unwrap();
    assert!(matches!(pending.phase, Phase::Saving));
    assert_eq!(pending.context.sequence, 99);
    assert_eq!(pending.operation, [3; 16]);
    assert_eq!(pending.pending_operation, Some(5));
    assert_eq!(*runtime.accept_owner(right.clone()).unwrap_err(), right);
    assert!(runtime.has_pending());
}
#[test]
fn consumed_owner_busy_is_reported_without_replaying_authenticated_sequence() {
    let mut runtime = runtime();
    runtime
        .accept_owner(CraftingOutcome {
            correlation: 41,
            result: Err(bace_crafting::CraftError::Busy),
        })
        .unwrap();
    assert!(matches!(
        runtime.pending.as_ref().unwrap().phase,
        Phase::Failed(_)
    ));
    assert_eq!(runtime.pending.as_ref().unwrap().context.sequence, 99);
}
#[test]
fn unrelated_error_capture_is_returned_without_losing_active_request() {
    let mut runtime = runtime();
    runtime.pending.as_mut().unwrap().phase = Phase::Capturing(3);
    let outcome = PlayerSnapshotOutcome {
        correlation: 4,
        result: Err(bace_simulation::CharacterRegistrationError::OwnershipMismatch),
    };
    assert!(runtime.accept_capture(outcome, 0).is_err());
    assert!(matches!(
        runtime.pending.as_ref().unwrap().phase,
        Phase::Capturing(3)
    ));
    assert!(runtime.has_pending());
}

#[test]
fn ammunition_ids_return_only_before_submission_or_on_a_committed_miss() {
    use bace_motion::{ExecutionClip, MotionPhysics, PreparedMotionChain, RootFrame};
    let clip = ExecutionClip {
        animation: 0x03000001,
        frame_count: 3,
        low: 0,
        high: -1,
        framerate: 30.,
        frames: vec![RootFrame::default(); 3].into(),
        hooks: vec![].into(),
    };
    let clap = Arc::new(
        PreparedMotionChain::prepare(
            vec![clip],
            0,
            0,
            MotionPhysics {
                velocity: bace_geometry::Vec3::ZERO,
                omega: bace_geometry::Vec3::ZERO,
            },
            0x10000057,
            1.,
        )
        .unwrap(),
    );
    let (_, online, work) = crate::crafting_service::tests::fixture::fixture();
    let mut entity = online
        .baseline(work.binding.actor.0)
        .unwrap()
        .0
        .player
        .entity
        .clone();
    entity.object_id = 0x8000_00ff;
    let assets = Arc::new(ColdAssets {
        products: vec![entity.clone()],
        appearance: Default::default(),
        materials: Default::default(),
        clap,
    });
    for (submitted, receipt, generated, reusable) in [
        (false, None, false, true),
        (true, None, false, false),
        (true, Some(false), true, false),
        (true, Some(true), true, false),
        (true, Some(true), false, true),
    ] {
        let mut r = runtime();
        let pending = r.pending.as_mut().unwrap();
        pending.assets = Some(assets.clone());
        pending.pending_operation = submitted.then_some(1);
        if let Some(committed) = receipt {
            let (_, _, mut work) = crate::crafting_service::tests::fixture::fixture();
            if generated {
                work.generated.push(entity.clone());
            }
            pending.completion = Some(CraftingCompletion { work, committed });
        }
        r.finish_pending();
        assert_eq!(r.unused_ids.contains(&entity.object_id), reusable);
    }
}

#[test]
fn equipment_recipe_identity_is_stable_before_and_after_first_rare_check() {
    let actor = 0x5000_0001;
    let root = bace_random::RandomRoot::new([9; 32], 1).unwrap();
    let mut rare = crate::rare_saves::initial_rare_state(&root, actor).unwrap();
    let before = inputs::character_identity(&root, actor, None).unwrap();
    assert_eq!(before, rare.random_identity);
    assert_ne!(
        before,
        inputs::character_identity(&root, actor + 1, None).unwrap()
    );
    rare.attempt_ordinal = 1;
    assert_eq!(
        before,
        inputs::character_identity(&root, actor, Some(rare)).unwrap()
    );
    assert!(inputs::character_identity(&root, actor + 1, Some(rare)).is_err());
    assert!(inputs::character_identity(&root, 0, None).is_err());
    rare.random_identity = [0; 16];
    assert!(inputs::character_identity(&root, actor, Some(rare)).is_err());
}
