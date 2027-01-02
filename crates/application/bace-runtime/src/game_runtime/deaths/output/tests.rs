use super::*;
use bace_gameplay_api::visibility::{AcceptedObjectMotion, AcceptedObjectView};
use bace_replication::SequenceKind;

#[test]
fn death_without_announcement_still_queues_the_exact_preparation_request() {
    let mut deaths = DeathRuntime::new();
    let actor = EntityId(0x5000_0001);
    deaths.accept_event(PlayerDeathEvent::Prepare {
        operation: 7,
        actor,
        before_revision: 23,
        killer: Some(actor),
        killer_is_olthoi: false,
        corpse_killer: None,
        olthoi: None,
        announcement: None,
    });
    assert!(deaths.deliveries.is_empty());
    assert!(deaths.has_pending());
    let request = deaths.requests.pop_front().unwrap();
    assert_eq!(
        (request.actor, request.operation, request.before),
        (actor, 7, 23)
    );
}

#[test]
fn presentation_pressure_leaves_space_for_the_receipt_that_unlocks_the_corpse() {
    let mut deaths = DeathRuntime::new();
    for id in 1..LIMIT {
        assert!(deaths.room());
        deaths.accept_event(PlayerDeathEvent::ProtectionExpired {
            actor: EntityId(id as u32),
            recipient: None,
        });
    }
    assert!(!deaths.room());
    assert!(deaths.completion_room());
    deaths.deliveries.pop_front();
    assert!(deaths.room());
}

#[tokio::test]
async fn death_start_uses_exact_motion_bytes_before_advancing_private_or_observer_owners() {
    // Pinned ACE GameMessageUpdateMotion is queue 10 and shares its object
    // counter across private and observer publication. The accepted death
    // substate is frozen. See bace-world/tests/locomotion.rs for the
    // simulation-owned projection of Dead without action callbacks.
    let (_cluster, _directory, mut runtime, _key, binding) =
        crate::game_runtime::portals::tests::output_runtime().await;
    let actor = binding.actor;
    let accepted = AcceptedObjectView {
        entity: actor,
        cell: 0x1234_0001,
        position: [1., 2., 3.],
        velocity: [0.; 3],
        heading_radians: 0.,
        grounded: true,
        epoch: 1,
        held: false,
        motion: Ok(Some(AcceptedObjectMotion {
            cast_substate: None,
            autonomous: false,
            style: 0x8000_003d,
            forward_motion: 0x4000_0011, // ACE MotionCommand.Dead
            forward_rate: 1.,
            sidestep_rate: 0.,
            turn_rate: 0.,
            actions: vec![],
            goal: None,
        })),
    };
    let motion = bace_replication::project_accepted_server_motion(&accepted).unwrap();
    let (expected, before_event, before_movement) = {
        let replica = runtime.players.replication(actor).unwrap();
        let mut counters = replica.properties.proposal_copy();
        let packet = bace_replication::project_server_motion(
            actor.0,
            &motion,
            &mut counters,
            BatchLimits {
                max_messages: 1,
                max_bytes: runtime.limits.message_bytes,
                max_message_bytes: runtime.limits.message_bytes,
                max_string_bytes: 4096,
            },
        )
        .unwrap();
        (
            packet,
            replica.events.next_sequence(),
            replica.properties.current(SequenceKind::ObjectMovement, 0),
        )
    };
    assert!(expected.bytes.len() < 8192);
    assert!(!runtime.visibility.service.pending());
    // An old login's death must not advance this player's counters or
    // keep the following valid delivery from reaching the observer queue.
    let stale = CharacterBinding {
        session: bace_gameplay_api::SessionId(binding.session.0 + 1),
        ..binding
    };
    for (operation, recipient) in [(6, stale), (7, binding)] {
        runtime
            .deaths
            .push(DeathDeliveryWork::Event(PlayerDeathEvent::Started {
                operation,
                recipient: Some(recipient),
                actor,
                motion: 0x4000_0011,
                until_tick: 30,
                num_deaths: 1,
                death_level: None,
                vitae_pool: None,
                vitae: None,
                purge_bad: false,
                suicide: false,
                accepted: Ok(accepted.clone()),
            }));
    }
    let budget = 16 * 1024 * 1024;
    let hold = |runtime: &mut GameRuntime, remaining: usize| {
        runtime
            .retain_observer_messages(vec![(
                actor,
                vec![ReplicationMessage {
                    queue: 10,
                    bytes: vec![0; budget - remaining],
                }],
            )])
            .unwrap();
    };
    hold(&mut runtime, expected.bytes.len() - 1);
    runtime.project_death_deliveries().unwrap();
    assert!(matches!(
        runtime.pending_death_delivery().map(|d| &d.work),
        Some(DeathDeliveryWork::Event(PlayerDeathEvent::Started {
            operation: 7,
            ..
        }))
    ));
    assert!(runtime.network_output.is_empty());
    {
        let replica = runtime.players.replication(actor).unwrap();
        assert_eq!(replica.events.next_sequence(), before_event);
        assert_eq!(
            replica.properties.current(SequenceKind::ObjectMovement, 0),
            before_movement
        );
    }
    let old = runtime.pending_reward_observers().unwrap().sequence;
    runtime.acknowledge_reward_observers(old).unwrap();

    hold(&mut runtime, expected.bytes.len());
    assert!(!runtime.observer_room(1, 8192));
    assert!(runtime.observer_room(1, expected.bytes.len()));
    runtime.project_death_deliveries().unwrap();
    assert!(runtime.pending_death_delivery().is_none());
    assert_eq!(runtime.network_output.len(), 1);
    let filler = runtime.pending_reward_observers().unwrap().sequence;
    runtime.acknowledge_reward_observers(filler).unwrap();
    let observer = runtime.pending_reward_observers().unwrap();
    assert_eq!(observer.messages.len(), 1);
    assert_eq!(observer.messages[0].queue, 10);
    assert_eq!(observer.messages[0].bytes, expected.bytes);
    let replica = runtime.players.replication(actor).unwrap();
    assert!(replica.events.next_sequence() > before_event);
    assert_ne!(
        replica.properties.current(SequenceKind::ObjectMovement, 0),
        before_movement
    );
}

#[tokio::test]
async fn detached_death_keeps_world_delivery_without_waiting_for_a_replacement_login() {
    let (_cluster, _directory, mut runtime, key, binding) =
        crate::game_runtime::portals::tests::output_runtime().await;
    let actor = binding.actor;
    let presentation = |corpse| CompletedPresentation {
        actor,
        binding,
        corpse: EntityId(corpse),
        corpse_visibility: None,
        world_visibility: vec![],
    };
    runtime.sessions.get_mut(&key).unwrap().disconnected = true;
    assert!(
        !runtime
            .project_death_inventory_for_session(7, presentation(0))
            .unwrap()
    );
    assert!(runtime.deaths.completed_presentations.is_empty());

    let later = CharacterBinding {
        session: bace_gameplay_api::SessionId(key.generation + 1),
        ..binding
    };
    runtime.players.replication(actor).unwrap().binding = later;
    let next = runtime
        .players
        .replication(actor)
        .unwrap()
        .events
        .next_sequence();
    assert!(
        runtime
            .project_death_inventory_for_session(7, presentation(0))
            .unwrap()
    );
    assert!(
        runtime
            .project_death_inventory_for_session(8, presentation(42))
            .unwrap()
    );
    assert_eq!(runtime.deaths.completed_presentations[&7].binding, binding);
    assert_eq!(
        runtime.deaths.completed_presentations[&8].corpse,
        EntityId(42)
    );
    assert_eq!(
        runtime
            .players
            .replication(actor)
            .unwrap()
            .events
            .next_sequence(),
        next
    );
    assert!(runtime.network_output.is_empty());
}
