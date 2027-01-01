use super::*;
use bace_gameplay_api::{CharacterBinding, UiError};
use bace_storage_codec::{EntitySaveV1, PlayerSaveV1, PlayerSaveV6};

#[test]
fn title_action_requires_owner_then_survives_snapshot_and_reentry_in_registry_order() {
    let binding = CharacterBinding {
        actor: EntityId(0x5000_0001),
        account: AccountId(1),
        session: SessionId(7),
    };
    let (mut kernel, mut admission) = crate::player_service::tests::fixture::fixture(binding);
    let services = admission.state.character.native_services.as_mut().unwrap();
    services.titles = vec![33, 894];
    admission
        .state
        .character
        .ui
        .as_mut()
        .unwrap()
        .state
        .display_title = 894;
    assert!(kernel.admit_player(admission).is_ok());
    let saved = PlayerSaveV6::migrate_v1(PlayerSaveV1 {
        entity: EntitySaveV1 {
            object_id: binding.actor.0,
            template_revision: 1,
            mutation_revision: 1,
            state: bace_content::WeenieV1 {
                schema_version: 1,
                weenie_id: 1,
                class_name: "title_fixture".into(),
                weenie_type: 1,
                last_modified: None,
                properties: Default::default(),
            },
        },
        account_id: binding.account.0,
        name: "Alice".into(),
        metadata: bace_storage_codec::CharacterMetadataV1 {
            titles: vec![894, 33],
            ..Default::default()
        },
        quests: vec![],
    })
    .unwrap();
    let saved = crate::player_saves::freeze_player_snapshot(
        &saved,
        &kernel.read_player_snapshot(binding).unwrap(),
        0,
    )
    .unwrap();
    let revision = saved.player.entity.mutation_revision;
    // The replicated display and privacy option must take effect before
    // the next routine capture, without exposing values from a new session.
    let mut runtime = ProgressionRuntime::new();
    assert_eq!(runtime.title_view(key(), &saved).unwrap(), (894, None));
    for (request, expected) in [
        (UiRequest::TitleSet(33), (33, None)),
        (
            UiRequest::SingleOption {
                group: 2,
                mask: 0x2000,
                enabled: true,
            },
            (33, Some(2)),
        ),
        (
            UiRequest::SingleOption {
                group: 2,
                mask: 0x2000,
                enabled: false,
            },
            (33, None),
        ),
    ] {
        runtime.pending.insert(
            key(),
            Pending {
                context: context(),
                action: Action::Ui(request),
                phase: Phase::Submitted,
            },
        );
        runtime
            .accept_ui(UiOutcome {
                context: context(),
                result: Ok(7),
            })
            .unwrap();
        assert_eq!(runtime.title_view(key(), &saved).unwrap(), expected);
    }
    let replacement = SessionKey {
        generation: key().generation + 1,
        ..key()
    };
    assert_eq!(
        runtime.title_view(replacement, &saved).unwrap(),
        (894, None)
    );
    let choose = |kernel: &mut bace_simulation::Kernel, sequence, session, title: u32| {
        let context = ActionContext {
            actor: binding.actor,
            account: binding.account,
            session,
            sequence,
        };
        let bytes = packet(GameActionType::TitleSet, &title.to_le_bytes());
        let action = decode_action(context, &bytes, 1024, false)
            .unwrap()
            .unwrap()
            .unwrap();
        let Command::Ui { context, request } = action.command(context) else {
            panic!("wrong command")
        };
        kernel.apply_ui(context, request)
    };
    assert_eq!(
        choose(&mut kernel, 1, binding.session, 33),
        Err(UiError::BeforeEntry)
    );
    kernel.character_entered(binding).unwrap();
    assert_eq!(
        choose(&mut kernel, 2, SessionId(8), 33),
        Err(UiError::Ownership)
    );
    assert_eq!(
        choose(&mut kernel, 3, binding.session, 1),
        Err(UiError::Invalid)
    );
    assert_eq!(
        kernel.character_ui(binding.actor).unwrap().display_title,
        894
    );
    assert_eq!(
        choose(&mut kernel, 4, binding.session, 33),
        Ok(revision + 1)
    );
    assert_eq!(
        choose(&mut kernel, 5, binding.session, 33),
        Err(UiError::TitleUnchanged)
    );
    let frozen = crate::player_saves::freeze_player_snapshot(
        &saved,
        &kernel.read_player_snapshot(binding).unwrap(),
        10,
    )
    .unwrap();
    let restored = PlayerSaveV6::decode(&frozen.encode().unwrap()).unwrap();
    assert_eq!(restored.player.entity.mutation_revision, revision + 1);
    assert_eq!(
        crate::ui_saves::restore_ui(&restored)
            .unwrap()
            .display_title,
        33
    );
    assert_eq!(
        crate::player_entry::prepare_titles(&restored).unwrap(),
        bace_wire::CharacterTitle {
            current: 33,
            titles: vec![894, 33]
        }
    );
    assert_eq!(choose(&mut kernel, 6, binding.session, 0), Ok(revision + 2));
    let cleared = crate::player_saves::freeze_player_snapshot(
        &restored,
        &kernel.read_player_snapshot(binding).unwrap(),
        20,
    )
    .unwrap();
    assert_eq!(
        crate::player_entry::prepare_titles(&cleared).unwrap(),
        bace_wire::CharacterTitle {
            current: 0,
            titles: vec![894, 33]
        }
    );
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn clearing_and_restoring_a_title_crosses_udp_and_routine_save() {
    use crate::game_runtime::tests::entered::{fixture, poll_until};
    let mut world = Box::pin(fixture()).await;
    let actor = world.binding.actor.0;
    let saved = world.runtime.online_saves.baseline(actor).unwrap().0;
    let start_title = crate::ui_saves::display_title(saved).unwrap();
    assert_ne!(start_title, 0, "fixture requires a starter title");
    let book = saved.player.metadata.titles.clone();
    for (sequence, title) in [(1, 0u32), (2, start_title)] {
        let start = world.client.messages.len();
        let message = GameActionEnvelope {
            sequence,
            action: GameActionType::TitleSet,
            payload: &title.to_le_bytes(),
        }
        .encode(1024)
        .unwrap();
        world
            .client
            .send_message_on_queue(&world.runtime, world.key, 3, &message);
        poll_until(&mut world.runtime, &mut world.client, |runtime, client| {
            client.messages.iter().skip(start).any(|m| {
                m.queue == 9
                    && m.bytes.get(12..16) == Some(&0x2bu32.to_le_bytes())
                    && m.bytes.get(16..20) == Some(&title.to_le_bytes())
                    && m.bytes.get(20..24) == Some(&1u32.to_le_bytes())
            }) && runtime
                .online_saves
                .baseline(actor)
                .is_some_and(|(saved, _, _)| {
                    crate::ui_saves::display_title(saved).ok() == Some(title)
                })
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
        let saved = PlayerSaveV6::decode(&row.bytes).unwrap();
        assert_eq!(crate::ui_saves::display_title(&saved).unwrap(), title);
        assert_eq!(saved.player.metadata.titles, book);
    }
}
