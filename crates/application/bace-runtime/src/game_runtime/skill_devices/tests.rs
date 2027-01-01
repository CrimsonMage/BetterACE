use super::*;
use bace_content::{Property, WeenieV1};
fn item(kind: u32) -> WeenieV1 {
    WeenieV1 {
        schema_version: 1,
        weenie_id: 1,
        class_name: "skill_device".into(),
        weenie_type: kind,
        last_modified: None,
        properties: Default::default(),
    }
}
#[test]
fn preparation_selects_only_source_device_types_and_preserves_four_requirements() {
    let mut w = item(62);
    w.properties.ints = vec![
        Property { id: 185, value: 2 },
        Property { id: 186, value: 18 },
    ];
    assert_eq!(
        preparation::device(&w).unwrap(),
        Some(PreparedSkillDevice::Lower(18))
    );
    w.weenie_type = 1;
    assert_eq!(preparation::device(&w).unwrap(), None);
    for (kind, skill, difficulty, raw) in [
        (158, 159, 160, 1),
        (270, 271, 272, 4),
        (273, 274, 275, 8),
        (276, 277, 278, 12),
    ] {
        w.properties.ints.extend([
            Property { id: kind, value: 8 },
            Property {
                id: skill,
                value: raw,
            },
            Property {
                id: difficulty,
                value: 3,
            },
        ]);
    }
    let requirements = preparation::requirements(&w).unwrap();
    for (r, id) in requirements.into_iter().zip([1, 4, 8, 12]) {
        assert_eq!(
            r,
            Some(bace_character::SkillWieldRequirement::Training {
                skill: id,
                advancement: bace_gameplay_api::SkillAdvancement::Specialized
            })
        );
    }
}
#[test]
fn stale_capture_error_is_owned_and_unrelated_capture_is_retained() {
    let mut devices = SkillDeviceRuntime::new();
    let key = SessionKey {
        id: 1,
        generation: 1,
    };
    let context = ActionContext {
        actor: EntityId(1),
        account: bace_types::AccountId(1),
        session: bace_gameplay_api::SessionId(1),
        sequence: 1,
    };
    devices.pending = Some(Pending {
        key,
        context,
        item: EntityId(2),
        identity: SkillOperationId::new([1; 16]).unwrap(),
        phase: Phase::Capturing(3),
        quote: None,
        ticket: None,
        proposal_seen: false,
        request_retry: None,
        use_action: true,
    });
    let error = |correlation| PlayerSnapshotOutcome {
        correlation,
        result: Err(bace_simulation::CharacterRegistrationError::DurabilityPending),
    };
    assert!(devices.accept_capture(error(4), 0).is_err());
    assert!(matches!(
        devices.pending.as_ref().unwrap().phase,
        Phase::Capturing(3)
    ));
    assert!(devices.accept_capture(error(3), 0).is_ok());
    assert!(matches!(
        devices.pending.as_ref().unwrap().phase,
        Phase::Capture
    ));
}

#[test]
fn authoritative_confirmation_must_match_prepared_device_and_action() {
    let mut runtime = SkillDeviceRuntime::new();
    let context = ActionContext {
        actor: EntityId(1),
        account: bace_types::AccountId(1),
        session: bace_gameplay_api::SessionId(1),
        sequence: 9,
    };
    let quote = Quote {
        quote: bace_simulation::SkillDeviceConfirmation {
            token: 0,
            actor: context.actor,
            item: EntityId(2),
            expires: 0,
            device: PreparedSkillDevice::Lower(18),
        },
        prompt: "source".into(),
        name: "Gem".into(),
        activation_talk: None,
    };
    runtime.pending = Some(Pending {
        key: SessionKey {
            id: 1,
            generation: 1,
        },
        context,
        item: EntityId(2),
        identity: SkillOperationId::new([1; 16]).unwrap(),
        phase: Phase::Submitted,
        quote: Some(quote.clone()),
        ticket: None,
        proposal_seen: false,
        request_retry: None,
        use_action: true,
    });
    let mut actual = quote.quote;
    actual.token = 1;
    actual.expires = 1800;
    let outcome = |q| SkillDeviceOutcome {
        context: Some(context),
        result: Ok(SkillDeviceResult::Confirmation(q)),
    };
    assert!(
        runtime
            .accept(outcome(bace_simulation::SkillDeviceConfirmation {
                device: PreparedSkillDevice::Specialize(18),
                ..actual
            }))
            .is_err()
    );
    assert!(matches!(
        runtime.pending.as_ref().unwrap().phase,
        Phase::Submitted
    ));
    assert!(runtime.accept(outcome(actual)).is_ok());
    assert!(matches!(
        runtime.pending.as_ref().unwrap().phase,
        Phase::Prompt(_)
    ));
    assert!(runtime.accept(outcome(actual)).is_err());
}

#[test]
fn authored_activation_effects_are_not_silently_ignored() {
    let mut w = item(62);
    w.properties.ints = vec![
        Property { id: 185, value: 1 },
        Property { id: 186, value: 18 },
    ];
    assert!(preparation::device(&w).is_ok());
    w.properties.ints.push(Property { id: 369, value: 50 });
    assert!(preparation::device(&w).is_ok());
    assert_eq!(
        crate::player_assets::prepare_item_activation_requirements(&w)
            .unwrap()
            .level,
        Some(50)
    );
    w.properties.ints.pop();
    for property in [
        Property {
            id: 83,
            value: 0x1002,
        },
        Property { id: 119, value: 0 },
    ] {
        w.properties.ints.push(property);
        assert!(preparation::device(&w).is_err());
        w.properties.ints.pop();
    }
    w.properties.ints.push(Property { id: 280, value: 7 });
    assert!(
        preparation::device(&w).is_err(),
        "group needs authored duration"
    );
    w.properties.floats.push(Property {
        id: 167,
        value: 30.0,
    });
    assert!(preparation::device(&w).is_ok());
    assert_eq!(preparation::cooldown_seconds(&w).unwrap(), Some(30.0));
    w.properties.floats[0].value = 86_401.0;
    assert!(preparation::device(&w).is_err());
}

#[test]
fn ace_use_then_talk_response_is_prepared_and_ordered_before_use_done() {
    // Pinned ACE WorldObject_Use.OnActivate: ActOnUse, OnTalk, then the
    // caller's UseDone. ActivationResponse.Use|Talk is 0x2|0x10; string 17
    // is ActivationTalk and Broadcast chat type is zero.
    let mut w = item(62);
    w.properties.ints = vec![
        Property { id: 185, value: 1 },
        Property { id: 186, value: 18 },
        Property {
            id: 83,
            value: 0x12,
        },
    ];
    assert!(
        preparation::device(&w).is_err(),
        "missing talk must hold Use"
    );
    w.properties.strings.push(Property {
        id: 17,
        value: "The gem hums.".into(),
    });
    assert_eq!(
        preparation::device(&w).unwrap(),
        Some(PreparedSkillDevice::Specialize(18))
    );
    let talk = activation_response::talk(&w, 4096).unwrap();
    assert_eq!(talk.as_deref(), Some("The gem hums."));
    let quote = Quote {
        quote: bace_simulation::SkillDeviceConfirmation {
            token: 1,
            actor: EntityId(1),
            item: EntityId(2),
            expires: 1800,
            device: PreparedSkillDevice::Specialize(18),
        },
        prompt: "Specialize?".into(),
        name: "Gem".into(),
        activation_talk: talk,
    };
    let mut steps = output::prompt_steps(&quote).unwrap();
    steps.push(bace_replication::InventoryProjection::Simple(
        bace_wire::SimpleGameEvent::UseDone(0),
    ));
    let binding = bace_gameplay_api::CharacterBinding {
        actor: EntityId(1),
        account: bace_types::AccountId(1),
        session: bace_gameplay_api::SessionId(1),
    };
    let batch = bace_replication::EventSequencer::new(binding, 1)
        .project_inventory(
            binding,
            &steps,
            &mut BTreeMap::new(),
            output::objects(4096),
            output::limits(4096),
        )
        .unwrap();
    assert_eq!(batch.messages.len(), 3);
    let opcode =
        |index: usize| u32::from_le_bytes(batch.messages[index].bytes[..4].try_into().unwrap());
    assert_eq!(opcode(0), bace_wire::opcode::GameMessageOpcode::GameEvent.0);
    assert_eq!(
        opcode(1),
        bace_wire::opcode::GameMessageOpcode::ServerMessage.0
    );
    assert_eq!(opcode(2), bace_wire::opcode::GameMessageOpcode::GameEvent.0);
    let text = b"The gem hums.";
    assert!(
        batch.messages[1]
            .bytes
            .windows(text.len())
            .any(|bytes| bytes == text)
    );
    w.properties.ints[2].value = 0x1002;
    assert!(
        preparation::device(&w).is_err(),
        "spell side effect stays held"
    );
}

#[test]
fn inactive_source_skips_all_response_preparation_and_only_projects_use_done() {
    let mut w = item(62);
    w.properties.ints = vec![
        Property { id: 119, value: 0 },
        Property {
            id: 83,
            value: 0x1002,
        },
    ];
    assert!(activation_response::inactive(&w));
    // Even an otherwise unsupported spell response is never executed when
    // Active is false; the generic OnActivate returns before checking it.
    assert!(preparation::device(&w).is_err());
    let binding = bace_gameplay_api::CharacterBinding {
        actor: EntityId(1),
        account: bace_types::AccountId(1),
        session: bace_gameplay_api::SessionId(1),
    };
    let batch = bace_replication::EventSequencer::new(binding, 1)
        .project_inventory(
            binding,
            &[bace_replication::InventoryProjection::Simple(
                bace_wire::SimpleGameEvent::UseDone(0),
            )],
            &mut BTreeMap::new(),
            output::objects(4096),
            output::limits(4096),
        )
        .unwrap();
    assert_eq!(batch.messages.len(), 1);
    let envelope = bace_wire::GameEventEnvelope::decode(&batch.messages[0].bytes, 4096).unwrap();
    assert_eq!(envelope.event, bace_wire::opcode::GameEventType::UseDone);
}

#[test]
fn absent_negative_and_unrecognized_device_properties_cannot_start_a_free_purchase() {
    let mut w = item(67);
    w.properties.ints.push(Property { id: 215, value: 17 });
    assert!(preparation::device(&w).is_err());
    w.properties.int64s.push(Property { id: 3, value: -1 });
    assert!(preparation::device(&w).is_err());
    w.properties.int64s[0].value = 4_000_000_000;
    assert_eq!(
        preparation::device(&w).unwrap(),
        Some(PreparedSkillDevice::Stat {
            kind: 17,
            experience_cost: 4_000_000_000
        })
    );
    w.properties.ints[0].value = 41;
    assert_eq!(preparation::device(&w).unwrap(), None);
}

#[test]
#[ignore = "requires pinned v0.9.295 complete BACE_WORLD_MANIFEST"]
fn complete_augmentation_device_and_luminance_purchase_tables() {
    use bace_storage_codec::{PackKey, PackLookup};
    let path = std::path::PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let generation = bace_storage_codec::load_manifest(&path, Default::default())
        .unwrap()
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    let mut cursor = Some(PackKey {
        namespace: 0,
        id: u64::MAX,
    });
    let mut gems = BTreeMap::new();
    let mut auras = BTreeMap::new();
    'scan: loop {
        let batch = generation.scan(cursor, 256).unwrap();
        if batch.is_empty() {
            break;
        }
        for (key, lookup) in batch {
            cursor = Some(key);
            if key.namespace > 1 {
                break 'scan;
            }
            let PackLookup::Record(record) = lookup else {
                continue;
            };
            let w = bace_content_tools::decode(record.bytes()).unwrap();
            if w.weenie_type == 67 {
                let kind = w
                    .properties
                    .ints
                    .iter()
                    .find(|p| p.id == 215)
                    .unwrap()
                    .value;
                let device = preparation::device(&w).unwrap().unwrap();
                let cost = match device {
                    PreparedSkillDevice::Augment {
                        experience_cost, ..
                    }
                    | PreparedSkillDevice::Stat {
                        experience_cost, ..
                    } => experience_cost,
                    _ => panic!("unexpected device"),
                };
                assert!(gems.insert(kind, cost).is_none());
            }
            for a in w.properties.emotes.iter().flat_map(|e| &e.actions) {
                if let (54, Some(id @ (333..=345 | 365))) = (a.r#type, a.stat) {
                    assert_eq!(a.amount, Some(1));
                    *auras.entry(id).or_insert(0) += 1;
                }
            }
        }
    }
    assert_eq!(gems.len(), 41);
    for id in (1..=40).chain([42]) {
        let expected = match id {
            1..=6 => 500_000_000,
            12 | 15 | 17 | 33 | 34 | 40 => 4_000_000_000,
            14 | 19 | 22..=32 | 35..=39 | 42 => 2_000_000_000,
            _ => 1_000_000_000,
        };
        assert_eq!(gems[&id], expected, "AugmentationType {id}");
    }
    assert_eq!(
        auras,
        BTreeMap::from([
            (333, 15),
            (334, 15),
            (335, 10),
            (336, 10),
            (338, 5),
            (339, 5),
            (340, 5),
            (342, 5),
            (343, 5),
            (344, 10),
            (365, 10)
        ])
    );
}
