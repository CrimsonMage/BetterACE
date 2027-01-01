use super::*;
use crate::game_login::RosterChange;
use bace_wire::{CharacterList, CharacterReply, opcode::CharacterError};

#[tokio::test]
async fn roster_index_selects_the_listed_character_and_restore_expires_in_one_hour() {
    let cluster = cluster::Cluster::start();
    let store = bace_db_sqlite::SqliteStore::connect(&cluster.url(), 2)
        .await
        .unwrap();
    store.migrate().await.unwrap();
    let CreateAccountOutcome::Created(account) = store
        .create(NewAccount {
            name: AccountName::parse("roster-deletion-fixture").unwrap(),
            password_hash: PasswordService::new(1).unwrap().hash(b"fixture").unwrap(),
        })
        .await
        .unwrap()
    else {
        panic!("fixture account")
    };
    let mut player = PlayerSaveV1 {
        entity: EntitySaveV1 {
            object_id: store.allocate_player_id().await.unwrap(),
            template_revision: 1,
            mutation_revision: 1,
            state: bace_content::WeenieV1 {
                schema_version: 1,
                weenie_id: 1,
                class_name: "roster-fixture".into(),
                weenie_type: 1,
                last_modified: None,
                properties: Default::default(),
            },
        },
        account_id: account.id.0,
        name: "Roster Fixture".into(),
        metadata: Default::default(),
        quests: vec![],
    };
    let original = player.entity.object_id;
    let original_lease = store
        .create_player(&player, Some(4), 11, &[])
        .await
        .unwrap();
    let key = SessionKey {
        id: 3,
        generation: 1,
    };
    let mut service =
        PlayerService::new(GameLoginService::new(store.clone(), 2, 11).unwrap(), 4).unwrap();
    service.authenticated(key, &account).unwrap();
    execute(&mut service, key, PlayerIoAction::Roster).await;
    assert!(matches!(
        service.network.pop_front(),
        Some(NetworkCommand::Send { .. })
    ));
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();

    // The only visible entry has client index zero even though the SQL slot is four.
    let delete = RosterChange::Delete { index: 0 };
    let restore = RosterChange::Restore {
        character_id: original,
    };
    execute(&mut service, key, PlayerIoAction::ChangeRoster(delete, now)).await;
    let mut messages = ordered(&mut service);
    assert_eq!(
        messages.remove(0),
        (9, CharacterReply::Deleted.encode().unwrap())
    );
    let list = CharacterList::decode(&messages[0].1, 11, 128).unwrap();
    assert_eq!(list.characters[0].object_id, original);
    assert!((3590..=3600).contains(&list.characters[0].seconds_disabled));
    assert!(store.begin_login(original_lease).await.is_err());

    execute(
        &mut service,
        key,
        PlayerIoAction::ChangeRoster(restore, now + 3599),
    )
    .await;
    let restored = ordered(&mut service);
    assert_eq!(
        CharacterList::decode(&restored[0].1, 11, 128)
            .unwrap()
            .characters[0]
            .seconds_disabled,
        0
    );

    // Keep the roster owner's displayed identity and exercise the expiry boundary.
    let expected = store
        .players_for_account(account.id.0)
        .await
        .unwrap()
        .pop()
        .unwrap();
    store
        .change_character_deletion(&expected, now - 3600, true)
        .await
        .unwrap();
    execute(
        &mut service,
        key,
        PlayerIoAction::ChangeRoster(restore, now),
    )
    .await;
    assert_eq!(
        ordered(&mut service),
        vec![(
            9,
            CharacterReply::Error(CharacterError::EnterGameCharacterNotOwned)
                .encode()
                .unwrap()
        )]
    );
    assert!(
        store
            .players_for_account(account.id.0)
            .await
            .unwrap()
            .is_empty()
    );
    // An expired player no longer reserves their name or account slot.
    player.entity.object_id = store.allocate_player_id().await.unwrap();
    store
        .create_player(&player, Some(4), 11, &[])
        .await
        .unwrap();
    assert_eq!(
        store.players_for_account(account.id.0).await.unwrap()[0].object_id,
        player.entity.object_id
    );
    assert!(store.begin_login(original_lease).await.is_err());
}

async fn execute(service: &mut PlayerService, key: SessionKey, action: PlayerIoAction) {
    let completed = service.begin_io(key, action).unwrap().execute().await;
    service
        .accept_io(completed)
        .unwrap_or_else(|_| panic!("lifecycle ownership"))
        .unwrap();
}

fn ordered(service: &mut PlayerService) -> Vec<(u16, Vec<u8>)> {
    let Some(NetworkCommand::SendOrderedBatch { messages, .. }) = service.network.pop_front()
    else {
        panic!("expected ordered roster output")
    };
    messages
}
