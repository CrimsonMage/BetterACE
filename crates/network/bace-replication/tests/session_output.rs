use bace_gameplay_api::{CharacterBinding, SessionId};
use bace_replication::*;
use bace_types::{AccountId, EntityId};
use bace_wire::*;
fn binding() -> CharacterBinding {
    CharacterBinding {
        session: SessionId(1),
        account: AccountId(2),
        actor: EntityId(0x50000001),
    }
}
fn batch_limits() -> BatchLimits {
    BatchLimits {
        max_messages: 16,
        max_bytes: 8192,
        max_message_bytes: 4096,
        max_string_bytes: 128,
    }
}
fn limits() -> LoginProjectionLimits {
    LoginProjectionLimits {
        batch: batch_limits(),
        description: PlayerDescriptionLimits {
            max_table_entries: 64,
            max_string_bytes: 128,
            max_gameplay_options_bytes: 1024,
            max_message_bytes: 4096,
        },
        objects: ObjectCodecLimits {
            max_message_bytes: 4096,
            max_model_entries: 255,
            max_children: 16,
            max_restrictions: 16,
            max_motion_commands: 16,
            max_string_bytes: 128,
        },
        social: SocialCodecLimits {
            max_message_bytes: 4096,
            max_entries: 16,
            max_filters: 16,
            max_string_bytes: 128,
        },
        max_titles: 16,
        max_container_items: 16,
    }
}
fn object(id: u32) -> ObjectDescription {
    ObjectDescription {
        object_id: id,
        model: ObjectModel::default(),
        physics: PhysicsDescription {
            state: 0x400,
            options: PhysicsOptions::default(),
            sequences: PhysicsSequences {
                position: 0,
                movement: 0,
                state: 0,
                vector: 0,
                teleport: 0,
                server_control: 0,
                force_position: 0,
                visual_description: 0,
                instance: 1,
            },
        },
        game: ObjectGameData {
            name: "Synthetic".into(),
            class_id: 1,
            icon_id: 0x06000001,
            item_type: 1,
            description_flags: 0,
            options: ObjectGameOptions::default(),
        },
    }
}
#[test]
fn overloaded_jump_publishes_the_pinned_private_error_without_a_vital_update() {
    use bace_gameplay_api::locomotion::{LocomotionOutcome, LocomotionRejection};
    let binding = binding();
    let mut events = EventSequencer::new(binding, 7);
    let mut properties = Sequences::new(16).unwrap();
    let initial_vital_sequence = properties.current(SequenceKind::Vital, 4);
    let outcome = LocomotionOutcome {
        correlation: 9,
        tick: 2,
        context: bace_gameplay_api::ActionContext {
            actor: binding.actor,
            account: binding.account,
            session: binding.session,
            sequence: 3,
        },
        result: Err(LocomotionRejection::TooEncumbered),
    };
    let batch = events
        .project_locomotion_outcome(binding, &outcome, &mut properties, batch_limits())
        .unwrap();
    assert_eq!(batch.messages.len(), 1);
    assert_eq!(batch.messages[0].queue, 9);
    // Pinned ACE MotionInterp.jump_charge_is_allowed and GameEventWeenieError.
    assert_eq!(
        batch.messages[0].bytes,
        [
            0xb0, 0xf7, 0, 0, 1, 0, 0, 0x50, 7, 0, 0, 0, 0x8a, 2, 0, 0, 0x49, 0, 0, 0
        ]
    );
    assert_eq!(
        properties.current(SequenceKind::Vital, 4),
        initial_vital_sequence
    );
}

#[test]
fn npc_tell_and_popup_share_the_recipient_event_sequence() {
    let recipient = binding();
    let mut events = EventSequencer::new(recipient, 12);
    let mut small = batch_limits();
    small.max_bytes = 18;
    assert_eq!(
        events.project_npc_event(recipient, NpcPrivateEvent::Popup("hi"), small),
        Err(SessionProjectionError::Limit)
    );
    let tell = events
        .project_npc_event(
            recipient,
            NpcPrivateEvent::Tell {
                source: EntityId(0x8000_0002),
                name: "NPC",
                text: "hi",
            },
            batch_limits(),
        )
        .unwrap();
    let popup = events
        .project_npc_event(recipient, NpcPrivateEvent::Popup("hi"), batch_limits())
        .unwrap();
    // Pinned ACE GameEventTell.cs and GameEventPopupString.cs after the
    // GameEventMessage header. WriteString16L pads each string to 4 bytes.
    assert_eq!(tell.queue, 9);
    assert_eq!(
        tell.bytes,
        [
            0xb0, 0xf7, 0, 0, 1, 0, 0, 0x50, 12, 0, 0, 0, 0xbd, 2, 0, 0, 2, 0, b'h', b'i', 3, 0,
            b'N', b'P', b'C', 0, 0, 0, 2, 0, 0, 0x80, 1, 0, 0, 0x50, 3, 0, 0, 0, 0, 0, 0, 0,
        ]
    );
    assert_eq!(popup.queue, 9);
    assert_eq!(
        popup.bytes,
        [
            0xb0, 0xf7, 0, 0, 1, 0, 0, 0x50, 13, 0, 0, 0, 4, 0, 0, 0, 2, 0, b'h', b'i'
        ]
    );
    assert_eq!(events.next_sequence(), 14);
}
#[test]
fn failed_batches_preserve_event_counter_and_generation_fences() {
    let mut seq = EventSequencer::new(binding(), u32::MAX);
    let invalid = CombatEvent::KillerNotification("🦀");
    assert!(
        seq.project_combat(
            binding(),
            &[CombatEvent::CommenceAttack, invalid],
            batch_limits()
        )
        .is_err()
    );
    assert_eq!(seq.next_sequence(), u32::MAX);
    assert_eq!(
        seq.project_combat(
            CharacterBinding {
                session: SessionId(2),
                ..binding()
            },
            &[],
            batch_limits()
        ),
        Err(SessionProjectionError::WrongBinding)
    );
    assert_eq!(
        seq.project_combat(
            binding(),
            &[CombatEvent::CommenceAttack],
            BatchLimits {
                max_bytes: 15,
                ..batch_limits()
            }
        ),
        Err(SessionProjectionError::Limit)
    );
    assert_eq!(seq.next_sequence(), u32::MAX);
    let result = seq
        .project_combat(
            binding(),
            &[CombatEvent::CommenceAttack, CombatEvent::AttackDone(0)],
            batch_limits(),
        )
        .unwrap();
    assert_eq!(seq.next_sequence(), 1);
    assert_eq!(
        GameEventEnvelope::decode(&result.messages[0].bytes, 128)
            .unwrap()
            .sequence,
        u32::MAX
    );
    assert_eq!(
        GameEventEnvelope::decode(&result.messages[1].bytes, 128)
            .unwrap()
            .sequence,
        0
    );
}
#[test]
fn login_is_all_or_nothing_and_advances_only_real_event_envelopes() {
    let mut seq = EventSequencer::new(binding(), 42);
    let self_object = object(binding().actor.0);
    let bag = object(0x80000001);
    let equipped = object(0x80000002);
    let description = PlayerDescription::default();
    let titles = CharacterTitle {
        current: 0,
        titles: vec![],
    };
    let friends = FriendsUpdate {
        kind: FriendsUpdateKind::Full,
        friends: vec![],
    };
    let possessions = [
        LoginPossession::Create(&bag),
        LoginPossession::Contents {
            container_id: bag.object_id,
            items: &[],
        },
        LoginPossession::Create(&equipped),
    ];
    let projection = || LoginProjection {
        description: &description,
        titles: &titles,
        friends: &friends,
        self_object: &self_object,
        possessions: &possessions,
    };
    assert!(
        seq.project_login(
            binding(),
            projection(),
            LoginProjectionLimits {
                batch: BatchLimits {
                    max_bytes: 20,
                    ..batch_limits()
                },
                ..limits()
            }
        )
        .is_err()
    );
    assert_eq!(seq.next_sequence(), 42);
    let batch = seq
        .project_login(binding(), projection(), limits())
        .unwrap();
    assert_eq!(seq.next_sequence(), 46);
    assert_eq!(
        batch.messages.iter().map(|m| m.queue).collect::<Vec<_>>(),
        [9, 9, 9, 10, 10, 10, 9, 10]
    );
    assert_eq!(
        batch
            .messages
            .iter()
            .map(|m| u32::from_le_bytes(m.bytes[..4].try_into().unwrap()))
            .collect::<Vec<_>>(),
        [
            0xf7b0, 0xf7b0, 0xf7b0, 0xf746, 0xf745, 0xf745, 0xf7b0, 0xf745
        ]
    );
}

#[test]
fn allegiance_update_and_done_share_one_atomic_ui_batch() {
    use bace_gameplay_api::social::{AllegianceProfileSnapshot, SocialEvent};
    let binding = CharacterBinding {
        actor: EntityId(99),
        ..binding()
    };
    let mut events = EventSequencer::new(binding, 6);
    let mut update = SocialEvent::Allegiance {
        recipient: binding.actor,
        info_response: false,
        profile: AllegianceProfileSnapshot {
            subject: binding.actor,
            rank: 0,
            total_members: 0,
            total_vassals: 0,
            chat_room: 0,
            name: String::new(),
            sanctuary: None,
            monarch: None,
            records: vec![],
        },
    };
    let limited = BatchLimits {
        max_messages: 1,
        ..batch_limits()
    };
    assert!(
        events
            .project_group_event(binding, &update, limited)
            .is_err()
    );
    assert_eq!(events.next_sequence(), 6);
    let batch = events
        .project_group_event(binding, &update, batch_limits())
        .unwrap();
    assert_eq!(batch.messages.len(), 2);
    assert!(batch.messages.iter().all(|m| m.queue == 9));
    assert_eq!(
        &batch.messages[0].bytes[..16],
        &[0xb0, 0xf7, 0, 0, 99, 0, 0, 0, 6, 0, 0, 0, 0x20, 0, 0, 0]
    );
    // Pinned ACE C# output, bace-wire/tests/fixtures/groups.csv, allegiancedone.
    assert_eq!(
        batch.messages[1].bytes,
        [
            0xb0, 0xf7, 0, 0, 99, 0, 0, 0, 7, 0, 0, 0, 0xc8, 1, 0, 0, 0, 0, 0, 0
        ]
    );
    assert_eq!(events.next_sequence(), 8);
    if let SocialEvent::Allegiance { info_response, .. } = &mut update {
        *info_response = true;
    }
    let info = events
        .project_group_event(binding, &update, limited)
        .unwrap();
    assert_eq!(info.messages.len(), 1);
    assert_eq!(events.next_sequence(), 9);
}

#[test]
fn ace_send_self_places_contracts_after_equipment_and_rolls_back_on_budget_failure() {
    let mut seq = EventSequencer::new(binding(), 1);
    let self_object = object(binding().actor.0);
    let equipped = object(0x80000002);
    let description = PlayerDescription::default();
    let titles = CharacterTitle {
        current: 0,
        titles: vec![],
    };
    let friends = FriendsUpdate {
        kind: FriendsUpdateKind::Full,
        friends: vec![],
    };
    let rows = [ContractTracker {
        version: 0,
        id: 185,
        stage: 2,
        time_when_done: 0.,
        time_when_repeats: 0.,
    }];
    let possessions = [
        LoginPossession::Create(&equipped),
        LoginPossession::ContractTable(&rows),
    ];
    let projection = || LoginProjection {
        description: &description,
        titles: &titles,
        friends: &friends,
        self_object: &self_object,
        possessions: &possessions,
    };
    let mut short = limits();
    short.batch.max_messages = 6;
    assert!(seq.project_login(binding(), projection(), short).is_err());
    assert_eq!(seq.next_sequence(), 1);
    let batch = seq
        .project_login(binding(), projection(), limits())
        .unwrap();
    assert_eq!(batch.messages.len(), 7);
    assert_eq!(batch.messages[5].queue, 10);
    let packet = &batch.messages[6];
    assert_eq!(packet.queue, 9);
    let event = GameEventEnvelope::decode(&packet.bytes, 128).unwrap();
    assert_eq!((event.sequence, event.event.0), (4, 0x314));
    assert_eq!(&event.payload[..8], &[1, 0, 32, 0, 185, 0, 0, 0]);
    assert_eq!(seq.next_sequence(), 5);
}
