use super::*;
use crate::game_runtime::tests::entered::{EnteredFixture, fixture, poll_until};
use bace_wire::opcode::{GameActionType, GameEventType, GameMessageOpcode};

#[test]
fn every_pinned_player_handler_has_an_entered_route() {
    let mut count = 0;
    for spec in bace_admin::command_catalog::commands()
        .filter(|spec| spec.access == bace_auth::AccessLevel::Player)
    {
        assert!(
            super::super::help::live_in_world_name(spec.name),
            "{}",
            spec.name
        );
        count += 1;
    }
    assert_eq!(count, 14);
    assert_eq!(grouped(0), "0");
    assert_eq!(grouped(10240), "10,240");
}

#[tokio::test]
async fn player_population_excludes_disconnected_sessions_and_quest_output_is_private() {
    let (_cluster, _directory, mut runtime) =
        Box::pin(crate::game_runtime::tests::fixture::fixture()).await;
    let (key, binding) = super::super::tests::entered_developer(&mut runtime).await;
    assert_eq!(runtime.population(), 1);
    runtime.sessions.get_mut(&key).unwrap().disconnected = true;
    assert_eq!(runtime.population(), 0);
    runtime.sessions.get_mut(&key).unwrap().disconnected = false;
    runtime.staff.quest_reports.insert(
        "timedquest".into(),
        bace_content::QuestRowV1 {
            name: "TimedQuest".into(),
            id: 1,
            min_delta: 3600,
            max_solves: -1,
            message: Some("Come back later.".into()),
            last_modified: String::new(),
        },
    );
    let context = ActionContext {
        actor: binding.actor,
        account: binding.account,
        session: binding.session,
        sequence: 1,
    };
    let limits = BatchLimits {
        max_messages: 256,
        max_bytes: 8192,
        max_message_bytes: 4096,
        max_string_bytes: 4096,
    };
    runtime
        .quest_report(
            context,
            &[
                ("TIMEDQUEST@Note".into(), 3, 1767225600),
                ("unknown".into(), 7, 99),
            ],
            limits,
        )
        .unwrap();
    let Some(NetworkCommand::SendOrderedBatch {
        key: recipient,
        messages,
    }) = runtime.staff.output.pop_front()
    else {
        panic!("expected private quest log")
    };
    assert_eq!(recipient, key);
    let expected = bace_wire::ChatMessage::System {
        text: "timedquest@note - 3 solves (1767225600)\"Come back later.\" -1 3600",
        chat_type: 0,
    }
    .encode()
    .unwrap();
    assert_eq!(messages, [(9, expected)]);
    let full = vec![("TIMEDQUEST".into(), 3, 1767225600); 300];
    runtime.quest_report(context, &full, limits).unwrap();
    assert_eq!(runtime.staff.output.len(), 5);
    runtime.staff.output.clear();
    runtime
        .staff
        .quest_reports
        .get_mut("timedquest")
        .unwrap()
        .message = Some("x".repeat(4096));
    runtime
        .quest_report(context, &[("timedquest".into(), 1, 0)], limits)
        .unwrap();
    let Some(NetworkCommand::SendOrderedBatch {
        key: recipient,
        messages,
    }) = runtime.staff.output.pop_front()
    else {
        panic!("expected private limit notice")
    };
    assert_eq!(recipient, key);
    assert_eq!(messages.len(), 1);
    assert!(runtime.staff.output.is_empty());
    runtime
        .players
        .test_clear_replication(key, binding)
        .unwrap();
    runtime.sessions.clear();
    runtime.quiesce(Duration::ZERO).unwrap();
}

fn send(fixture: &mut EnteredFixture, sequence: u32, line: Option<&str>) -> usize {
    let mut writer = bace_wire::Writer::new();
    if let Some(line) = line {
        writer.string16(line).unwrap();
    }
    let packet = bace_wire::GameActionEnvelope {
        sequence,
        action: if line.is_some() {
            GameActionType::Talk
        } else {
            GameActionType::LoginComplete
        },
        payload: &writer.into_bytes(),
    }
    .encode(1024)
    .unwrap();
    let start = fixture.client.messages.len();
    fixture
        .client
        .send_message_on_queue(&fixture.runtime, fixture.key, 3, &packet);
    start
}

async fn expect_line(
    fixture: &mut EnteredFixture,
    sequence: u32,
    line: &str,
    expected: &str,
    kind: u32,
) -> usize {
    let start = send(fixture, sequence, Some(line));
    poll_until(
        &mut fixture.runtime,
        &mut fixture.client,
        |runtime, client| {
            assert_eq!(runtime.staff_failure(), None, "command {line}");
            !runtime.staff.has_pending()
                && client.messages[start..].iter().any(|m| {
                    let mut reader = bace_wire::Reader::new(&m.bytes);
                    reader.u32() == Ok(GameMessageOpcode::ServerMessage.0)
                        && reader
                            .string16(4096)
                            .is_ok_and(|text| text.contains(expected))
                        && reader.u32() == Ok(kind)
                })
        },
    )
    .await;
    start
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn player_commands_over_udp_refresh_options_and_preserve_the_dirty_save() {
    let mut f = Box::pin(fixture()).await;
    let actor = f.binding.actor.0;
    send(&mut f, 1, None);
    expect_line(&mut f, 2, "/pOp", "Current world population: 1", 0).await;
    expect_line(&mut f, 3, "@config list", "is not currently enabled", 0).await;
    expect_line(&mut f, 4, "/castmeter", "Cast efficiency meter enabled", 0).await;
    expect_line(
        &mut f,
        5,
        "@castmeter off",
        "Cast efficiency meter disabled",
        0,
    )
    .await;
    expect_line(&mut f, 6, "/debugcast", "IsCasting: False", 0).await;
    let start = send(&mut f, 7, Some("@fixbusy"));
    poll_until(&mut f.runtime, &mut f.client, |_, client| {
        client.messages[start..].iter().any(|m| {
            bace_wire::GameEventEnvelope::decode(&m.bytes, 4096).is_ok_and(|event| {
                event.object_id == actor
                    && event.event == GameEventType::UseDone
                    && event.payload == [0; 4]
            })
        })
    })
    .await;
    send(&mut f, 8, Some("/objsend creatures"));
    let start = send(&mut f, 9, Some("@objsend"));
    poll_until(&mut f.runtime, &mut f.client, |_, client| {
        client.messages[start..].iter().any(|m| {
            bace_wire::GameEventEnvelope::decode(&m.bytes, 4096).is_ok_and(|event| {
                event.object_id == actor
                    && event.event == GameEventType::CommunicationTransientString
            })
        })
    })
    .await;
    expect_line(&mut f, 10, "/myquests", "is not currently enabled", 0).await;
    expect_line(&mut f, 11, "@aceversion", "is not currently enabled", 0).await;
    expect_line(
        &mut f,
        12,
        "@reportbug code hello",
        "is not currently enabled",
        0,
    )
    .await;
    expect_line(
        &mut f,
        13,
        "/house-select 1",
        "requires multiple legacy houses",
        0,
    )
    .await;
    expect_line(&mut f, 14, "@acehelp", "@acecommands", 0).await;
    expect_line(&mut f, 15, "/acehelp @pop", "Usage: @pop", 0).await;
    expect_line(
        &mut f,
        16,
        "@acecommands player",
        "@house-select [ACE legacy",
        0,
    )
    .await;
    expect_line(&mut f, 17, "/config", "Usage: @config", 0).await;
    f.runtime.bootstrap.config.player_commands = bace_config::PlayerCommandsConfig {
        quest_info_enabled: true,
        player_config_command: true,
        version_info_enabled: true,
        reportbug_enabled: true,
    };
    expect_line(&mut f, 18, "/aceversion", "BetterACE ", 20).await;
    expect_line(
        &mut f,
        19,
        "/reportbug code Hello world",
        "&i=SGVsbG8gd29ybGQ=",
        31,
    )
    .await;
    expect_line(&mut f, 20, "/config list", "HearPKDeaths", 0).await;
    let before = f
        .runtime
        .online_saves
        .baseline(actor)
        .unwrap()
        .0
        .player
        .metadata
        .options1;
    let start = expect_line(
        &mut f,
        21,
        "@config AllowGive",
        "Character option AllowGive is now",
        0,
    )
    .await;
    poll_until(&mut f.runtime, &mut f.client, |runtime, client| {
        assert_eq!(runtime.staff_failure(), None);
        runtime
            .online_saves
            .baseline(actor)
            .is_some_and(|(saved, _, _)| saved.player.metadata.options1 == before ^ 0x40)
            && client.messages[start..].iter().any(|m| {
                bace_wire::GameEventEnvelope::decode(&m.bytes, 65536).is_ok_and(|event| {
                    event.object_id == actor && event.event == GameEventType::PlayerDescription
                })
            })
    })
    .await;
    f.shutdown().await;
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn remove_spell_c2s_over_udp_only_acknowledges_a_saved_known_spell() {
    use crate::game_runtime::tests::entered::fixture_with_region_preload;
    fn known(saved: &mut bace_storage_codec::PlayerSaveV6) {
        let spells = &mut saved.player.entity.state.properties.spell_book;
        for id in [1, 2] {
            if !spells.iter().any(|s| s.id == id) {
                spells.push(bace_content::Property { id, value: 1.0 });
            }
        }
    }
    let mut f = Box::pin(fixture_with_region_preload(
        vec![],
        0,
        false,
        false,
        false,
        None,
        None,
        4,
        None,
        Some(known),
    ))
    .await;
    let actor = f.binding.actor.0;
    let start = send(&mut f, 1, None);
    // Repeated inner sequence cannot replace authenticated transport order.
    let remove = |f: &mut EnteredFixture, spell: u32| {
        let request = bace_wire::GameActionEnvelope {
            sequence: 1,
            action: GameActionType::RemoveSpellC2S,
            payload: &spell.to_le_bytes(),
        }
        .encode(4)
        .unwrap();
        f.client
            .send_message_on_queue(&f.runtime, f.key, 3, &request);
    };
    let responses = |m: &[u8]| {
        bace_wire::GameEventEnvelope::decode(m, 4096).is_ok_and(|event| {
            event.object_id == actor && event.event == GameEventType::MagicRemoveSpell
        })
    };
    remove(&mut f, 0x10001);
    remove(&mut f, 0xffff);
    expect_line(&mut f, 2, "@pop", "Current world population", 0).await;
    assert!(
        !f.client.messages[start..]
            .iter()
            .any(|m| responses(&m.bytes))
    );
    remove(&mut f, 1);
    poll_until(&mut f.runtime, &mut f.client, |runtime, client| {
        assert_eq!(runtime.staff_failure(), None);
        !runtime.staff.has_pending()
            && client.messages[start..].iter().any(|m| {
                m.queue == 9 && responses(&m.bytes) && m.bytes.get(16..) == Some(&[1, 0, 0, 0][..])
            })
    })
    .await;
    let saved = f
        .runtime
        .bootstrap
        .store
        .load(actor)
        .await
        .unwrap()
        .unwrap();
    let saved = bace_storage_codec::PlayerSaveV6::decode_or_migrate(&saved.bytes).unwrap();
    let book = &saved.player.entity.state.properties.spell_book;
    assert!(!book.iter().any(|s| s.id == 1));
    assert!(book.iter().any(|s| s.id == 2));
    remove(&mut f, 1);
    expect_line(&mut f, 3, "@pop", "Current world population", 0).await;
    assert_eq!(
        f.client.messages[start..]
            .iter()
            .filter(|m| responses(&m.bytes))
            .count(),
        1
    );
    f.shutdown().await;
}
