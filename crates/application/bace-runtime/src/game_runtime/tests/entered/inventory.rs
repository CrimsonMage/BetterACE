use super::*;
#[path = "inventory/equipment_quests.rs"]
mod equipment_quests;
#[path = "inventory/stack_overlap.rs"]
pub(super) mod stack_overlap;
use bace_wire::opcode::{GameActionType, GameEventType};

#[derive(Clone, Copy, Debug)]
enum Destination {
    Sack,
    Main,
    Wielded,
}

#[derive(Clone, Copy)]
struct StarterInventory {
    key: SessionKey,
    actor: u32,
    sack: u32,
    wand: u32,
}

impl StarterInventory {
    fn load(runtime: &GameRuntime, key: SessionKey) -> Self {
        let loaded = &runtime.sessions[&key].loading.as_ref().unwrap().loaded;
        let actor = loaded.binding.actor.0;
        let sack = loaded
            .inventory
            .iter()
            .find(|row| {
                matches!(
                    row.placement, bace_storage_codec::ItemPlacementV2::Contained {
                        container, pack_slot: true, equipped: 0, ..
                    } if container == actor
                )
            })
            .expect("carried starter bag")
            .entity
            .object_id;
        let wand = loaded
            .inventory
            .iter()
            .find(|row| row.entity.state.weenie_id == 12748)
            .expect("starter wand")
            .entity
            .object_id;
        Self {
            key,
            actor,
            sack,
            wand,
        }
    }

    fn expected(self, destination: Destination) -> (u32, u32, u32) {
        const WAND_SLOT: u32 = 0x0100_0000;
        match destination {
            Destination::Sack => (self.sack, 0, 0),
            Destination::Main => (self.actor, 0, 0),
            Destination::Wielded => (self.actor, WAND_SLOT, WAND_SLOT),
        }
    }
}

pub(super) async fn simultaneous_inventory_moves(
    fixture: &mut EnteredFixture,
    second: &mut client::Client,
    second_key: SessionKey,
) {
    let peers = [
        StarterInventory::load(&fixture.runtime, fixture.key),
        StarterInventory::load(&fixture.runtime, second_key),
    ];
    use Destination::*;
    for destinations in [
        [Sack, Sack],
        [Wielded, Wielded],
        [Main, Main],
        [Wielded, Sack],
    ] {
        let initial = [fixture.client.messages.len(), second.messages.len()];
        for ((peer, destination), client) in peers
            .into_iter()
            .zip(destinations)
            .zip([&mut fixture.client, &mut *second])
        {
            let (container, slot, equipped) = peer.expected(destination);
            let (action, payload) = if equipped == 0 {
                (
                    GameActionType::PutItemInContainer,
                    [
                        peer.wand.to_le_bytes(),
                        container.to_le_bytes(),
                        slot.to_le_bytes(),
                    ]
                    .concat(),
                )
            } else {
                (
                    GameActionType::GetAndWieldItem,
                    [peer.wand.to_le_bytes(), equipped.to_le_bytes()].concat(),
                )
            };
            let request = bace_wire::GameActionEnvelope {
                sequence: 1,
                action,
                payload: &payload,
            }
            .encode(1024)
            .unwrap();
            client.send_message_on_queue(&fixture.runtime, peer.key, 3, &request);
        }
        let overlapped = std::cell::Cell::new(false);
        poll_until_pair(
            &mut fixture.runtime,
            &mut fixture.client,
            second,
            |runtime, first, second| {
                overlapped.set(
                    overlapped.get()
                        || peers
                            .iter()
                            .all(|peer| runtime.inventory.action_active(peer.key)),
                );
                peers
                    .iter()
                    .any(|peer| runtime.inventory_failure(peer.key).is_some())
                    || peers
                        .into_iter()
                        .zip(destinations)
                        .zip(initial)
                        .zip([first, second])
                        .all(|(((peer, destination), start), client)| {
                            let (container, _, equipped) = peer.expected(destination);
                            let (kind, target) = if equipped == 0 {
                                (GameEventType::InventoryPutObjInContainer, container)
                            } else {
                                (GameEventType::WieldObject, equipped)
                            };
                            !runtime.inventory_ingress_blocked(peer.key)
                                && client.messages.iter().skip(start).any(|message| {
                                    bace_wire::GameEventEnvelope::decode(&message.bytes, 4096)
                                        .is_ok_and(|event| {
                                            let mut reader = bace_wire::Reader::new(event.payload);
                                            message.queue == 9
                                                && event.object_id == peer.actor
                                                && event.event == kind
                                                && reader.u32() == Ok(peer.wand)
                                                && reader.u32() == Ok(target)
                                        })
                                })
                        })
            },
        )
        .await;
        assert!(
            overlapped.get(),
            "both peer actions were active together for {destinations:?}"
        );
        for (peer, destination) in peers.into_iter().zip(destinations) {
            assert_eq!(
                fixture.runtime.inventory_failure(peer.key),
                None,
                "{destination:?}"
            );
            let row = fixture
                .runtime
                .bootstrap
                .store
                .load(peer.wand)
                .await
                .unwrap()
                .unwrap();
            let saved =
                bace_storage_codec::ItemSaveV5::decode_or_migrate(&row.bytes, None).unwrap();
            assert!(matches!(saved.placement,
                bace_storage_codec::ItemPlacementV2::Contained { container, equipped, slot, .. }
                if (container, slot, equipped) == peer.expected(destination)));
        }
        eprintln!("two-player replay: overlapping inventory moves {destinations:?} committed");
    }
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn immediate_wand_requip_after_dequip_keeps_exact_inventory_owner() {
    // Pinned ACE Player_Inventory.HandleActionGetAndWieldItem (1524) and
    // HandleActionPutItemInContainer (976) permit this ordered sequence without
    // asking the client to replay a valid final wield after a server-side save.
    replay_wand_changes(Box::pin(fixture()).await, None).await;
}

async fn replay_wand_changes(mut fixture: EnteredFixture, quest: Option<&str>) {
    let key = fixture.key;
    let actor = fixture.binding.actor.0;
    let wand = fixture.runtime.sessions[&key]
        .loading
        .as_ref()
        .unwrap()
        .loaded
        .inventory
        .iter()
        .find(|item| item.entity.state.weenie_id == 12748)
        .expect("ACE starter wand")
        .entity
        .object_id;
    let mut first_avatar = None;
    for (action, payload, expected_event, expected_slot) in [
        (
            bace_wire::opcode::GameActionType::GetAndWieldItem,
            [wand.to_le_bytes(), 0x0100_0000u32.to_le_bytes()].concat(),
            0x23u32,
            0x0100_0000u32,
        ),
        (
            bace_wire::opcode::GameActionType::PutItemInContainer,
            [wand.to_le_bytes(), actor.to_le_bytes(), 0i32.to_le_bytes()].concat(),
            0x22u32,
            0,
        ),
        (
            bace_wire::opcode::GameActionType::GetAndWieldItem,
            [wand.to_le_bytes(), 0x0100_0000u32.to_le_bytes()].concat(),
            0x23u32,
            0x0100_0000u32,
        ),
    ] {
        let start = fixture.client.messages.len();
        let started = std::time::Instant::now();
        let request = bace_wire::GameActionEnvelope {
            sequence: 4,
            action,
            payload: &payload,
        }
        .encode(1024)
        .unwrap();
        fixture
            .client
            .send_message_on_queue(&fixture.runtime, key, 3, &request);
        poll_until(
            &mut fixture.runtime,
            &mut fixture.client,
            |runtime, client| {
                runtime.inventory_failure(key).is_some()
                    || client.messages.iter().skip(start).any(|message| {
                        message.bytes.get(12..16) == Some(&expected_event.to_le_bytes())
                            && message.bytes.get(16..20) == Some(&wand.to_le_bytes())
                    })
            },
        )
        .await;
        assert_eq!(
            fixture.runtime.inventory_failure(key),
            None,
            "{action:?} failed after {:?}",
            started.elapsed()
        );
        eprintln!("{action:?} committed in {:?}", started.elapsed());
        assert!(matches!(
            fixture
                .runtime
                .online_saves
                .inventory_baseline(actor, wand)
                .expect("wand baseline after committed action")
                .placement,
            bace_storage_codec::ItemPlacementV2::Contained {
                container,
                equipped,
                ..
            } if container == actor && equipped == expected_slot
        ));
        if let Some(name) = quest {
            let row = fixture
                .runtime
                .bootstrap
                .store
                .load(actor)
                .await
                .unwrap()
                .unwrap();
            let saved = bace_storage_codec::PlayerSaveV6::decode_or_migrate(&row.bytes).unwrap();
            let flag = saved
                .player
                .quests
                .iter()
                .find(|q| q.name.eq_ignore_ascii_case(name));
            assert_eq!(
                flag.map(|q| q.completions),
                (expected_slot != 0).then_some(1)
            );
        }
        let avatar = fixture
            .runtime
            .inventory
            .cached_avatar_dat()
            .expect("completed equipment action caches its immutable DAT closure");
        if let Some(first) = &first_avatar {
            assert!(Arc::ptr_eq(first, avatar), "same avatar DAT closure reused");
        } else {
            first_avatar = Some(avatar.clone());
        }
    }
    fixture.shutdown().await;
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn carried_item_moves_to_bag_and_reorders_with_durable_containment() {
    let mut fixture = Box::pin(fixture()).await;
    let actor = fixture.binding.actor.0;
    let loaded = &fixture.runtime.sessions[&fixture.key]
        .loading
        .as_ref()
        .unwrap()
        .loaded;
    let bag = loaded
        .inventory
        .iter()
        .find(|row| {
            matches!(row.placement, bace_storage_codec::ItemPlacementV2::Contained {
                container, pack_slot: true, equipped: 0, ..
            } if container == actor)
        })
        .expect("starter bag")
        .entity
        .object_id;
    let item = loaded
        .inventory
        .iter()
        .find(|row| {
            matches!(row.placement, bace_storage_codec::ItemPlacementV2::Contained {
                container, pack_slot: false, equipped: 0, ..
            } if container == actor)
                && !row.entity.state.properties.ints.iter().any(|p| p.id == 6)
        })
        .expect("loose starter item")
        .entity
        .object_id;
    assert!(fixture.client.has_create(item, 0));
    assert!(fixture.client.has_create(bag, 0));
    let store = fixture.runtime.bootstrap.store.clone();
    let mut player_version = None;

    // Both objects are carried, but the loose item cannot contain itself.
    // Keep the rejection on the real carried lane and verify the next packet
    // can use that session after its failure event reached the client.
    let rejected = [item.to_le_bytes(), item.to_le_bytes(), 0i32.to_le_bytes()].concat();
    let rejected = bace_wire::GameActionEnvelope {
        sequence: 1,
        action: bace_wire::opcode::GameActionType::PutItemInContainer,
        payload: &rejected,
    }
    .encode(1024)
    .unwrap();
    let key = fixture.key;
    let rejected_event = fixture.client.messages.len();
    fixture
        .client
        .send_message_on_queue(&fixture.runtime, key, 3, &rejected);
    poll_until(
        &mut fixture.runtime,
        &mut fixture.client,
        |runtime, client| {
            !runtime.inventory_ingress_blocked(key)
                && client.messages.iter().skip(rejected_event).any(|message| {
                    message.queue == 9
                        && message.bytes.get(12..16) == Some(&0xa0u32.to_le_bytes())
                        && message.bytes.get(16..20) == Some(&item.to_le_bytes())
                })
        },
    )
    .await;
    let prior_failure = fixture.runtime.inventory_failure(key).unwrap().to_owned();

    // ACE parses but does not act on the GameAction counter. All three fresh
    // ordered transport messages may carry the same payload counter.
    for (sequence, destination, placement) in [(1, bag, 0), (1, actor, 0), (1, actor, 1)] {
        let start = fixture.client.messages.len();
        let started = std::time::Instant::now();
        let mut payload = Vec::with_capacity(12);
        payload.extend_from_slice(&item.to_le_bytes());
        payload.extend_from_slice(&destination.to_le_bytes());
        payload.extend_from_slice(&(placement as i32).to_le_bytes());
        let request = bace_wire::GameActionEnvelope {
            sequence,
            action: bace_wire::opcode::GameActionType::PutItemInContainer,
            payload: &payload,
        }
        .encode(1024)
        .unwrap();
        fixture
            .client
            .send_message_on_queue(&fixture.runtime, fixture.key, 3, &request);
        let key = fixture.key;
        poll_until(
            &mut fixture.runtime,
            &mut fixture.client,
            |runtime, client| {
                runtime
                    .inventory_failure(key)
                    .is_some_and(|reason| reason != prior_failure)
                    || client.messages.iter().skip(start).any(|message| {
                        message.queue == 9
                            && message.bytes.get(12..16) == Some(&0x22u32.to_le_bytes())
                            && message.bytes.get(16..20) == Some(&item.to_le_bytes())
                    })
            },
        )
        .await;
        assert_eq!(
            fixture.runtime.inventory_failure(key),
            None,
            "move {sequence}"
        );
        assert!(!fixture.runtime.inventory_ingress_blocked(key));
        eprintln!(
            "carried item move to {destination:#010x} slot {placement} committed in {:?}",
            started.elapsed()
        );
        let output = &fixture.client.messages;
        let (event_index, event) = output
            .iter()
            .enumerate()
            .skip(start)
            .find(|(_, message)| {
                message.queue == 9
                    && message.bytes.get(12..16) == Some(&0x22u32.to_le_bytes())
                    && message.bytes.get(16..20) == Some(&item.to_le_bytes())
            })
            .expect("committed containment event");
        let (property_index, property) = output
            .iter()
            .enumerate()
            .skip(start)
            .find(|(_, message)| {
                message.queue == 9
                    && message.bytes.get(..4) == Some(&0x02dau32.to_le_bytes())
                    && message.bytes.get(5..9) == Some(&item.to_le_bytes())
                    && message.bytes.get(9..13) == Some(&2u32.to_le_bytes())
            })
            .expect("ACE container property update");
        assert!(property_index < event_index);
        assert_eq!(
            property.bytes.get(13..17),
            Some(&destination.to_le_bytes()[..])
        );
        assert_eq!(
            event.bytes.get(20..24),
            Some(&destination.to_le_bytes()[..])
        );
        assert_eq!(
            event.bytes.get(24..28),
            Some(&(placement as i32).to_le_bytes()[..])
        );
        let stored = store.load(item).await.unwrap().unwrap();
        let saved = bace_storage_codec::ItemSaveV5::decode_or_migrate(&stored.bytes, None).unwrap();
        assert!(matches!(
            saved.placement,
            bace_storage_codec::ItemPlacementV2::Contained {
                container,
                slot,
                pack_slot: false,
                equipped: 0,
            } if container == destination && slot == placement
        ));
        let current_player_version = store.load(actor).await.unwrap().unwrap().persisted_version;
        if let Some(previous) = player_version {
            assert_eq!(
                current_player_version, previous,
                "item-only move rewrote player"
            );
        }
        player_version = Some(current_player_version);
    }
    fixture.shutdown().await;
}

pub(super) async fn enter_second_player(
    fixture: &mut EnteredFixture,
    healer: bool,
) -> (
    client::Client,
    SessionKey,
    EntityId,
    bace_auth::AccountRecord,
    usize,
) {
    enter_second_player_at(fixture, healer, None).await
}

pub(super) async fn enter_second_player_at(
    fixture: &mut EnteredFixture,
    healer: bool,
    position: Option<bace_content::Position>,
) -> (
    client::Client,
    SessionKey,
    EntityId,
    bace_auth::AccountRecord,
    usize,
) {
    let store = fixture.runtime.bootstrap.store.clone();
    let create = store.create(NewAccount {
        name: AccountName::parse("AcctTwo").unwrap(),
        password_hash: PasswordService::new(1)
            .unwrap()
            .hash(b"synthetic-password")
            .unwrap(),
    });
    tokio::pin!(create);
    // An in-flight startup writer may need a runtime poll to release the
    // fixture database. Keep serving the first player during account creation.
    let result = loop {
        tokio::select! {
            result = &mut create => break result,
            () = tokio::time::sleep(Duration::from_millis(5)) => {
                let _ = fixture.runtime.poll(fixture.runtime.clock.monotonic.elapsed());
                fixture.client.drain(&fixture.runtime);
            }
        }
    };
    let CreateAccountOutcome::Created(account) = result.unwrap() else {
        panic!("second account created");
    };
    let mut second = client::Client::new(&fixture.runtime, account.name.as_str());
    poll_until_pair(
        &mut fixture.runtime,
        &mut fixture.client,
        &mut second,
        |runtime, _, _| {
            runtime
                .sessions
                .values()
                .any(|s| s.connected && s.account.id == account.id)
        },
    )
    .await;
    eprintln!("two-player replay: second UDP authenticated");
    let key = *fixture
        .runtime
        .sessions
        .iter()
        .find(|(_, s)| s.account.id == account.id)
        .unwrap()
        .0;
    second.bind(key);
    client::negotiate_dat_for_pair(&mut fixture.runtime, &mut fixture.client, &mut second, key)
        .await;
    poll_until_pair(
        &mut fixture.runtime,
        &mut fixture.client,
        &mut second,
        |runtime, _, _| runtime.login_job.is_none() && runtime.login_queue.is_empty(),
    )
    .await;
    eprintln!("two-player replay: login preparation idle");
    second.send_message(
        &fixture.runtime,
        key,
        &creation_message_with_start_area(
            account.name.as_str(),
            fixture.creation_color,
            "Entrytwo",
            0,
            false,
            healer,
        ),
    );
    poll_until_pair(
        &mut fixture.runtime,
        &mut fixture.client,
        &mut second,
        |_, _, second| {
            second.messages.iter().any(|m| {
                m.bytes.starts_with(
                    &bace_wire::opcode::GameMessageOpcode::CharacterCreateResponse
                        .0
                        .to_le_bytes(),
                )
            })
        },
    )
    .await;
    eprintln!("two-player replay: second durable creation response");
    let roster = fixture
        .runtime
        .bootstrap
        .store
        .players_for_account(account.id.0)
        .await
        .unwrap();
    assert_eq!(roster.len(), 1);
    let actor = EntityId(roster[0].object_id);
    let nearby = position.is_none();
    if let Some(position) = position {
        let store = fixture.runtime.bootstrap.store.clone();
        let lease = store.character_lease(actor.0).await.unwrap().unwrap();
        let row = store.load(actor.0).await.unwrap().unwrap();
        let mut save = bace_storage_codec::PlayerSaveV6::decode_or_migrate(&row.bytes).unwrap();
        let entity = &mut save.player.entity;
        crate::game_inventory::set(&mut entity.state.properties.positions, 1, position);
        entity.mutation_revision += 1;
        let snapshot = bace_persistence::SaveSnapshot {
            object_id: actor.0,
            expected_version: row.persisted_version,
            mutation_revision: entity.mutation_revision,
            bytes: save.encode().unwrap(),
        };
        save_fixture_character(&mut fixture.runtime, &mut fixture.client, lease, snapshot).await;
    }
    let first_start = fixture.client.messages.len();
    let second_start = second.messages.len();
    let mut enter = bace_wire::Writer::new();
    enter.u32(bace_wire::opcode::GameMessageOpcode::CharacterEnterWorld.0);
    enter.u32(actor.0);
    enter.string16(account.name.as_str()).unwrap();
    second.send_message(&fixture.runtime, key, &enter.into_bytes());
    eprintln!("two-player replay: second EnterWorld sent");
    poll_until_pair(
        &mut fixture.runtime,
        &mut fixture.client,
        &mut second,
        |runtime, first, second| {
            runtime.players.entered(actor)
                && second.has_entry_packets(actor.0, second_start)
                && (!nearby
                    || (first.has_create(actor.0, first_start)
                        && second.has_create(fixture.binding.actor.0, second_start)))
        },
    )
    .await;
    eprintln!("two-player replay: second entered, nearby={nearby}");
    second.assert_entry_order(actor.0, second_start);
    (second, key, actor, account, first_start)
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn native_two_player_visibility_save_and_reconnect() {
    let mut fixture = Box::pin(fixture()).await;
    let (mut second, key, actor, account, first_start) =
        Box::pin(enter_second_player(&mut fixture, false)).await;
    simultaneous_inventory_moves(&mut fixture, &mut second, key).await;

    // Change a real player UI bit, then require logout's durable save before
    // reopening this account and checking the frozen value and login instance.
    let original = fixture.runtime.sessions[&key]
        .loading
        .as_ref()
        .unwrap()
        .loaded
        .player
        .player
        .metadata
        .options1;
    let enabled = original & 2 == 0;
    let mut payload = bace_wire::Writer::new();
    payload.u32(0); // Pinned CharacterOption 0 maps to options1 bit 2.
    payload.u32(u32::from(enabled));
    let ui = bace_wire::GameActionEnvelope {
        sequence: 1,
        action: bace_wire::opcode::GameActionType::SetSingleCharacterOption,
        payload: &payload.into_bytes(),
    }
    .encode(1024)
    .unwrap();
    second.send_message(&fixture.runtime, key, &ui);
    let mut logoff = bace_wire::Writer::new();
    logoff.u32(bace_wire::opcode::GameMessageOpcode::CharacterLogOff.0);
    second.send_message(&fixture.runtime, key, &logoff.into_bytes());
    poll_until_pair(
        &mut fixture.runtime,
        &mut fixture.client,
        &mut second,
        |runtime, first, second| {
            runtime
                .sessions
                .get(&key)
                .is_some_and(|s| s.loading.is_none())
                && !runtime.players.entered(actor)
                && first.has_delete(actor.0, first_start)
                && second.messages.iter().any(|message| {
                    message.queue == 9
                        && message.bytes
                            == bace_wire::opcode::GameMessageOpcode::CharacterLogOff
                                .0
                                .to_le_bytes()
                })
        },
    )
    .await;
    eprintln!("two-player replay: second logged off after save");
    second.disconnect(&fixture.runtime, key);
    poll_until_pair(
        &mut fixture.runtime,
        &mut fixture.client,
        &mut second,
        |runtime, _, _| !runtime.sessions.contains_key(&key),
    )
    .await;
    eprintln!("two-player replay: second UDP disconnected");
    drop(second);

    let mut reconnect = client::Client::new(&fixture.runtime, account.name.as_str());
    poll_until_pair(
        &mut fixture.runtime,
        &mut fixture.client,
        &mut reconnect,
        |runtime, _, _| {
            runtime
                .sessions
                .values()
                .any(|s| s.connected && s.account.id == account.id)
        },
    )
    .await;
    eprintln!("two-player replay: second UDP reauthenticated");
    let new_key = *fixture
        .runtime
        .sessions
        .iter()
        .find(|(_, s)| s.account.id == account.id)
        .unwrap()
        .0;
    assert_ne!(key.generation, new_key.generation);
    reconnect.bind(new_key);
    client::negotiate_dat_for_pair(
        &mut fixture.runtime,
        &mut fixture.client,
        &mut reconnect,
        new_key,
    )
    .await;
    let first_reentry = fixture.client.messages.len();
    let mut enter = bace_wire::Writer::new();
    enter.u32(bace_wire::opcode::GameMessageOpcode::CharacterEnterWorld.0);
    enter.u32(actor.0);
    enter.string16(account.name.as_str()).unwrap();
    reconnect.send_message(&fixture.runtime, new_key, &enter.into_bytes());
    poll_until_pair(
        &mut fixture.runtime,
        &mut fixture.client,
        &mut reconnect,
        |runtime, first, _| {
            runtime.players.entered(actor) && first.has_create(actor.0, first_reentry)
        },
    )
    .await;
    eprintln!("two-player replay: second reentered with saved UI");
    let restored = StarterInventory::load(&fixture.runtime, new_key);
    let loaded = &fixture.runtime.sessions[&new_key]
        .loading
        .as_ref()
        .unwrap()
        .loaded;
    assert!(
        loaded.inventory.iter().any(|item| {
            item.entity.object_id == restored.wand
                && matches!(item.placement, bace_storage_codec::ItemPlacementV2::Contained {
                container, equipped: 0, ..
            } if container == restored.sack)
        }),
        "the second player's final carried placement survived relog"
    );
    let loading = fixture.runtime.sessions[&new_key].loading.as_ref().unwrap();
    assert_eq!(loading.receipt.unwrap().total_logins, 2);
    assert_eq!(
        loading.loaded.player.player.metadata.options1 & 2 != 0,
        enabled
    );
    let mut logoff = bace_wire::Writer::new();
    logoff.u32(bace_wire::opcode::GameMessageOpcode::CharacterLogOff.0);
    reconnect.send_message(&fixture.runtime, new_key, &logoff.into_bytes());
    poll_until_pair(
        &mut fixture.runtime,
        &mut fixture.client,
        &mut reconnect,
        |runtime, _, reconnect| {
            runtime
                .sessions
                .get(&new_key)
                .is_some_and(|session| session.loading.is_none())
                && reconnect.messages.iter().any(|message| {
                    message.queue == 9
                        && message.bytes
                            == bace_wire::opcode::GameMessageOpcode::CharacterLogOff
                                .0
                                .to_le_bytes()
                })
        },
    )
    .await;
    reconnect.disconnect(&fixture.runtime, new_key);
    poll_until_pair(
        &mut fixture.runtime,
        &mut fixture.client,
        &mut reconnect,
        |runtime, _, _| !runtime.sessions.contains_key(&new_key),
    )
    .await;
    drop(reconnect);
    fixture.shutdown().await;
}

#[path = "inventory/drop_stamp.rs"]
mod drop_stamp;

#[path = "inventory/redeem.rs"]
mod redeem;
