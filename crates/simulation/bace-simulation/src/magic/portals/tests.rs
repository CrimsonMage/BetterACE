//! Failure retention for the durable portal-to-magic acknowledgment boundary.
use super::*;
fn pending() -> Magic {
    let mut magic = Magic::new(8);
    let mut driver = CastDriver::default();
    driver
        .begin(
            CastPreparation {
                id: 1,
                spell: 100,
                target: Some(1),
                gestures: vec![],
                uses_mana: false,
                player: false,
                fast_resistable_pk_spell: false,
            },
            1.0,
            CastObservation {
                cell: 1,
                position: Vec3::ZERO,
                alive: true,
                in_portal: false,
                peace_mode: false,
                heading_to_target: None,
                target_valid: true,
                target_in_range: true,
                geometry_clear: true,
                turning_to_target: false,
                manual_turning: false,
            },
        )
        .unwrap();
    magic.recovery.insert(EntityId(1), Default::default());
    magic.attempts.insert(
        EntityId(1),
        Attempt {
            timing: crate::magic::player_commands::Timing::new(1.),
            player_mana_cost: 0,
            item_cast: None,
            item_target: None,
            cast_skill: 100,
            pending_direct: None,
            style_entry: None,
            motion_sequence_offset: 0,
            origin: CastOrigin::Staff {
                actor: EntityId(1),
                event: 7,
            },
            origin_epoch: 0,
            initial_cast: (CellId(1), Vec3::ZERO),
            target: Some(EntityId(1)),
            prepared: Arc::new(PreparedMagicSpell {
                spell: PreparedSpell {
                    id: 100,
                    school: bace_magic::MagicSchool::Life,
                    power: 0,
                    base_mana: 0,
                    range_constant: 0.0,
                    range_per_skill: 0.0,
                    harmful: false,
                    resistable: false,
                    effect: SpellEffect::Portal(bace_magic::PortalEffect::Recall { slot: 2 }),
                },
                gestures: vec![],
                components: vec![],
                component_modifiers: vec![],
                component_loss: 0.0,
                fast_resistable_pk_spell: false,
            }),
            driver,
            random: RandomRoot::new([1; 32], 1)
                .unwrap()
                .event_stream([2; 16], Domain::Magic)
                .unwrap(),
            resources: None,
            motion: None,
            turn_heading: None,
            turn_control: None,
            cast: 1,
            components_confirmed: true,
            component_request_sent: false,
            component_failure: None,
            mana_applied: true,
            portal_request_sent: true,
            portal_operation: Some(5),
            portal_completion: None,
            previous_mode: None,
            terminal: None,
            peace_fizzle: None,
        },
    );
    magic
}
#[test]
fn failed_driver_completion_retains_exact_attempt_for_later_acknowledgment() {
    let mut magic = pending();
    let mut world = World::default();
    assert_eq!(
        magic.finish_portal_service(EntityId(1), 1, Ok(()), &mut world, f64::NAN),
        Err(CastRejection::InvalidState)
    );
    let attempt = magic.attempts.get(&EntityId(1)).unwrap();
    assert_eq!(attempt.portal_operation, Some(5));
    assert_eq!(attempt.portal_completion, None);
    assert_eq!(attempt.driver.stage(), bace_magic::CastStage::Release);
    magic
        .finish_portal_service(EntityId(1), 1, Ok(()), &mut world, 2.0)
        .unwrap();
    assert!(magic.attempts.is_empty());
    assert_eq!(magic.server_outcomes.len(), 1);
    assert_eq!(
        magic
            .recovery
            .get(&EntityId(1))
            .unwrap()
            .snapshot(2.0)
            .unwrap()
            .revision,
        1
    );
}
#[test]
fn recovery_retry_never_releases_again_or_changes_the_accepted_result() {
    let mut magic = pending();
    let mut world = World::default();
    // Inject the precise state after successful driver release but before the
    // fallible recovery recording. Its accepted portal result is immutable.
    let attempt = magic.attempts.get_mut(&EntityId(1)).unwrap();
    attempt.driver.resolve_release(1, 2.0, Ok(())).unwrap();
    attempt.portal_completion = Some(Ok(()));
    assert_eq!(
        magic.finish_portal_service(EntityId(1), 1, Ok(()), &mut world, f64::NAN),
        Err(CastRejection::InvalidState)
    );
    assert!(magic.attempts.contains_key(&EntityId(1)));
    assert!(magic.server_outcomes.is_empty());
    assert_eq!(
        magic.finish_portal_service(
            EntityId(1),
            1,
            Err(CastRejection::InvalidTarget),
            &mut world,
            3.0
        ),
        Err(CastRejection::InvalidState)
    );
    magic
        .finish_portal_service(EntityId(1), 1, Ok(()), &mut world, 3.0)
        .unwrap();
    assert!(magic.attempts.is_empty());
    assert_eq!(magic.server_outcomes.len(), 1);
    assert_eq!(
        magic.server_outcomes[0].result,
        Ok(CastChange::Completed { cast: 1 })
    );
    assert_eq!(
        magic
            .recovery
            .get(&EntityId(1))
            .unwrap()
            .snapshot(3.0)
            .unwrap()
            .revision,
        1
    );
}

#[test]
fn fixcast_cannot_discard_paid_portals_and_meter_is_delivered_once_under_pressure() {
    let mut magic = pending();
    let mut world = World::default();
    let context = ActionContext {
        actor: EntityId(1),
        account: bace_types::AccountId(7),
        session: bace_gameplay_api::SessionId(2),
        sequence: 43,
    };
    let attempt = magic.attempts.get_mut(&context.actor).unwrap();
    attempt.origin = CastOrigin::Player(context);
    attempt.timing.gesture = Some((2.0, 0.5));
    assert!(!magic.fix_cast(context, &mut world, 9.0).unwrap());
    let mut attempt = magic.attempts.remove(&context.actor).unwrap();
    assert_eq!(attempt.portal_operation, Some(5));
    assert!(magic.outcomes.is_empty());
    magic.set_cast_meter(context.actor, Some(true));
    magic.capacity = 1;
    magic.events.push_back(MagicEvent::Turning {
        actor: context.actor,
        cast: 1,
        target: context.actor,
    });
    assert!(!magic.report_cast_efficiency(&mut attempt, 2.25));
    magic.take_event().unwrap();
    assert!(!magic.report_cast_efficiency(&mut attempt, 2.25));
    assert_eq!(
        magic.take_event(),
        Some(MagicEvent::CastEfficiency {
            context,
            percent: 50.
        })
    );
    assert!(magic.report_cast_efficiency(&mut attempt, 2.5));
    assert!(magic.take_event().is_none());
}

#[test]
fn fixcast_requires_same_generation_and_strictly_more_than_five_seconds() {
    let mut magic = pending();
    let mut world = super::super::periodic_tests::world(false, 100);
    let context = ActionContext {
        actor: EntityId(1),
        account: bace_types::AccountId(7),
        session: bace_gameplay_api::SessionId(2),
        sequence: 43,
    };
    let attempt = magic.attempts.get_mut(&context.actor).unwrap();
    attempt.origin = CastOrigin::Player(context);
    attempt.driver = CastDriver::default();
    attempt.mana_applied = false;
    attempt.portal_request_sent = false;
    attempt.portal_operation = None;
    let request = ActionContext {
        sequence: 44,
        ..context
    };
    assert!(!magic.fix_cast(request, &mut world, 6.0).unwrap());
    assert!(
        !magic
            .fix_cast(
                ActionContext {
                    session: bace_gameplay_api::SessionId(3),
                    ..request
                },
                &mut world,
                6.1
            )
            .unwrap()
    );
    assert!(magic.fix_cast(request, &mut world, 6.1).unwrap());
    assert!(!magic.busy(context.actor));
    let outcome = magic.take_outcome().unwrap();
    assert_eq!(outcome.context, context);
    assert_eq!(outcome.result, Ok(CastChange::Cancelled { cast: 1 }));
    assert!(!magic.fix_cast(request, &mut world, 6.2).unwrap());
    assert!(magic.take_outcome().is_none());
}
