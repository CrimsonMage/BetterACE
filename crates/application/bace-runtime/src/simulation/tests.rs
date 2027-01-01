use super::*;
use bace_geometry::Vec3;
use bace_types::{CellId, EntityId};

fn command() -> Command {
    Command::ServerTeleport {
        actor: EntityId(u32::MAX),
        cell: CellId(0x0001_0001),
        position: Vec3::new(0.0, 0.0, 1.0),
    }
}

fn channel(capacity: usize) -> (SimulationInput, SimulationInbox) {
    let (sender, receiver) = mpsc::sync_channel(capacity);
    let admission = Arc::new(Mutex::new(true));
    (
        SimulationInput {
            sender,
            admission: Arc::clone(&admission),
        },
        SimulationInbox {
            receiver,
            admission,
        },
    )
}

#[test]
fn full_returns_command_ownership_without_overwriting_queued_work() {
    let (input, inbox) = channel(1);
    input.try_submit(command()).unwrap();
    let Err(mpsc::TrySendError::Full(returned)) = input.try_submit(command()) else {
        panic!("a full bounded queue must return its command");
    };
    assert!(matches!(
        returned,
        Command::ServerTeleport {
            actor: EntityId(u32::MAX),
            ..
        }
    ));
    assert_eq!(inbox.close_and_discard(), 1);
    assert!(matches!(
        input.try_submit(returned),
        Err(mpsc::TrySendError::Disconnected(_))
    ));
}

#[test]
fn stopped_worker_counts_every_queued_command_and_closes_admission() {
    let (input, inbox) = channel(3);
    for _ in 0..3 {
        input.try_submit(command()).unwrap();
    }
    let report = drive(
        bace_simulation::synthetic_scenario(1, 0).unwrap(),
        inbox,
        Arc::new(AtomicBool::new(true)),
        SimulationConfig {
            command_capacity: 3,
            ..SimulationConfig::default()
        },
    )
    .unwrap();
    assert_eq!(report.ticks, 0);
    assert_eq!(report.rejected_commands, 0);
    assert_eq!(report.discarded_commands, 3);
    assert_eq!(report.p99_upper_bound, None);
    assert!(matches!(
        input.try_submit(command()),
        Err(mpsc::TrySendError::Disconnected(_))
    ));
}

#[test]
fn finite_worker_rejects_processed_invalid_command_without_counting_it_discarded() {
    let (input, inbox) = channel(1);
    input.try_submit(command()).unwrap();
    let report = drive(
        bace_simulation::synthetic_scenario(1, 0).unwrap(),
        inbox,
        Arc::new(AtomicBool::new(false)),
        SimulationConfig {
            command_capacity: 1,
            tick_limit: Some(1),
            real_time: false,
        },
    )
    .unwrap();
    assert_eq!(report.ticks, 1);
    assert_eq!(report.rejected_commands, 1);
    assert_eq!(report.discarded_commands, 0);
    assert!(matches!(
        input.try_submit(command()),
        Err(mpsc::TrySendError::Disconnected(_))
    ));
}

#[test]
fn inbox_guard_closes_admission_during_error_return() {
    fn fail(inbox: SimulationInbox) -> Result<(), SimulationError> {
        let _guard = inbox;
        Err(SimulationError::QueueFull)?;
        Ok(())
    }
    let (input, inbox) = channel(1);
    input.try_submit(command()).unwrap();
    assert!(fail(inbox).is_err());
    assert!(!*input.admission.lock().unwrap());
    assert!(matches!(
        input.try_submit(command()),
        Err(mpsc::TrySendError::Disconnected(_))
    ));
}

#[test]
fn preloaded_progression_requests_require_recovery_even_without_a_character() {
    use bace_gameplay_api::*;
    let mut kernel = bace_simulation::synthetic_scenario(1, 0).unwrap();
    kernel
        .enqueue(Command::RaiseProgression {
            context: ActionContext {
                session: SessionId(1),
                account: bace_types::AccountId(1),
                actor: EntityId(1),
                sequence: 1,
            },
            request: RaiseProgression {
                target: ProgressionTarget::Attribute(AttributeId::Strength),
                amount: 0,
            },
        })
        .unwrap();
    let (_input, inbox) = channel(1);
    let (output, _receive) = mpsc::sync_channel(1);
    let (combat, _combat_receiver) = mpsc::sync_channel(1);
    let (events, _event_receiver) = mpsc::sync_channel(1);
    let recovered = drive_owned(
        kernel,
        inbox,
        Arc::new(AtomicBool::new(true)),
        SimulationConfig::default(),
        test_outputs(output, combat, events),
    );
    assert_eq!(recovered.report.ticks, 0);
    assert!(!recovered.kernel.has_characters());
    assert!(recovered.kernel.has_queued_progression());
    assert!(recovered.requires_recovery());
}

#[test]
fn attribute_transfer_outcome_survives_worker_output_disconnect() {
    let (input, inbox) = channel(1);
    input
        .try_submit(Command::AttributeTransfer(
            bace_simulation::AttributeTransferCommand::Rollback { operation: 1 },
        ))
        .unwrap();
    let (progression, _) = mpsc::sync_channel(1);
    let (combat, _) = mpsc::sync_channel(1);
    let (events, _) = mpsc::sync_channel(1);
    let mut exit = drive_owned(
        Kernel::new(bace_world::World::default(), 1).unwrap(),
        inbox,
        Arc::new(AtomicBool::new(false)),
        SimulationConfig {
            command_capacity: 1,
            tick_limit: Some(1),
            real_time: false,
        },
        test_outputs(progression, combat, events),
    );
    assert_eq!(exit.undelivered_attribute_transfer_outcomes.len(), 1);
    assert!(exit.requires_recovery());
    assert_eq!(
        exit.prepare_durable_shutdown().unwrap_err(),
        "simulation shutdown has unresolved owners (undelivered attribute transfer outcomes)"
    );
    assert_eq!(exit.undelivered_attribute_transfer_outcomes.len(), 1);
}

#[test]
fn item_mana_query_outcome_survives_worker_output_disconnect() {
    let (input, inbox) = channel(1);
    input
        .try_submit(Command::ItemManaQuery(
            bace_simulation::ItemManaQueryRequest {
                correlation: 77,
                binding: bace_gameplay_api::CharacterBinding {
                    actor: EntityId(1),
                    account: bace_types::AccountId(1),
                    session: bace_gameplay_api::SessionId(1),
                },
                target: EntityId(2),
            },
        ))
        .unwrap();
    let (progression, _) = mpsc::sync_channel(1);
    let (combat, _) = mpsc::sync_channel(1);
    let (events, _) = mpsc::sync_channel(1);
    let exit = drive_owned(
        bace_simulation::synthetic_scenario(1, 0).unwrap(),
        inbox,
        Arc::new(AtomicBool::new(false)),
        SimulationConfig {
            command_capacity: 1,
            tick_limit: Some(1),
            real_time: false,
        },
        test_outputs(progression, combat, events),
    );
    assert_eq!(
        exit.kernel
            .peek_item_mana_query_outcome()
            .unwrap()
            .correlation,
        77
    );
    assert!(exit.requires_recovery());
}

#[test]
fn preloaded_combat_requires_recovery_before_first_tick_without_an_actor() {
    use bace_gameplay_api::{ActionContext, CombatRequest, SessionId};
    let mut kernel = Kernel::new(bace_world::World::default(), 1).unwrap();
    kernel
        .enqueue(Command::Combat {
            context: ActionContext {
                session: SessionId(1),
                account: bace_types::AccountId(1),
                actor: EntityId(1),
                sequence: 1,
            },
            request: CombatRequest::CancelAttack,
        })
        .unwrap();
    let (_input, inbox) = channel(1);
    let (output, _) = mpsc::sync_channel(1);
    let (combat, _) = mpsc::sync_channel(1);
    let (events, _) = mpsc::sync_channel(1);
    let exit = drive_owned(
        kernel,
        inbox,
        Arc::new(AtomicBool::new(true)),
        SimulationConfig::default(),
        test_outputs(output, combat, events),
    );
    assert_eq!(exit.report.ticks, 0);
    assert!(exit.kernel.has_queued_combat());
    assert!(exit.requires_recovery());
}

fn test_outputs(
    progression: mpsc::SyncSender<ProgressionOutcome>,
    combat: mpsc::SyncSender<CombatOutcome>,
    events: mpsc::SyncSender<CombatEvent>,
) -> SimulationOutputs {
    let (deaths, _) = mpsc::sync_channel(1);
    let (pve, _) = mpsc::sync_channel(1);
    let (doors, _) = mpsc::sync_channel(1);
    let (door_events, _) = mpsc::sync_channel(1);
    SimulationOutputs {
        social: social::channels(1).0,
        player_deaths: death_outputs::channels(1).0,
        interactions: interaction_outputs::channels(1).0,
        regions: regions::channels(1).0,
        player_admissions: player_admissions::channels(1).0,
        region_admissions: region_admissions::channels(1).0,
        player_snapshots: player_snapshots::channels(1).0,
        item_mana_queries: item_mana_queries::channels(1).0,
        pve_services: pve_service_outputs::channels(1).0,
        npc_services: npc_service_outputs::channels(1).0,
        inventory_output: inventory_outputs::channels(1).0,
        visibility: visibility_outputs::channels(1).0,
        object_view: object_view_outputs::channels(1).0,
        locomotion: locomotion_outputs::channels(1).0,
        physical_resource: physical_resource_outputs::channels(1).0,
        magic_resource: magic_resource_outputs::channels(1).0,
        generator_requests: mpsc::sync_channel(1).0,
        generator_events: mpsc::sync_channel(1).0,
        generator_outcomes: mpsc::sync_channel(1).0,
        generator_retirements: mpsc::sync_channel(1).0,
        npc_proposals: mpsc::sync_channel(1).0,
        npc_notifications: mpsc::sync_channel(1).0,
        cast_outcomes: mpsc::sync_channel(1).0,
        magic_events: mpsc::sync_channel(1).0,
        inventory_proposals: mpsc::sync_channel(1).0,
        pet_events: mpsc::sync_channel(1).0,
        pet_outcomes: mpsc::sync_channel(1).0,
        vendor_outcomes: mpsc::sync_channel(1).0,
        housing_outcomes: mpsc::sync_channel(1).0,
        portal_events: mpsc::sync_channel(1).0,
        portal_proposals: mpsc::sync_channel(1).0,
        physical_launches: mpsc::sync_channel(1).0,
        physical_events: mpsc::sync_channel(1).0,
        server_cast_outcomes: mpsc::sync_channel(1).0,
        housing_proposals: mpsc::sync_channel(1).0,
        skill_outcomes: mpsc::sync_channel(1).0,
        skill_device_outcomes: mpsc::sync_channel(1).0,
        skill_device_proposals: mpsc::sync_channel(1).0,
        attribute_transfer_outcomes: mpsc::sync_channel(1).0,
        healing_kit_outcomes: mpsc::sync_channel(1).0,
        mana_stone_outcomes: mpsc::sync_channel(1).0,
        attribute_transfer_proposals: mpsc::sync_channel(1).0,
        crafting_proposals: mpsc::sync_channel(1).0,
        crafting_outcomes: mpsc::sync_channel(1).0,
        ui_outcomes: mpsc::sync_channel(1).0,
        progression,
        combat,
        events,
        deaths,
        pve,
        doors,
        door_events,
    }
}

#[test]
fn visibility_and_detach_batches_survive_a_full_worker_channel_in_order() {
    use bace_gameplay_api::{CharacterBinding, SessionId, visibility::VisibilityRequest};
    use bace_simulation::{PLAYER_ADMISSION_BATCH, PlayerDetachRequest, VIEW_OUTCOME_BATCH};
    let binding = CharacterBinding {
        actor: EntityId(99),
        account: bace_types::AccountId(3),
        session: SessionId(5),
    };
    // Missing character forces correlated rejections without any real assets.
    // Leave the receiver untouched through two steps. The second batch must
    // remain recoverable behind the first one without blocking other lanes.
    let mut kernel = bace_simulation::synthetic_scenario(1, 0).unwrap();
    let views = VIEW_OUTCOME_BATCH as u64;
    let detaches = PLAYER_ADMISSION_BATCH as u64;
    for step in 0..2 {
        for i in 1..=views {
            kernel
                .enqueue(Command::Visibility(Box::new(VisibilityRequest {
                    correlation: step * views + i,
                    binding,
                    limit: 1,
                    candidates: Vec::new(),
                })))
                .unwrap();
        }
        for i in 1..=detaches {
            kernel
                .enqueue(Command::DetachPlayer(PlayerDetachRequest {
                    correlation: step * detaches + i,
                    binding,
                    expected_revision: 1,
                    capture_final: true,
                    expected_items: vec![],
                }))
                .unwrap();
        }
    }
    let mut exit = SimulationWorker::spawn_with_output_capacity(
        kernel,
        SimulationConfig {
            command_capacity: 256,
            tick_limit: Some(2),
            real_time: false,
        },
        VIEW_OUTCOME_BATCH,
    )
    .unwrap()
    .wait_recover()
    .unwrap();
    assert_eq!(exit.kernel.queued_commands(), 0);
    assert_eq!(exit.visibility.outcomes.len(), VIEW_OUTCOME_BATCH);
    assert_eq!(
        exit.player_admissions.detached.len(),
        PLAYER_ADMISSION_BATCH
    );
    for (i, result) in exit.visibility.outcomes.iter().enumerate() {
        assert_eq!(result.correlation, i as u64 + 1);
        assert_eq!(
            exit.kernel.take_visibility_outcome().unwrap().correlation,
            views + i as u64 + 1
        );
    }
    for (i, result) in exit.player_admissions.detached.iter().enumerate() {
        assert_eq!(result.correlation, i as u64 + 1);
        assert_eq!(
            exit.kernel
                .take_player_detach_outcome()
                .unwrap()
                .correlation,
            detaches + i as u64 + 1
        );
    }
    assert!(exit.kernel.take_visibility_outcome().is_none());
    assert!(exit.kernel.take_player_detach_outcome().is_none());
}
