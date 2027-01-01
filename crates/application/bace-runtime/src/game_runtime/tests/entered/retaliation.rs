use super::*;
use bace_wire::{
    GameActionEnvelope, GameEventEnvelope, Reader, WirePosition,
    opcode::{GameActionType, GameEventType, GameMessageOpcode},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    Retaliation,
    Corpse,
    ScriptedCorpse,
    InvalidCorpse,
    ContendedPlacement,
    LootAndLogout,
    AttunedLoot,
    LootStack,
    SplitStack,
    LootAndResumeCombat,
}

#[tokio::test]
#[ignore = "requires SQLite, approved DATs, and accepted full native pack"]
async fn academy_sparring_golem_retaliates_to_authenticated_melee() {
    spar_with_academy_golem(Case::Retaliation).await;
}

#[tokio::test]
#[ignore = "requires SQLite, approved DATs, and accepted full native pack"]
async fn academy_sparring_golem_death_replaces_actor_with_durable_corpse() {
    spar_with_academy_golem(Case::Corpse).await;
}

#[tokio::test]
#[ignore = "requires SQLite, approved DATs, and accepted full native pack"]
async fn scripted_golem_releases_its_definition_after_the_death_message() {
    spar_with_academy_golem(Case::ScriptedCorpse).await;
}

#[tokio::test]
#[ignore = "requires SQLite, approved DATs, and accepted full native pack"]
async fn academy_sparring_golem_death_bad_corpse_keeps_movement_and_logout_open() {
    spar_with_academy_golem(Case::InvalidCorpse).await;
}

#[tokio::test]
#[ignore = "requires SQLite, approved DATs, and accepted full native pack"]
async fn academy_sparring_golem_death_retries_a_contended_placement() {
    spar_with_academy_golem(Case::ContendedPlacement).await;
}

#[tokio::test]
#[ignore = "requires SQLite, approved DATs, and accepted full native pack"]
async fn looting_academy_golem_preserves_durable_logoff() {
    spar_with_academy_golem(Case::LootAndLogout).await;
}

#[tokio::test]
#[ignore = "requires SQLite, approved DATs, and accepted full native pack"]
async fn looting_academy_golem_and_resuming_combat_preserves_durable_logoff() {
    spar_with_academy_golem(Case::LootAndResumeCombat).await;
}

#[tokio::test]
#[ignore = "requires SQLite, approved DATs, and accepted full native pack"]
async fn corpse_stack_move_and_following_splits_conserve_units_through_login() {
    spar_with_academy_golem(Case::LootStack).await;
}

#[tokio::test]
#[ignore = "requires SQLite, approved DATs, and accepted full native pack"]
async fn corpse_stack_split_requires_an_open_view_and_leaves_a_durable_remainder() {
    spar_with_academy_golem(Case::SplitStack).await;
}

// ACE 47edade3 Player_Inventory.cs:868–870,1389–1391,2522–2525. Corpse to player
// is inbound. The same item cannot subsequently leave the player's custody.
#[tokio::test]
#[ignore = "requires SQLite, approved DATs, and accepted full native pack"]
async fn attuned_only_corpse_loot_stays_with_the_looter_after_a_refused_drop() {
    spar_with_academy_golem(Case::AttunedLoot).await;
}

fn override_template(
    id: u64,
    edit: impl FnOnce(&mut bace_content::WeenieV1),
) -> bace_storage_codec::PackRecord {
    let path = PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let manifest = bace_storage_codec::load_manifest(&path, Default::default()).unwrap();
    let generation = manifest
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    let key = bace_storage_codec::PackKey { namespace: 1, id };
    let bace_storage_codec::PackLookup::Record(record) = generation.lookup(key).unwrap() else {
        panic!("authored weenie {id}");
    };
    let mut template: bace_content::WeenieV1 = bace_content_tools::decode(record.bytes()).unwrap();
    edit(&mut template);
    bace_storage_codec::PackRecord {
        key,
        schema: 1,
        value: Some(bace_content_tools::compile_template(&template).unwrap()),
    }
}

async fn spar_with_academy_golem(case: Case) {
    const GOLEM_NAME: &str = "Sparring Golem";
    const CELL: u32 = 0x8602_026c;
    const Y: f32 = -11.2541;
    let yaw = std::f32::consts::FRAC_PI_4;
    let finish_kill = case != Case::Retaliation;
    let bad_corpse = case == Case::InvalidCorpse;
    let mut records = Vec::new();
    if finish_kill {
        // Retain the authored encounter and its loot, but make one positive
        // strike lethal in this private pack and exercise the native death path.
        records.push(override_template(12698, |golem| {
            let health = golem
                .properties
                .secondary_attributes
                .iter_mut()
                .find(|property| property.id == 1)
                .unwrap();
            health.value.init_level = 1;
            health.value.current_level = 1;
            if case == Case::ScriptedCorpse {
                golem.properties.emotes = vec![bace_content::Emote {
                    category: 3,
                    probability: 1.,
                    actions: vec![bace_content::EmoteAction {
                        r#type: 8,
                        message: Some("Farewell trainee".into()),
                        delay: 0.25,
                        ..Default::default()
                    }],
                    ..Default::default()
                }];
            }
            if matches!(case, Case::AttunedLoot | Case::LootStack | Case::SplitStack) {
                let loot = golem
                    .properties
                    .create_list
                    .iter_mut()
                    .find(|entry| entry.weenie_class_id == 12709)
                    .unwrap();
                if case == Case::AttunedLoot {
                    // The private golem drops an Attuned-only Raider Lightning Arrow stack.
                    loot.weenie_class_id = 38849;
                    loot.stack_size = 10;
                } else {
                    loot.weenie_class_id = inventory::stack_overlap::ARROW;
                    loot.stack_size = 10;
                }
            }
        }));
    }
    if bad_corpse {
        records.push(override_template(21, |corpse| {
            assert_eq!(corpse.class_name, "corpse");
            crate::game_inventory::set(&mut corpse.properties.ints, 6, -2);
        }));
    }
    records.sort_by_key(|record| record.key);
    let mut fixture = Box::pin(fixture_seeded(
        records,
        0,
        false,
        false,
        false,
        None,
        Some(EntrySeed {
            strength: finish_kill.then_some(200),
            position: bace_content::Position {
                obj_cell_id: CELL,
                position_x: if case == Case::LootAndLogout {
                    70.95
                } else {
                    71.2
                },
                position_y: Y,
                position_z: 0.005,
                rotation_w: yaw.cos(),
                rotation_x: 0.0,
                rotation_y: 0.0,
                rotation_z: yaw.sin(),
            },
        }),
    ))
    .await;
    let actor = fixture.binding.actor.0;
    let start = fixture.client.messages.len();
    let reply = |client: &client::Client, kind: GameEventType| {
        client.messages.iter().enumerate().find_map(|(index, msg)| {
            let event = GameEventEnvelope::decode(&msg.bytes, 4096).ok()?;
            (event.object_id == actor
                && event.event == kind
                && Reader::new(event.payload).string16(96).as_deref() == Ok(GOLEM_NAME))
            .then_some(index)
        })
    };
    let provoke = |client: &client::Client| {
        [
            GameEventType::AttackerNotification,
            GameEventType::EvasionAttackerNotification,
        ]
        .into_iter()
        .filter_map(|kind| reply(client, kind))
        .min()
    };
    let retaliate = |client: &client::Client| reply(client, GameEventType::DefenderNotification);
    let send = |fixture: &mut EnteredFixture, sequence, action, payload: &[u8]| {
        let bytes = GameActionEnvelope {
            sequence,
            action,
            payload,
        }
        .encode(64)
        .unwrap();
        fixture
            .client
            .send_message_on_queue(&fixture.runtime, fixture.key, 3, &bytes);
    };

    send(&mut fixture, 1, GameActionType::LoginComplete, &[]);
    // Source link 0x7860206b supplies the position; the generated creature's
    // live object GUID comes from the authenticated client's CreateObject.
    let find_golem = |runtime: &GameRuntime, client: &client::Client| {
        client.messages.iter().find_map(|message| {
            if !message
                .bytes
                .starts_with(&GameMessageOpcode::ObjectCreate.0.to_le_bytes())
            {
                return None;
            }
            let id = EntityId(u32::from_le_bytes(
                message.bytes.get(4..8)?.try_into().ok()?,
            ));
            let is_golem =
                runtime.visibility.service.registered_object_name(id) == Some(GOLEM_NAME);
            (is_golem
                && message.bytes.windows(32).any(|part| {
                    part.starts_with(&CELL.to_le_bytes())
                        && WirePosition::decode(&mut Reader::new(part)).is_ok_and(|pos| {
                            (pos.origin[0] - 69.9163).abs() < 0.05
                                && (pos.origin[1] - Y).abs() < 0.05
                        })
                }))
            .then_some(id.0)
        })
    };
    tokio::time::timeout(
        Duration::from_secs(25),
        poll_until(
            &mut fixture.runtime,
            &mut fixture.client,
            |runtime, client| {
                find_golem(runtime, client).is_some()
                    && client.messages[start..].iter().any(|message| {
                        message
                            .bytes
                            .starts_with(&GameMessageOpcode::SetState.0.to_le_bytes())
                            && message.bytes.get(4..8) == Some(&actor.to_le_bytes())
                            && message.bytes.get(8..12).is_some_and(|bytes| {
                                u32::from_le_bytes(bytes.try_into().unwrap()) & 0x4010 == 0
                            })
                    })
            },
        ),
    )
    .await
    .expect("Academy Golem and entered player must be visible");
    let golem = find_golem(&fixture.runtime, &fixture.client).unwrap();
    if case == Case::ScriptedCorpse {
        assert!(fixture.runtime.npc.retains_script(EntityId(golem)));
    }
    let golem_appearance = fixture
        .runtime
        .visibility
        .service
        .registered_object_description(EntityId(golem))
        .unwrap();
    assert!(
        retaliate(&fixture.client).is_none(),
        "golem waits for a provocation"
    );
    send(
        &mut fixture,
        2,
        GameActionType::ChangeCombatMode,
        &2u32.to_le_bytes(),
    );
    let attack_start = fixture.client.messages.len();
    let mut payload = Vec::new();
    let power = if finish_kill { 1.0_f32 } else { 0.5_f32 };
    for word in [golem, 2, power.to_bits()] {
        payload.extend(word.to_le_bytes());
    }
    send(
        &mut fixture,
        3,
        GameActionType::TargetedMeleeAttack,
        &payload,
    );
    if !finish_kill {
        let action = tokio::time::timeout(
            Duration::from_secs(20),
            poll_until(&mut fixture.runtime, &mut fixture.client, |_, client| {
                provoke(client).is_some() && retaliate(client).is_some()
            }),
        )
        .await;
        if action.is_err() {
            let events: Vec<_> = fixture.client.messages[attack_start..]
                .iter()
                .filter_map(|message| {
                    let event = GameEventEnvelope::decode(&message.bytes, 4096).ok()?;
                    let body = event.payload.get(..event.payload.len().min(24)).unwrap();
                    Some((event.event.0, body))
                })
                .collect();
            panic!(
                "player impact {:?}, golem impact {:?}, events {events:x?}",
                provoke(&fixture.client),
                retaliate(&fixture.client),
            );
        }
        let retaliation = retaliate(&fixture.client).unwrap();
        assert!(provoke(&fixture.client).unwrap() < retaliation);
        let event =
            GameEventEnvelope::decode(&fixture.client.messages[retaliation].bytes, 4096).unwrap();
        let mut body = Reader::new(event.payload);
        assert_eq!(body.string16(96).unwrap(), GOLEM_NAME);
        assert_eq!(body.u32().unwrap(), 4, "authored Bludgeon type");
        assert_eq!(body.f64().unwrap(), 0.0);
        assert_eq!(
            body.u32().unwrap(),
            0,
            "GDLE clamps the low-stat hit to zero"
        );
    }
    if finish_kill {
        let corpse_id = |runtime: &GameRuntime, client: &client::Client| {
            client.messages[attack_start..].iter().find_map(|message| {
                if !message
                    .bytes
                    .starts_with(&GameMessageOpcode::ObjectCreate.0.to_le_bytes())
                {
                    return None;
                }
                let id = EntityId(u32::from_le_bytes(
                    message.bytes.get(4..8)?.try_into().ok()?,
                ));
                runtime
                    .visibility
                    .service
                    .registered_object_name(id)
                    .is_some_and(|name| name.starts_with("Corpse"))
                    .then_some(id)
            })
        };
        if case == Case::ContendedPlacement {
            let blocker = sqlx::SqlitePool::connect(&fixture._cluster.url())
                .await
                .unwrap();
            tokio::time::timeout(
                Duration::from_secs(25),
                poll_until(&mut fixture.runtime, &mut fixture.client, |runtime, _| {
                    runtime.pve_deaths.save_waiting(false)
                }),
            )
            .await
            .expect("lethal attack must prepare its placement before locking SQLite");
            assert_eq!(
                fixture.runtime.pve_deaths.allocated_death_ids(),
                Some(2),
                "the authored corpse and Academy Token use the only allocated identities"
            );
            let lock = blocker.begin_with("BEGIN IMMEDIATE").await.unwrap();
            tokio::time::timeout(
                Duration::from_secs(12),
                poll_until(&mut fixture.runtime, &mut fixture.client, |runtime, _| {
                    runtime.pve_deaths.save_waiting(true)
                }),
            )
            .await
            .expect("SQLite BUSY must retain the placement for automatic retry");
            assert!(corpse_id(&fixture.runtime, &fixture.client).is_none());
            lock.rollback().await.unwrap();
            blocker.close().await;
        }
        let finished = tokio::time::timeout(
            Duration::from_secs(35),
            poll_until(
                &mut fixture.runtime,
                &mut fixture.client,
                |runtime, client| {
                    let notices = client.messages[attack_start..]
                        .iter()
                        .filter(|message| {
                            GameEventEnvelope::decode(&message.bytes, 4096).is_ok_and(|event| {
                                event.object_id == actor
                                    && event.event == GameEventType::KillerNotification
                                    && Reader::new(event.payload)
                                        .string16(256)
                                        .is_ok_and(|text| text.contains(GOLEM_NAME))
                            })
                        })
                        .count();
                    assert!(
                        notices <= 1,
                        "accepted kill generates exactly one server notice"
                    );
                    if bad_corpse {
                        return notices == 1
                            && runtime.pve_death_failure().is_some_and(|reason| {
                                reason.contains("negative generator item value")
                            });
                    }
                    assert_eq!(runtime.pve_death_failure(), None);
                    notices == 1
                        && corpse_id(runtime, client).is_some()
                        && client.messages.iter().any(|message| {
                            message
                                .bytes
                                .starts_with(&GameMessageOpcode::ObjectDelete.0.to_le_bytes())
                                && message.bytes.get(4..8) == Some(&golem.to_le_bytes())
                        })
                },
            ),
        )
        .await;
        if finished.is_err() {
            let mut counts = BTreeMap::new();
            let mut damage = Vec::new();
            for message in &fixture.client.messages[attack_start..] {
                let Ok(event) = GameEventEnvelope::decode(&message.bytes, 4096) else {
                    continue;
                };
                *counts.entry(event.event.0).or_insert(0) += 1;
                if event.event == GameEventType::AttackerNotification {
                    let mut data = Reader::new(event.payload);
                    let _ = (data.string16(96), data.u32(), data.f64());
                    damage.push(data.u32());
                }
            }
            panic!(
                "death packets {counts:x?}, attacker damage {damage:?}, corpse {:?}, death failure {:?}",
                corpse_id(&fixture.runtime, &fixture.client),
                fixture.runtime.pve_death_failure()
            );
        }
        if bad_corpse {
            assert!(corpse_id(&fixture.runtime, &fixture.client).is_none());
            send(
                &mut fixture,
                4,
                GameActionType::ChangeCombatMode,
                &1u32.to_le_bytes(),
            );
            let before = fixture.client.messages.len();
            let replica = fixture
                .runtime
                .players
                .replication(EntityId(actor))
                .unwrap();
            use bace_replication::SequenceKind as K;
            let mut movement = bace_wire::Writer::new();
            movement.u32(4);
            movement.u32(0x4500_0005);
            WirePosition {
                cell: CELL,
                origin: [71.2, Y, 0.005],
                rotation: [yaw.cos(), 0.0, 0.0, yaw.sin()],
            }
            .write(&mut movement);
            for stamp in [
                K::ObjectInstance,
                K::ObjectServerControl,
                K::ObjectTeleport,
                K::ObjectForcePosition,
            ] {
                movement.u16(replica.properties.current(stamp, 0));
            }
            movement.bytes(&[1, 0, 0, 0]);
            send(
                &mut fixture,
                5,
                GameActionType::MoveToState,
                &movement.into_bytes(),
            );
            tokio::time::timeout(Duration::from_secs(10), async {
                loop {
                    let now = fixture.runtime.clock.monotonic.elapsed();
                    fixture
                        .runtime
                        .poll(now)
                        .expect("held corpse leaves the runtime healthy");
                    fixture.client.drain(&fixture.runtime);
                    if fixture.client.messages[before..].iter().any(|message| {
                        bace_wire::PositionUpdate::decode(&message.bytes).is_ok_and(|update| {
                            update.object_id == actor
                                && (update.pack.position.origin[0] - 71.2).abs() > 0.12
                        })
                    }) {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(2)).await;
                }
            })
            .await
            .expect("a held loot proposal must not freeze accepted movement");
            fixture.client.send_message(
                &fixture.runtime,
                fixture.key,
                &GameMessageOpcode::CharacterLogOff.0.to_le_bytes(),
            );
            let key = fixture.key;
            poll_until(&mut fixture.runtime, &mut fixture.client, |runtime, _| {
                runtime
                    .sessions
                    .get(&key)
                    .is_none_or(|session| session.loading.is_none())
            })
            .await;
            let lease = fixture
                .runtime
                .bootstrap
                .store
                .character_lease(actor)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(lease.state, bace_persistence::OwnershipState::Offline);
            assert!(fixture.runtime.pve_death_failure().is_some());
            return;
        }
        let corpse = corpse_id(&fixture.runtime, &fixture.client).unwrap();
        if case == Case::ScriptedCorpse {
            assert!(!fixture.runtime.npc.retains_script(EntityId(golem)));
            let line = b"Farewell trainee";
            assert_eq!(
                fixture.client.messages[attack_start..]
                    .iter()
                    .filter(|msg| msg.bytes.windows(line.len()).any(|part| part == line))
                    .count(),
                1
            );
        }
        let appearance = fixture
            .runtime
            .visibility
            .service
            .registered_object_description(corpse)
            .unwrap();
        assert_eq!(appearance.game.name, "Corpse of Sparring Golem");
        assert_eq!(appearance.model, golem_appearance.model);
        assert_eq!(
            appearance.physics.options.setup,
            golem_appearance.physics.options.setup
        );
        assert_eq!(
            appearance.physics.options.motion_table,
            golem_appearance.physics.options.motion_table
        );
        let wire_create = fixture.client.messages[attack_start..]
            .iter()
            .find(|message| {
                message
                    .bytes
                    .starts_with(&GameMessageOpcode::ObjectCreate.0.to_le_bytes())
                    && message.bytes.get(4..8) == Some(&corpse.0.to_le_bytes())
            })
            .unwrap();
        assert_eq!(
            comparison::mixed::created_name(&wire_create.bytes).as_deref(),
            Some("Corpse of Sparring Golem"),
            "the UDP load driver must recognize the live corpse creation"
        );
        let model = golem_appearance.model.encode(765).unwrap();
        let mut fields = Reader::new(&wire_create.bytes[8..]);
        assert_eq!(fields.take(model.len()).unwrap(), model);
        assert_ne!(fields.u32().unwrap() & 0x10000, 0, "PhysicsDesc.Movement");
        let _physics_state = fields.u32().unwrap();
        let movement_length = fields.u32().unwrap() as usize;
        let movement = fields.take(movement_length).unwrap();
        // Pinned ACE Corpse.SetEphemeralValues, MovementDataExtensions.Write,
        // and GDLE Monster.CreateCorpse: general state with Dead and NonCombat.
        assert_eq!(&movement[..4], &[0, 0, 0x3d, 0]);
        let interpreted = u32::from_le_bytes(movement[4..8].try_into().unwrap());
        assert_eq!(
            interpreted & 0b11,
            0b11,
            "style and forward command present"
        );
        assert_eq!(&movement[8..12], &[0x3d, 0, 0x11, 0]);
        assert_eq!(fields.u32().unwrap(), 0, "corpse movement is server-owned");
        let stored = fixture
            .runtime
            .bootstrap
            .store
            .load(corpse.0)
            .await
            .unwrap()
            .unwrap();
        let persisted_corpse =
            bace_storage_codec::CorpseSaveV5::decode_or_migrate(&stored.bytes, None).unwrap();
        assert_eq!(persisted_corpse.previous.source, Some(golem));
        let restored = &persisted_corpse.corpse.entity.state;
        assert!(restored.properties.data_ids.iter().any(|row| {
            row.id == 1 && Some(row.value) == golem_appearance.physics.options.setup
        }));
        if matches!(
            case,
            Case::LootAndLogout
                | Case::AttunedLoot
                | Case::LootAndResumeCombat
                | Case::LootStack
                | Case::SplitStack
        ) {
            let start = fixture.client.messages.len();
            send(&mut fixture, 4, GameActionType::CancelAttack, &[]);
            send(
                &mut fixture,
                5,
                GameActionType::ChangeCombatMode,
                &1u32.to_le_bytes(),
            );
            let recovery_end = std::time::Instant::now() + Duration::from_secs(2);
            poll_until(&mut fixture.runtime, &mut fixture.client, |_, _| {
                std::time::Instant::now() >= recovery_end
            })
            .await;
            send(
                &mut fixture,
                6,
                GameActionType::Use,
                &corpse.0.to_le_bytes(),
            );
            let corpse_item = |client: &client::Client| {
                client.messages[start..].iter().find_map(|message| {
                    let event = GameEventEnvelope::decode(&message.bytes, 4096).ok()?;
                    if event.event != GameEventType::ViewContents {
                        return None;
                    }
                    let mut body = Reader::new(event.payload);
                    if body.u32().ok()? == corpse.0 && body.u32().ok()? == 1 {
                        body.u32().ok()
                    } else {
                        None
                    }
                })
            };
            tokio::time::timeout(
                Duration::from_secs(20),
                poll_until(&mut fixture.runtime, &mut fixture.client, |_, client| {
                    corpse_item(client).is_some()
                }),
            )
            .await
            .expect("corpse presents its single drop");
            let item = corpse_item(&fixture.client).unwrap();
            if case == Case::SplitStack {
                inventory::stack_overlap::split_from_open_corpse(&mut fixture, corpse.0, item)
                    .await;
                fixture.shutdown().await;
                return;
            }
            if case == Case::LootStack {
                inventory::stack_overlap::move_then_split(&mut fixture, item).await;
                fixture.shutdown().await;
                return;
            }
            let payload = [item.to_le_bytes(), actor.to_le_bytes(), 0i32.to_le_bytes()].concat();
            send(
                &mut fixture,
                7,
                GameActionType::PutItemInContainer,
                &payload,
            );
            tokio::time::timeout(
                Duration::from_secs(25),
                poll_until(&mut fixture.runtime, &mut fixture.client, |_, client| {
                    client.messages[start..].iter().any(|message| {
                        GameEventEnvelope::decode(&message.bytes, 4096).is_ok_and(|event| {
                            event.event == GameEventType::InventoryPutObjInContainer
                                && Reader::new(event.payload).u32() == Ok(item)
                        })
                    })
                }),
            )
            .await
            .expect("corpse pickup sends the inventory placement");
            send(
                &mut fixture,
                8,
                GameActionType::NoLongerViewingContents,
                &corpse.0.to_le_bytes(),
            );
            // The stock replay paused after closing the corpse. Give the
            // ordinary save lane time to run before movement and logoff.
            tokio::time::timeout(
                Duration::from_secs(20),
                poll_until(&mut fixture.runtime, &mut fixture.client, |_, client| {
                    client.messages[start..].iter().any(|message| {
                        GameEventEnvelope::decode(&message.bytes, 4096).is_ok_and(|event| {
                            event.event == GameEventType::CloseGroundContainer
                                && Reader::new(event.payload).u32() == Ok(corpse.0)
                        })
                    })
                }),
            )
            .await
            .expect("client receives the exact corpse close");
            if case == Case::AttunedLoot {
                let before = fixture
                    .runtime
                    .bootstrap
                    .store
                    .load(item)
                    .await
                    .unwrap()
                    .unwrap();
                let saved = bace_storage_codec::ItemSaveV5::decode(&before.bytes).unwrap();
                assert_eq!(saved.entity.state.weenie_id, 38849);
                let int = |id| {
                    saved
                        .entity
                        .state
                        .properties
                        .ints
                        .iter()
                        .find(|row| row.id == id)
                        .map_or(0, |row| row.value)
                };
                assert_eq!((int(114), int(33), int(12)), (1, 0, 10));
                // Closing the corpse can precede the end of the pickup
                // animation. Wait for recovery so Busy cannot mask Attuned.
                let recovered = std::time::Instant::now() + Duration::from_secs(2);
                poll_until(&mut fixture.runtime, &mut fixture.client, |_, _| {
                    std::time::Instant::now() >= recovered
                })
                .await;
                let expected = [item.to_le_bytes(), 0x426u32.to_le_bytes()].concat();
                for (sequence, action, payload) in [
                    (9, GameActionType::DropItem, item.to_le_bytes().to_vec()),
                    (
                        10,
                        GameActionType::StackableSplitTo3D,
                        [item.to_le_bytes(), 9u32.to_le_bytes()].concat(),
                    ),
                ] {
                    let start = fixture.client.messages.len();
                    send(&mut fixture, sequence, action, &payload);
                    poll_until(&mut fixture.runtime, &mut fixture.client, |_, client| {
                        client.messages[start..].iter().any(|message| {
                            let Ok(event) = GameEventEnvelope::decode(&message.bytes, 4096) else {
                                return false;
                            };
                            assert_ne!(event.event, GameEventType::InventoryPutObjectIn3D);
                            if event.event != GameEventType::InventoryServerSaveFailed {
                                return false;
                            }
                            assert_eq!(event.payload, expected, "{action:?}");
                            true
                        })
                    })
                    .await;
                }
                let after = fixture
                    .runtime
                    .bootstrap
                    .store
                    .load(item)
                    .await
                    .unwrap()
                    .unwrap();
                assert_eq!(after.persisted_version, before.persisted_version);
                assert_eq!(after.bytes, before.bytes);
            } else if case == Case::LootAndResumeCombat {
                let other = fixture
                    .client
                    .messages
                    .iter()
                    .filter_map(|message| {
                        let mut bytes = Reader::new(&message.bytes);
                        (bytes.u32().ok()? == GameMessageOpcode::ObjectCreate.0).then_some(())?;
                        let id = bytes.u32().ok()?;
                        (id != golem
                            && fixture
                                .runtime
                                .visibility
                                .service
                                .registered_object_name(EntityId(id))
                                == Some(GOLEM_NAME))
                        .then_some(id)
                    })
                    .next()
                    .expect("second live Academy sparring target");
                send(
                    &mut fixture,
                    9,
                    GameActionType::ChangeCombatMode,
                    &2u32.to_le_bytes(),
                );
                let mode_ready = std::time::Instant::now() + Duration::from_millis(800);
                poll_until(&mut fixture.runtime, &mut fixture.client, |_, _| {
                    std::time::Instant::now() >= mode_ready
                })
                .await;
                let attack = [
                    other.to_le_bytes(),
                    2u32.to_le_bytes(),
                    0.5f32.to_le_bytes(),
                ]
                .concat();
                send(
                    &mut fixture,
                    10,
                    GameActionType::TargetedMeleeAttack,
                    &attack,
                );
                let ready_to_logoff = std::time::Instant::now() + Duration::from_secs(12);
                poll_until(&mut fixture.runtime, &mut fixture.client, |_, _| {
                    std::time::Instant::now() >= ready_to_logoff
                })
                .await;
            } else {
                let move_after = std::time::Instant::now() + Duration::from_secs(18);
                poll_until(&mut fixture.runtime, &mut fixture.client, |_, _| {
                    std::time::Instant::now() >= move_after
                })
                .await;
                let before_move = fixture.client.messages.len();
                let pose = fixture
                    .client
                    .messages
                    .iter()
                    .rev()
                    .filter_map(|message| bace_wire::PositionUpdate::decode(&message.bytes).ok())
                    .find(|update| update.object_id == actor)
                    .expect("latest player position")
                    .pack
                    .position;
                let epochs =
                    |runtime: &mut GameRuntime, pose: WirePosition, command: u32| -> Vec<u8> {
                        use bace_replication::SequenceKind as K;
                        let replica = runtime.players.replication(EntityId(actor)).unwrap();
                        let mut movement = bace_wire::Writer::new();
                        movement.u32(4);
                        movement.u32(command);
                        pose.write(&mut movement);
                        for sequence in [
                            K::ObjectInstance,
                            K::ObjectServerControl,
                            K::ObjectTeleport,
                            K::ObjectForcePosition,
                        ] {
                            movement.u16(replica.properties.current(sequence, 0));
                        }
                        movement.bytes(&[1, 0, 0, 0]);
                        movement.into_bytes()
                    };
                let backward = epochs(&mut fixture.runtime, pose, 0x4500_0006);
                send(&mut fixture, 9, GameActionType::MoveToState, &backward);
                let moved = |client: &client::Client| {
                    client.messages[before_move..].iter().find_map(|message| {
                        let update = bace_wire::PositionUpdate::decode(&message.bytes).ok()?;
                        let accepted = update.pack.position;
                        (update.object_id == actor
                            && ((accepted.origin[0] - pose.origin[0]).abs() > 0.12
                                || (accepted.origin[1] - pose.origin[1]).abs() > 0.12))
                            .then_some(accepted)
                    })
                };
                tokio::time::timeout(
                    Duration::from_secs(10),
                    poll_until(&mut fixture.runtime, &mut fixture.client, |_, client| {
                        moved(client).is_some()
                    }),
                )
                .await
                .expect("movement remains available after looting and closing the corpse");
                let final_pose = moved(&fixture.client).unwrap();
                let ready = epochs(&mut fixture.runtime, final_pose, 0x4100_0003);
                send(&mut fixture, 10, GameActionType::MoveToState, &ready);
            }
            fixture.client.send_message(
                &fixture.runtime,
                fixture.key,
                &GameMessageOpcode::CharacterLogOff.0.to_le_bytes(),
            );
            let key = fixture.key;
            let outcome = tokio::time::timeout(
                Duration::from_secs(25),
                poll_until(&mut fixture.runtime, &mut fixture.client, |runtime, _| {
                    runtime
                        .sessions
                        .get(&key)
                        .is_none_or(|session| session.loading.is_none())
                }),
            )
            .await;
            assert!(
                outcome.is_ok(),
                "logoff stalled after corpse pickup; {}; inventory pending {}, inventory failure {:?}, routine save health {:?}",
                fixture.runtime.logout_probe(key),
                fixture.runtime.inventory_ingress_blocked(key),
                fixture.runtime.inventory_failure(key),
                fixture.runtime.online_saves.degraded(),
            );
            let place = fixture
                .runtime
                .bootstrap
                .store
                .item_place(item)
                .await
                .unwrap();
            assert!(
                matches!(place, Some(bace_persistence::DurableItemPlace::Contained {
                container, slot: 0, ..
            }) if container == actor)
            );
        }
    }
    fixture.shutdown().await;
}
