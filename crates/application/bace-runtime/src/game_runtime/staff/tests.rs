use super::*;
#[tokio::test]
#[ignore = "requires approved DATs"]
async fn unavailable_staff_text_responds_privately_without_disconnecting() {
    let mut fixture = Box::pin(crate::game_runtime::tests::entered::fixture()).await;
    let context = ActionContext {
        actor: fixture.binding.actor,
        account: fixture.binding.account,
        session: fixture.binding.session,
        sequence: 31,
    };
    for line in ["@teledist 100", "@sudo teledist 100", "@deaf"] {
        assert!(matches!(
            fixture.runtime.handle_staff_dispatch(
                fixture.key,
                crate::gameplay_dispatch::GameplayDispatch::StaffLine {
                    context,
                    line: line.into(),
                },
            ),
            Ok(crate::game_runtime::social::SocialIngress::Accepted)
        ));
        assert!(fixture.runtime.staff.pending.is_none());
        assert!(!fixture.runtime.sessions[&fixture.key].terminated);
        let Some(NetworkCommand::SendOrderedBatch { key, messages }) =
            fixture.runtime.staff.output.pop_front()
        else {
            panic!("missing private unsupported response")
        };
        assert_eq!(key, fixture.key);
        assert_eq!(
            messages,
            vec![(
                9,
                bace_wire::ChatMessage::System {
                    text: "This command is unsupported.",
                    chat_type: 0,
                }
                .encode()
                .unwrap(),
            )]
        );
    }
    fixture.shutdown().await;
}
#[tokio::test]
async fn staff_logout_cancels_only_unsubmitted_work() {
    let (_cluster, _directory, mut runtime) =
        Box::pin(crate::game_runtime::tests::fixture::fixture()).await;
    use bace_auth::{
        AccessLevel, AccountName, AccountRepository, CharacterPrivileges, CreateAccountOutcome,
        NewAccount, PasswordService, StaffPrincipal,
    };
    let CreateAccountOutcome::Created(account) = runtime
        .bootstrap
        .store
        .create(NewAccount {
            name: AccountName::parse("staff-logout-cancel").unwrap(),
            password_hash: PasswordService::new(1)
                .unwrap()
                .hash(b"synthetic-password")
                .unwrap(),
        })
        .await
        .unwrap()
    else {
        panic!("new account")
    };
    let key = SessionKey {
        id: 1,
        generation: 7,
    };
    let context = ActionContext {
        actor: bace_types::EntityId(1),
        account: bace_types::AccountId(1),
        session: bace_gameplay_api::SessionId(7),
        sequence: 1,
    };
    runtime.sessions.insert(
        key,
        Session {
            account,
            connected: true,
            closing: false,
            terminated: false,
            disconnected: false,
            loading: None,
            failure: None,
        },
    );
    runtime.staff.pending = Some(Pending {
        key,
        context,
        token: 11,
        phase: Phase::Capture(StaffRequest::Line("@regen".into())),
    });
    assert!(!runtime.cancel_staff_unsubmitted_for_logout(key));
    assert!(runtime.staff.pending.is_some());
    runtime.sessions.get_mut(&key).unwrap().terminated = true;
    assert!(runtime.cancel_staff_unsubmitted_for_logout(key));
    assert!(runtime.staff.pending.is_none());

    let principal = StaffPrincipal {
        account_access: AccessLevel::Envoy,
        character: CharacterPrivileges::from_account(AccessLevel::Envoy),
        in_world: true,
    };
    let command = bace_admin::authorize_command(
        bace_admin::parse_command("@trophies").unwrap(),
        Some(principal),
    )
    .unwrap();
    runtime.staff.pending = Some(Pending {
        key,
        context,
        token: 12,
        phase: Phase::Other {
            line: "@trophies".into(),
            command,
            principal,
        },
    });
    assert!(runtime.cancel_staff_unsubmitted_for_logout(key));
    assert!(runtime.staff.pending.is_none());

    let map_request = MapTeleportRequest {
        cell: 0x0101_0000,
        origin: [1.0, 2.0, 3.0],
        rotation: [0.0, 0.0, 0.0, 1.0],
    };
    let map_work = StaffMapWork {
        token: 13,
        request: map_request,
        expected_epoch: 1,
    };
    runtime.staff.pending = Some(Pending {
        key,
        context,
        token: 13,
        phase: Phase::MapPrepare(map_work),
    });
    assert!(runtime.cancel_staff_unsubmitted_for_logout(key));
    assert!(runtime.staff.pending.is_none());

    runtime.staff.pending = Some(Pending {
        key,
        context,
        token: 14,
        phase: Phase::MapPreparing(map_work),
    });
    assert!(!runtime.cancel_staff_unsubmitted_for_logout(key));
    assert!(runtime.staff.pending.is_some());

    runtime.staff.pending = Some(Pending {
        key,
        context,
        token: 15,
        phase: Phase::Awaiting,
    });
    assert!(!runtime.cancel_staff_unsubmitted_for_logout(key));
    assert!(runtime.staff.pending.is_some());
    runtime.staff.pending = None;
    runtime.sessions.get_mut(&key).unwrap().terminated = false;
    runtime.sessions.get_mut(&key).unwrap().disconnected = true;
    runtime.staff.pending = Some(Pending {
        key,
        context,
        token: 16,
        phase: Phase::Capture(StaffRequest::Line("@regen".into())),
    });
    assert!(runtime.cancel_staff_unsubmitted_for_logout(key));
    assert!(runtime.staff.pending.is_none());
    runtime.sessions.remove(&key);
    runtime.shutdown_staff_workers().unwrap();
    runtime.quiesce(Duration::ZERO).unwrap();
}
#[tokio::test]
async fn broadcast_log_obligation_is_exact_bounded_and_survives_network_fanout() {
    let (_cluster, _directory, mut runtime) =
        Box::pin(crate::game_runtime::tests::fixture::fixture()).await;
    runtime.configure_staff_broadcast_logging(true).unwrap();
    let context = ActionContext {
        actor: bace_types::EntityId(1),
        account: bace_types::AccountId(1),
        session: bace_gameplay_api::SessionId(7),
        sequence: 1,
    };
    let event = StaffEvent::Broadcast {
        token: 9,
        context,
        sender: "Staff".into(),
        text: "Broadcast from Staff> hello".into(),
        recipients: vec![bace_gameplay_api::CharacterBinding {
            actor: context.actor,
            account: context.account,
            session: context.session,
        }],
    };
    assert!(runtime.retain_staff_broadcast(&event).unwrap());
    let record = runtime.peek_staff_broadcast_record().unwrap().clone();
    let mut wrong = record.clone();
    wrong.token += 1;
    assert!(!runtime.acknowledge_staff_broadcast_record(&wrong));
    // No replacement or missing session receives a stale accepted audience message.
    assert!(!runtime.poll_staff_broadcast().unwrap());
    assert!(runtime.staff.output.is_empty());
    assert_eq!(runtime.peek_staff_broadcast_record(), Some(&record));
    assert!(runtime.shutdown_staff_workers().is_err());
    assert!(runtime.acknowledge_staff_broadcast_record(&record));
    for _ in 0..256 {
        assert!(runtime.retain_staff_broadcast(&event).unwrap());
        assert!(!runtime.poll_staff_broadcast().unwrap());
    }
    assert!(!runtime.retain_staff_broadcast(&event).unwrap());
    while let Some(record) = runtime.peek_staff_broadcast_record().cloned() {
        assert!(runtime.acknowledge_staff_broadcast_record(&record));
    }
    runtime.configure_staff_broadcast_logging(false).unwrap();
    assert!(runtime.retain_staff_broadcast(&event).unwrap());
    assert!(!runtime.poll_staff_broadcast().unwrap());
    assert!(runtime.peek_staff_broadcast_record().is_none());
    let log_directory = tempfile::tempdir().unwrap();
    let logs = Arc::new(bace_observability::LogStore::open(log_directory.path()).unwrap());
    runtime.attach_staff_broadcast_log(logs.clone()).unwrap();
    runtime.configure_staff_broadcast_logging(true).unwrap();
    assert!(runtime.retain_staff_broadcast(&event).unwrap());
    runtime.poll_staff_broadcast_log().unwrap();
    assert!(runtime.peek_staff_broadcast_record().is_none());
    assert!(!runtime.poll_staff_broadcast().unwrap());
    for _ in 0..100 {
        if !logs.recent(0).records.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    assert_eq!(
        logs.recent(0).records[0].message,
        "[CHAT][GLOBAL] Staff issued a world broadcast, \"Broadcast from Staff> hello\""
    );
    runtime.shutdown_staff_workers().unwrap();
    runtime.quiesce(Duration::ZERO).unwrap();
}
#[tokio::test]
async fn staff_output_retains_unknown_receipt_and_observer_batch_until_exact_handoff() {
    let (_cluster, _directory, mut runtime) =
        Box::pin(crate::game_runtime::tests::fixture::fixture()).await;
    let context = ActionContext {
        actor: bace_types::EntityId(1),
        account: bace_types::AccountId(1),
        session: bace_gameplay_api::SessionId(7),
        sequence: 1,
    };
    runtime.staff.pending = Some(Pending {
        key: SessionKey {
            id: 1,
            generation: 7,
        },
        context,
        token: 9,
        phase: Phase::Awaiting,
    });
    runtime.staff.event = Some(StaffEvent::Outcome {
        token: 10,
        actor: Some(context.actor),
        result: Ok(()),
    });
    assert!(runtime.poll_staff_output().is_err());
    assert!(runtime.staff.event.is_some());
    assert!(runtime.staff.pending.is_some());
    runtime.staff.event = Some(StaffEvent::Scripts {
        context,
        targets: vec![(context.actor, 28), (context.actor, 29)],
    });
    runtime.poll_staff_output().unwrap();
    let work = runtime.pending_reward_observers().unwrap();
    assert_eq!(work.actor, context.actor);
    assert_eq!(work.messages.len(), 2);
    let sequence = work.sequence;
    assert!(runtime.acknowledge_reward_observers(sequence + 1).is_err());
    assert_eq!(
        runtime.pending_reward_observers().unwrap().sequence,
        sequence
    );
    runtime.staff.event = Some(StaffEvent::Outcome {
        token: 9,
        actor: Some(context.actor),
        result: Ok(()),
    });
    runtime.poll_staff_output().unwrap();
    assert!(runtime.staff.pending.is_none());
    assert!(runtime.requires_drain());
    runtime.acknowledge_reward_observers(sequence).unwrap();
    assert!(runtime.pending_reward_observers().is_none());
    runtime.shutdown_staff_workers().unwrap();
    runtime.quiesce(Duration::ZERO).unwrap();
}

#[tokio::test]
async fn stale_target_query_releases_staff_owner_without_blocking_lifecycle() {
    let (_cluster, _directory, mut runtime) =
        Box::pin(crate::game_runtime::tests::fixture::fixture()).await;
    let context = ActionContext {
        actor: bace_types::EntityId(1),
        account: bace_types::AccountId(1),
        session: bace_gameplay_api::SessionId(7),
        sequence: 41,
    };
    runtime.staff.pending = Some(Pending {
        key: SessionKey {
            id: 1,
            generation: 7,
        },
        context,
        token: 91,
        phase: Phase::Awaiting,
    });
    runtime.staff.event = Some(StaffEvent::Outcome {
        token: 91,
        actor: Some(context.actor),
        result: Err(bace_gameplay_api::staff::StaffError::Stale),
    });
    runtime.poll_staff_output().unwrap();
    assert!(runtime.staff.pending.is_none());
    assert!(runtime.staff.failure.is_none());
    runtime.poll_staff().unwrap();
    runtime.shutdown_staff_workers().unwrap();
    runtime.quiesce(Duration::ZERO).unwrap();
}

#[tokio::test]
async fn health_query_waits_for_valuable_operation_snapshot_fence() {
    let (_cluster, _directory, mut runtime) =
        Box::pin(crate::game_runtime::tests::fixture::fixture()).await;
    let key = SessionKey {
        id: 1,
        generation: 7,
    };
    let context = ActionContext {
        actor: bace_types::EntityId(1),
        account: bace_types::AccountId(1),
        session: bace_gameplay_api::SessionId(7),
        sequence: 53,
    };
    runtime.staff.pending = Some(Pending {
        key,
        context,
        token: 91,
        phase: Phase::Capturing {
            request: StaffRequest::Query(
                bace_gameplay_api::selection::TargetQueryKind::Health,
                bace_types::EntityId(2),
            ),
            correlation: 91,
        },
    });
    runtime
        .accept_staff_capture(
            bace_simulation::PlayerSnapshotOutcome {
                correlation: 91,
                result: Err(bace_simulation::CharacterRegistrationError::DurabilityPending),
            },
            0,
        )
        .unwrap();
    assert!(matches!(
        runtime.staff.pending.as_ref().map(|pending| &pending.phase),
        Some(Phase::Capture(StaffRequest::Query(
            bace_gameplay_api::selection::TargetQueryKind::Health,
            bace_types::EntityId(2)
        )))
    ));
    assert_eq!(runtime.staff.pending.as_ref().unwrap().token, 91);
    assert_eq!(runtime.staff.pending.as_ref().unwrap().context, context);
    assert!(runtime.staff.failure.is_none());
    assert!(runtime.reject_staff_unsubmitted(key).is_ok());
    runtime.poll_staff().unwrap();
    runtime.shutdown_staff_workers().unwrap();
    runtime.quiesce(Duration::ZERO).unwrap();
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn developer_title_grants_cross_the_owner_sqlite_and_udp() {
    use crate::game_runtime::tests::entered::{fixture, poll_until};
    use bace_gameplay_api::staff::{StaffAction, StaffPrivileges, StaffRegistration};
    let mut world = Box::pin(fixture()).await;
    let binding = world.binding;
    let actor = binding.actor.0;
    let saved = world.runtime.online_saves.baseline(actor).unwrap().0;
    let initial = saved.player.metadata.titles.clone();
    let displayed = crate::ui_saves::display_title(saved).unwrap();
    assert!(!initial.contains(&894));
    let context = ActionContext {
        actor: binding.actor,
        account: binding.account,
        session: binding.session,
        sequence: 30,
    };
    let token = world.runtime.token().unwrap();
    world.runtime.staff.pending = Some(Pending {
        key: world.key,
        context,
        token,
        phase: Phase::Command(Box::new(StaffCommand {
            token,
            action: StaffAction::Refresh(StaffRegistration {
                binding,
                privileges: StaffPrivileges {
                    account_access: 4,
                    developer: true,
                    ..Default::default()
                },
            }),
        })),
    });
    poll_until(&mut world.runtime, &mut world.client, |runtime, _| {
        !runtime.staff.has_pending()
    })
    .await;
    for (sequence, line, n) in [
        (31, "@addtitle 894", 1),
        (32, "@addalltitles", 894 - initial.len() - 1),
    ] {
        let start = world.client.messages.len();
        assert!(matches!(
            world.runtime.handle_staff_dispatch(
                world.key,
                GameplayDispatch::StaffLine {
                    context: ActionContext {
                        sequence,
                        ..context
                    },
                    line: line.into()
                }
            ),
            Ok(crate::game_runtime::social::SocialIngress::Accepted)
        ));
        poll_until(&mut world.runtime, &mut world.client, |runtime, client| {
            !runtime.staff.has_pending()
                && client
                    .messages
                    .iter()
                    .skip(start)
                    .filter(|m| {
                        m.queue == 9
                            && m.bytes.get(12..16) == Some(&0x2bu32.to_le_bytes())
                            && m.bytes.get(20..24) == Some(&0u32.to_le_bytes())
                    })
                    .count()
                    == n
        })
        .await;
        let row = world
            .runtime
            .bootstrap
            .store
            .load(actor)
            .await
            .unwrap()
            .unwrap();
        let saved = bace_storage_codec::PlayerSaveV6::decode(&row.bytes).unwrap();
        assert_eq!(crate::ui_saves::display_title(&saved).unwrap(), displayed);
        let book = &saved.player.metadata.titles;
        assert!(book.starts_with(&initial));
        assert_eq!(book[initial.len()], 894);
        assert_eq!(
            book.len(),
            if sequence == 31 {
                initial.len() + 1
            } else {
                894
            }
        );
    }
    world.shutdown().await;
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn developer_teleloc_uses_admitted_holtburg_and_durable_placement() {
    staff_holtburg("@teleloc 0xA9B40019 [84 7.1 94.0] 0.996917 0 0 -0.078459").await;
}

mod positions;

fn travel_packet(
    sequence: u32,
    action: bace_wire::opcode::GameActionType,
    payload: &[u8],
) -> Vec<u8> {
    bace_wire::GameActionEnvelope {
        sequence,
        action,
        payload,
    }
    .encode(1024)
    .unwrap()
}

async fn entered_traveler(sudo: bool) -> crate::game_runtime::tests::entered::EnteredFixture {
    use crate::game_runtime::tests::entered::{fixture, poll_until};
    use bace_gameplay_api::staff::{StaffAction, StaffPrivileges, StaffRegistration};
    use bace_wire::opcode::GameActionType;
    let mut world = Box::pin(fixture()).await;
    let binding = world.binding;
    let actor = binding.actor;
    let context = ActionContext {
        actor,
        account: binding.account,
        session: binding.session,
        sequence: 1,
    };
    world.client.send_message_on_queue(
        &world.runtime,
        world.key,
        3,
        &travel_packet(1, GameActionType::LoginComplete, &[]),
    );
    poll_until(&mut world.runtime, &mut world.client, |runtime, _| {
        runtime
            .visibility
            .service
            .test_accepted_view(actor)
            .is_some_and(|v| v.grounded && !v.held && v.cell >> 16 == 0x8602)
    })
    .await;
    let token = world.runtime.token().unwrap();
    world.runtime.staff.pending = Some(Pending {
        key: world.key,
        context,
        token,
        phase: Phase::Command(Box::new(StaffCommand {
            token,
            action: StaffAction::Refresh(StaffRegistration {
                binding,
                privileges: StaffPrivileges {
                    account_access: 4,
                    developer: !sudo,
                    ..Default::default()
                },
            }),
        })),
    });
    poll_until(&mut world.runtime, &mut world.client, |runtime, _| {
        !runtime.staff.has_pending()
    })
    .await;
    world
}

pub(super) async fn staff_holtburg(line: &str) {
    use crate::game_runtime::tests::entered::poll_until;
    use bace_wire::opcode::{GameActionType, GameMessageOpcode};
    let mut world = Box::pin(entered_traveler(line.starts_with("@sudo "))).await;
    let actor = world.binding.actor;
    let start = world.client.messages.len();
    let mut input = bace_wire::Writer::new();
    input.string16(line).unwrap();
    world.client.send_message_on_queue(
        &world.runtime,
        world.key,
        3,
        &travel_packet(2, GameActionType::Talk, &input.into_bytes()),
    );
    poll_until(&mut world.runtime, &mut world.client, |runtime, client| {
        assert_eq!(runtime.staff_failure(), None);
        client.messages[start..].iter().any(|m| {
            m.bytes
                .starts_with(&GameMessageOpcode::PlayerTeleport.0.to_le_bytes())
        })
    })
    .await;
    let saved = world
        .runtime
        .bootstrap
        .store
        .load(actor.0)
        .await
        .unwrap()
        .unwrap();
    let saved = bace_storage_codec::PlayerSaveV6::decode_or_migrate(&saved.bytes).unwrap();
    let pose = &saved
        .player
        .entity
        .state
        .properties
        .positions
        .iter()
        .find(|p| p.id == 1)
        .unwrap()
        .value;
    assert_eq!(pose.obj_cell_id, 0xA9B4_0019);
    assert!(
        (pose.position_x - 84.0).abs() < 0.01
            && (pose.position_y - 7.1).abs() < 0.01
            && (pose.position_z - 94.005).abs() < 0.01
    );
    world.client.send_message_on_queue(
        &world.runtime,
        world.key,
        3,
        &travel_packet(3, GameActionType::LoginComplete, &[]),
    );
    // Pinned ACE GameMessageSystemChat, PlayerManager.BroadcastToChannel
    // and GameEventChannelBroadcast. The issuer receives an empty sender.
    poll_until(&mut world.runtime, &mut world.client, |runtime, client| {
        let mut private = 0;
        let mut audit = 0;
        for m in &client.messages[start..] {
            let mut r = bace_wire::Reader::new(&m.bytes);
            if r.u32() == Ok(GameMessageOpcode::ServerMessage.0)
                && r.string16(4096)
                    .is_ok_and(|s| s.starts_with("Teleported to 0xA9B40019"))
            {
                assert_eq!(r.u32(), Ok(0));
                private += 1;
            }
            let Ok(event) = bace_wire::GameEventEnvelope::decode(&m.bytes, 4096) else {
                continue;
            };
            if event.event == bace_wire::opcode::GameEventType::ChannelBroadcast {
                let mut r = bace_wire::Reader::new(event.payload);
                if r.u32() == Ok(4) {
                    assert_eq!(event.object_id, actor.0);
                    assert_eq!(r.string16(255).unwrap(), "");
                    assert!(
                        r.string16(4096)
                            .unwrap()
                            .contains(" teleported to 0xA9B40019")
                    );
                    audit += 1;
                }
            }
        }
        assert!(private <= 1 && audit <= 1);
        private == 1
            && audit == 1
            && !runtime.staff.has_pending()
            && runtime
                .visibility
                .service
                .test_accepted_view(actor)
                .is_some_and(|v| v.cell == 0xA9B4_0019 && !v.held && v.grounded)
    })
    .await;
    world.shutdown().await;
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn developer_telepoi_uses_accepted_poi_and_account_sudo() {
    staff_holtburg("@sudo telepoi Holtburg").await;
}

// The account, entered binding and replicated recipient all refer to one transport generation.
pub(super) async fn entered_developer(
    runtime: &mut GameRuntime,
) -> (SessionKey, bace_gameplay_api::CharacterBinding) {
    use bace_auth::AccessLevel;
    use bace_auth::{AccountRepository, CreateAccountOutcome, NewAccount, PasswordService};
    use bace_gameplay_api::CharacterBinding;
    use bace_persistence::{CharacterLease, OwnershipState};
    use bace_storage_codec::{EntitySaveV1, PlayerSaveV1, PlayerSaveV2, PlayerSaveV6};

    let CreateAccountOutcome::Created(mut account) = runtime
        .bootstrap
        .store
        .create(NewAccount {
            name: bace_auth::AccountName::parse("listplayers-owner").unwrap(),
            password_hash: PasswordService::new(1)
                .unwrap()
                .hash(b"synthetic-password")
                .unwrap(),
        })
        .await
        .unwrap()
    else {
        panic!("new account")
    };
    account.access_level = AccessLevel::Developer;
    let key = SessionKey {
        id: 1,
        generation: 7,
    };
    runtime.players.authenticated(key, &account).unwrap();
    let actor = bace_types::EntityId(0x5000_0001);
    let binding = CharacterBinding {
        actor,
        account: account.id,
        session: bace_gameplay_api::SessionId(key.generation),
    };
    let player = PlayerSaveV6::migrate_v2(
        PlayerSaveV2::migrate_v1(PlayerSaveV1 {
            entity: EntitySaveV1 {
                object_id: actor.0,
                template_revision: 1,
                mutation_revision: 4,
                state: bace_content::WeenieV1 {
                    schema_version: 1,
                    weenie_id: 1,
                    class_name: "test_player".into(),
                    weenie_type: 1,
                    last_modified: None,
                    properties: Default::default(),
                },
            },
            account_id: account.id.0,
            name: "Test Player".into(),
            metadata: Default::default(),
            quests: vec![],
        })
        .unwrap(),
    )
    .unwrap();
    let loaded = Arc::new(crate::game_login::LoadedPlayer {
        is_plussed: false,
        key,
        binding,
        identity: crate::game_login::fixture_identity(actor),
        lease: CharacterLease {
            character_id: actor.0,
            epoch: 1,
            state: OwnershipState::Online,
        },
        persisted_version: 1,
        player,
        cached_experience: 0,
        inventory: vec![],
    });
    runtime
        .players
        .test_admit_replication(key, loaded.clone())
        .unwrap();
    runtime.players.test_mark_entered(key, binding).unwrap();
    runtime.sessions.insert(
        key,
        Session {
            account,
            connected: true,
            closing: false,
            terminated: false,
            disconnected: false,
            loading: Some(lifecycle::Loading {
                loaded,
                phase: lifecycle::Phase::Entered,
                account_created: None,
                friends: vec![],
                friends_next: 0,
                cold: None,
                appearance: None,
                character_assets: None,
                enchantments: vec![],
                spell_table: None,
                online: None,
                receipt: None,
                snapshot: None,
                cold_token: None,
                region_requested: false,
                settle_attempts: 0,
                first_settle_tick: None,
            }),
            failure: None,
        },
    );
    (key, binding)
}

#[tokio::test]
async fn staff_boot_orders_the_issuer_result_before_the_target_disconnect_and_audit() {
    use bace_auth::{
        AccessLevel, AccountName, AccountRepository, CharacterPrivileges, CreateAccountOutcome,
        NewAccount, PasswordService, StaffPrincipal,
    };
    let (_cluster, _directory, mut runtime) =
        Box::pin(crate::game_runtime::tests::fixture::fixture()).await;
    let (key, binding) = entered_developer(&mut runtime).await;
    let CreateAccountOutcome::Created(target_account) = runtime
        .bootstrap
        .store
        .create(NewAccount {
            name: AccountName::parse("Visitor").unwrap(),
            password_hash: PasswordService::new(1)
                .unwrap()
                .hash(b"fixture-boot")
                .unwrap(),
        })
        .await
        .unwrap()
    else {
        panic!("visitor account")
    };
    let target = SessionKey {
        id: 2,
        generation: 11,
    };
    runtime.sessions.insert(
        target,
        Session {
            account: target_account,
            connected: true,
            closing: false,
            terminated: false,
            disconnected: false,
            loading: None,
            failure: None,
        },
    );
    let principal = StaffPrincipal {
        account_access: AccessLevel::Developer,
        character: CharacterPrivileges::from_account(AccessLevel::Developer),
        in_world: true,
    };
    let command = bace_admin::authorize_command(
        bace_admin::parse_command("@boot account Visitor, repeated abuse").unwrap(),
        Some(principal),
    )
    .unwrap();
    let context = ActionContext {
        actor: binding.actor,
        account: binding.account,
        session: binding.session,
        sequence: 1,
    };
    let stale = ActionContext {
        session: bace_gameplay_api::SessionId(6),
        ..context
    };
    assert!(
        runtime
            .apply_staff_boot(key, stale, &command, principal, 91)
            .is_err()
    );
    assert!(runtime.staff.output.is_empty());
    assert!(!runtime.sessions[&target].terminated);
    assert!(
        runtime
            .apply_staff_boot(key, context, &command, principal, 91)
            .unwrap()
    );
    let expected = "Booting account Visitor. Reason: repeated abuse";
    let Some(NetworkCommand::SendOrderedBatch {
        key: recipient,
        messages,
    }) = runtime.staff.output.pop_front()
    else {
        panic!("issuer result")
    };
    assert_eq!(recipient, key);
    assert_eq!(
        messages,
        vec![(
            9,
            bace_wire::ChatMessage::System {
                text: expected,
                chat_type: 0
            }
            .encode()
            .unwrap()
        )]
    );
    let Some(NetworkCommand::TerminateAfterFlush {
        key: booted,
        queue,
        bytes,
    }) = runtime.staff.output.pop_front()
    else {
        panic!("boot packet")
    };
    assert_eq!((booted, queue), (target, 9));
    assert_eq!(
        bytes,
        bace_wire::AccountControl::Boot {
            reason: Some(" - repeated abuse")
        }
        .encode()
        .unwrap()
    );
    assert!(runtime.staff.output.is_empty());
    assert!(runtime.sessions[&target].closing && runtime.sessions[&target].terminated);
    assert!(!runtime.sessions[&key].terminated);
    assert!(matches!(runtime.staff.pending.take(),Some(Pending{
        token:91,phase:Phase::BootAudit{sender,text},..
    }) if sender=="Test Player" && text==expected));
    runtime
        .players
        .test_clear_replication(key, binding)
        .unwrap();
    runtime.sessions.clear();
    runtime.quiesce(Duration::ZERO).unwrap();
}

mod mrt;
