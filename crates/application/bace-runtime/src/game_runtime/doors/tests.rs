use super::*;
use bace_wire::{GameEventEnvelope, opcode::GameEventType};

#[tokio::test]
async fn a_door_timeout_releases_use_while_observer_motion_is_blocked() {
    let (_cluster, _directory, mut runtime, key, binding) =
        Box::pin(crate::game_runtime::portals::tests::output_runtime()).await;
    let door = EntityId(0x7860_202c);
    runtime
        .retain_observer_messages((0..256).map(|_| (door, Vec::new())).collect())
        .unwrap();
    runtime.doors.event = Some(DoorEvent {
        activated: false,
        switch_motion: None,
        door,
        style: 0x003d,
        motion: Some(bace_interactions::DoorMotion {
            generation: 1,
            open: true,
            server_control: 1,
            animation_sequence: 1,
            autonomous: false,
        }),
        physics: None,
        locked: None,
    });
    runtime.doors.outcome = Some(DoorOutcome {
        context: ActionContext {
            actor: binding.actor,
            account: binding.account,
            session: binding.session,
            sequence: 41,
        },
        result: Err(DoorRejection::OutOfRange),
    });

    runtime.poll_doors().unwrap();
    assert!(
        runtime.doors.event.is_some(),
        "observer motion remains queued"
    );
    assert!(
        runtime.doors.outcome.is_none(),
        "owner completion was adopted"
    );
    let NetworkCommand::SendOrderedBatch {
        key: recipient,
        messages,
    } = runtime.network_output.pop_back().unwrap()
    else {
        panic!("expected a private door completion");
    };
    assert_eq!(recipient, key);
    assert_eq!(messages.len(), 1);
    let (queue, bytes) = &messages[0];
    let event = GameEventEnvelope::decode(bytes, 4).unwrap();
    assert_eq!(*queue, 9);
    assert_eq!(event.object_id, binding.actor.0);
    assert_eq!(event.event, GameEventType::UseDone);
    assert_eq!(event.payload, &0x0498_u32.to_le_bytes());

    let pending = runtime.network_output.len();
    runtime.poll_doors().unwrap();
    assert_eq!(runtime.network_output.len(), pending);
}

// ACE 47edade3 Door.ActOnUse, GameEventCommunicationTransientString,
// GameMessageSound and Sound.OpenFailDueToLock (0x94).
#[tokio::test]
async fn locked_door_feedback_is_once_only_and_the_sound_origin_is_the_door() {
    let (_cluster, _directory, mut runtime, key, binding) =
        Box::pin(crate::game_runtime::portals::tests::output_runtime()).await;
    let door = EntityId(0x7860_202c);
    runtime.doors.outcome = Some(DoorOutcome {
        context: ActionContext {
            actor: binding.actor,
            account: binding.account,
            session: binding.session,
            sequence: 42,
        },
        result: Ok(DoorChange::Locked { door }),
    });
    let pending = runtime.network_output.len();
    runtime
        .retain_observer_messages((0..256).map(|_| (door, vec![])).collect())
        .unwrap();
    runtime.poll_doors().unwrap();
    assert!(runtime.doors.outcome.is_some());
    assert_eq!(runtime.network_output.len(), pending);
    while let Some(work) = runtime.pending_reward_observers() {
        runtime.acknowledge_reward_observers(work.sequence).unwrap();
    }
    runtime.poll_doors().unwrap();
    runtime.poll_doors().unwrap();
    assert!(runtime.doors.outcome.is_none());
    assert_eq!(runtime.network_output.len(), pending + 1);
    let NetworkCommand::SendOrderedBatch {
        key: recipient,
        messages,
    } = runtime.network_output.pop_back().unwrap()
    else {
        panic!("missing private lock feedback")
    };
    assert_eq!(recipient, key);
    assert_eq!(messages.len(), 2);
    assert_eq!((messages[0].0, messages[1].0), (9, 9));
    let text = GameEventEnvelope::decode(&messages[0].1, 128).unwrap();
    assert_eq!(text.object_id, binding.actor.0);
    assert_eq!(text.event, GameEventType::CommunicationTransientString);
    let mut reader = bace_wire::Reader::new(text.payload);
    assert_eq!(reader.string16(128).unwrap(), "The door is locked!");
    let done = GameEventEnvelope::decode(&messages[1].1, 4).unwrap();
    assert_eq!(done.event, GameEventType::UseDone);
    assert_eq!(done.payload, &0u32.to_le_bytes());
    let work = runtime.pending_reward_observers().unwrap();
    assert_eq!(work.actor, door);
    assert_eq!(work.messages.len(), 1);
    assert_eq!(work.messages[0].queue, 10);
    assert_eq!(
        work.messages[0].bytes,
        [
            0x50, 0xf7, 0, 0, 0x2c, 0x20, 0x60, 0x78, 0x94, 0, 0, 0, 0, 0, 0x80, 0x3f
        ]
    );
    runtime.acknowledge_reward_observers(work.sequence).unwrap();
    assert!(runtime.pending_reward_observers().is_none());
}

#[tokio::test]
async fn chest_closure_is_private_and_stop_viewing_does_not_complete_a_second_use() {
    let (_cluster, _directory, mut runtime, key, binding) =
        Box::pin(crate::game_runtime::portals::tests::output_runtime()).await;
    let chest = EntityId(0x7860_202c);
    for close_only in [true, false] {
        runtime.doors.outcome = Some(DoorOutcome {
            context: ActionContext {
                actor: binding.actor,
                account: binding.account,
                session: binding.session,
                sequence: 42,
            },
            result: Ok(DoorChange::ChestView {
                chest,
                open: false,
                quest_stamped: false,
                close_only,
            }),
        });
        runtime.poll_doors().unwrap();
        let NetworkCommand::SendOrderedBatch { key: to, messages } =
            runtime.network_output.pop_back().unwrap()
        else {
            panic!("missing private closure")
        };
        assert_eq!(to, key);
        assert_eq!(messages.len(), if close_only { 1 } else { 2 });
        assert_eq!(messages[0].0, 9);
        let close = GameEventEnvelope::decode(&messages[0].1, 4).unwrap();
        assert_eq!(close.event, GameEventType::CloseGroundContainer);
        assert_eq!(close.payload, &[0x2c, 0x20, 0x60, 0x78]);
        if !close_only {
            let done = GameEventEnvelope::decode(&messages[1].1, 4).unwrap();
            assert_eq!(done.event, GameEventType::UseDone);
            assert_eq!(done.payload, &[0; 4]);
        }
    }
}

// ACE QuestManager.HandleSolveError sends private Broadcast and inventory
// event 0xA0 with item zero, then the normal UseDone.
#[tokio::test]
async fn chest_quest_denials_use_the_ace_codes_and_message_order() {
    let (_cluster, _directory, mut runtime, key, binding) =
        Box::pin(crate::game_runtime::portals::tests::output_runtime()).await;
    let recent = "You have solved this quest too recently!";
    for (change, texts, error) in [
        (
            DoorChange::ChestQuestWait { seconds: 72000 },
            vec![recent, "You may complete this quest again in 20h."],
            0x43e_u32,
        ),
        (
            DoorChange::ChestQuestWait { seconds: 93784 },
            vec![recent, "You may complete this quest again in 1d 2h 3m 4s."],
            0x43e,
        ),
        (
            DoorChange::ChestQuestLimit,
            vec!["You have solved this quest too many times!"],
            0x43f,
        ),
    ] {
        runtime.doors.outcome = Some(DoorOutcome {
            context: ActionContext {
                actor: binding.actor,
                account: binding.account,
                session: binding.session,
                sequence: 41,
            },
            result: Ok(change),
        });
        runtime.poll_doors().unwrap();
        let NetworkCommand::SendOrderedBatch {
            key: recipient,
            messages,
        } = runtime.network_output.pop_back().unwrap()
        else {
            panic!("missing private quest denial")
        };
        assert_eq!(recipient, key);
        assert_eq!(messages.len(), texts.len() + 2);
        assert!(messages.iter().all(|(queue, _)| *queue == 9));
        for (expected, (_, message)) in texts.iter().zip(&messages) {
            let mut reader = bace_wire::Reader::new(message);
            assert_eq!(
                reader.u32(),
                Ok(bace_wire::opcode::GameMessageOpcode::ServerMessage.0)
            );
            assert_eq!(reader.string16(255).unwrap(), *expected);
            assert_eq!(reader.u32(), Ok(0));
        }
        let refusal = GameEventEnvelope::decode(&messages[texts.len()].1, 8).unwrap();
        assert_eq!(refusal.object_id, binding.actor.0);
        assert_eq!(refusal.event, GameEventType::InventoryServerSaveFailed);
        assert_eq!(
            refusal.payload,
            [0_u32.to_le_bytes(), error.to_le_bytes()].concat()
        );
        let done = GameEventEnvelope::decode(&messages[texts.len() + 1].1, 4).unwrap();
        assert_eq!(done.event, GameEventType::UseDone);
        assert_eq!(done.payload, [0; 4]);
        assert!(runtime.doors.outcome.is_none());
    }
}

#[test]
#[ignore = "requires the approved ACE-World 0.9.295 pack"]
fn chest_quest_catalog_has_the_pinned_shared_timers_and_no_quest_scripts() {
    use bace_storage_codec::{PackLookup, load_manifest};
    let path = std::path::PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let world = load_manifest(&path, Default::default())
        .unwrap()
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    let startup = crate::region_activation::startup::load_startup_world_index(&world, 1).unwrap();
    let definitions: BTreeMap<_, _> = startup
        .quests
        .iter()
        .map(|(k, v)| (bace_quests::quest_key(k).unwrap(), v))
        .collect();
    let mut cursor = None;
    let mut counts = BTreeMap::new();
    let mut shared = Vec::new();
    'scan: loop {
        let rows = world.scan(cursor, 512).unwrap();
        if rows.is_empty() {
            break;
        }
        for (key, value) in rows {
            cursor = Some(key);
            if key.namespace > 1 {
                break 'scan;
            }
            let PackLookup::Record(row) = value else {
                continue;
            };
            if key.namespace != 1 {
                continue;
            }
            let w = bace_content_tools::decode(row.bytes()).unwrap();
            if w.weenie_type != 20 {
                continue;
            }
            let Some(quest) = w.properties.strings.iter().find(|p| p.id == 33) else {
                continue;
            };
            let key = bace_quests::quest_key(&quest.value).unwrap();
            let definition = definitions[&key];
            assert_eq!(definition.maximum_solves, -1);
            assert!(
                !w.properties
                    .emotes
                    .iter()
                    .any(|e| matches!(e.category, 12 | 13))
            );
            *counts.entry(definition.minimum_delta_seconds).or_insert(0) += 1;
            if key == "KEEPSUPPLYWAIT" {
                shared.push(w.weenie_id);
            }
        }
    }
    assert_eq!(counts, BTreeMap::from([(72000, 143), (518400, 3)]));
    assert_eq!(shared, [80365, 80397]);
}
