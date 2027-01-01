use super::*;
use bace_auth::CharacterPrivileges;
#[test]
fn pinned_access_names_numeric_enum_and_invalid_source_response() {
    assert_eq!(parse_access_filter(None), Ok(None));
    assert_eq!(
        parse_access_filter(Some("sEnTiNeL")),
        Ok(Some((2, "Sentinel".into())))
    );
    assert_eq!(
        parse_access_filter(Some("4")),
        Ok(Some((4, "Developer".into())))
    );
    assert_eq!(parse_access_filter(Some("6")), Ok(Some((6, "6".into()))));
    assert_eq!(parse_access_filter(Some("-1")), Ok(Some((-1, "-1".into()))));
    assert_eq!(
        parse_access_filter(Some("65536")),
        Ok(Some((65536, "65536".into())))
    );
    for invalid in ["invalid", "2147483648", "0x4"] {
        assert_eq!(parse_access_filter(Some(invalid)), Err(()));
    }
}

#[test]
fn long_source_roster_chunks_only_at_line_boundaries_without_loss() {
    let lines = vec![
        "Listing only Players:\n".into(),
        "Name : 1\n".repeat(500),
        "Total connected Players: 500\n".into(),
    ];
    let chunks = chunk_source_lines(&lines, 4000).unwrap_err();
    assert!(chunks.contains("single line"));
    let lines: Vec<_> = std::iter::once("Listing only Players:\n".to_owned())
        .chain((0..500).map(|i| format!("Name{i} : 1\n")))
        .chain(std::iter::once("Total connected Players: 500\n".to_owned()))
        .collect();
    let chunks = chunk_source_lines(&lines, 4000).unwrap();
    assert!(chunks.len() > 1);
    assert!(chunks.iter().all(|chunk| chunk.len() <= 4000));
    assert_eq!(chunks.concat(), lines.concat());
}

#[tokio::test]
async fn entered_developer_lists_only_bound_online_players_in_private_source_packet() {
    let (_cluster, _directory, mut runtime) =
        Box::pin(crate::game_runtime::tests::fixture::fixture()).await;
    let (key, binding) = super::super::tests::entered_developer(&mut runtime).await;
    let actor = binding.actor;
    let account = runtime.sessions[&key].account.clone();
    let loaded = runtime.sessions[&key]
        .loading
        .as_ref()
        .unwrap()
        .loaded
        .clone();
    let stale = SessionKey {
        id: 2,
        generation: 7,
    };
    runtime.sessions.insert(
        stale,
        Session {
            account: account.clone(),
            connected: true,
            closing: false,
            terminated: false,
            disconnected: false,
            // Same actor and generation with another transport key must not
            // be counted because the admitted replication owner is `key`.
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
    let context = ActionContext {
        actor,
        account: account.id,
        session: binding.session,
        sequence: 1,
    };
    let principal = StaffPrincipal {
        account_access: AccessLevel::Developer,
        character: CharacterPrivileges::from_account(AccessLevel::Developer),
        in_world: true,
    };
    let command = bace_admin::authorize_command(
        bace_admin::parse_command("@listplayers Developer").unwrap(),
        Some(principal),
    )
    .unwrap();
    assert!(
        runtime
            .apply_staff_listplayers(key, context, &command, principal)
            .unwrap()
    );
    let Some(NetworkCommand::SendOrderedBatch {
        key: recipient,
        messages,
    }) = runtime.staff.output.pop_front()
    else {
        panic!("private roster packet")
    };
    assert_eq!(recipient, key);
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].0, 9);
    let expected = format!(
        "Listing only Developers:\nTest Player : {}\nTotal connected Players: 1\n",
        account.id.0
    );
    assert_eq!(
        messages[0].1,
        bace_wire::ChatMessage::System {
            text: &expected,
            chat_type: 0
        }
        .encode()
        .unwrap()
    );
    assert!(runtime.staff.output.is_empty());
    runtime
        .players
        .test_clear_replication(key, binding)
        .unwrap();
    runtime.sessions.clear();
    runtime.quiesce(Duration::ZERO).unwrap();
}
