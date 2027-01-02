use super::*;
use crate::saves::{SaveBackend, SaveWorkerConfig, spawn_save_worker};
use bace_persistence::OperationOutcome;
use bace_storage_codec::{EntitySaveV1, ItemPlacementV2, ItemSaveV2, PlayerSaveV1};
use bace_types::{AccountId, EntityId};
use std::sync::{Arc, Mutex};
fn saved(id: u32, revision: u64) -> PlayerSaveV6 {
    PlayerSaveV6::migrate_v1(PlayerSaveV1 {
        entity: entity(id, revision),
        account_id: 1,
        name: "Alice".into(),
        metadata: Default::default(),
        quests: vec![],
    })
    .unwrap()
}
fn entity(id: u32, revision: u64) -> EntitySaveV1 {
    EntitySaveV1 {
        object_id: id,
        template_revision: 1,
        mutation_revision: revision,
        state: bace_content::WeenieV1 {
            schema_version: 1,
            weenie_id: 1,
            class_name: "routine_test".into(),
            weenie_type: 1,
            last_modified: None,
            properties: Default::default(),
        },
    }
}
fn service() -> OnlinePlayerSaveService {
    let mut s =
        OnlinePlayerSaveService::new(4, 1024 * 1024, Instant::now() - Duration::from_secs(60))
            .unwrap();
    s.register(
        CharacterBinding {
            session: bace_gameplay_api::SessionId(1),
            account: AccountId(1),
            actor: EntityId(0x50000007),
        },
        CharacterLease {
            character_id: 0x50000007,
            epoch: 3,
            state: OwnershipState::Online,
        },
        saved(0x50000007, 1),
        1,
        Duration::ZERO,
    )
    .unwrap();
    s
}
fn snapshot(id: u32, revision: u64, version: i64) -> SaveSnapshot {
    SaveSnapshot {
        object_id: id,
        mutation_revision: revision,
        expected_version: version,
        bytes: saved(id, revision).encode().unwrap(),
    }
}

#[test]
fn entering_inventory_registers_during_another_players_routine_capture() {
    let mut saves = service();
    let capturing = 0x50000007;
    let entering = 0x50000008;
    let object = 0x80000009;
    saves
        .register(
            CharacterBinding {
                session: bace_gameplay_api::SessionId(2),
                account: AccountId(1),
                actor: EntityId(entering),
            },
            CharacterLease {
                character_id: entering,
                epoch: 1,
                state: OwnershipState::Online,
            },
            saved(entering, 1),
            1,
            Duration::from_secs(5),
        )
        .unwrap();
    let capture = PendingCapture {
        correlation: 4,
        actor: capturing,
        requested: Duration::from_secs(5),
    };
    saves.captures.push(capture);
    let item = ItemSaveV4::migrate_v2(ItemSaveV2 {
        entity: entity(object, 1),
        placement: ItemPlacementV2::Contained {
            container: entering,
            slot: 0,
            pack_slot: false,
            equipped: 0,
        },
    })
    .unwrap();
    assert!(saves.register_inventory(capturing, Vec::new()).is_err());
    saves
        .register_inventory(entering, vec![(item.clone(), 1)])
        .unwrap();
    assert_eq!(saves.captures, [capture]);
    assert_eq!(saves.inventory_baseline(entering, object), Some(&item));
    assert!(saves.inventory_baseline(capturing, object).is_none());
}

#[test]
fn npc_item_only_commit_preserves_the_player_revision_and_pending_save() {
    let mut service = service();
    let actor = 0x50000007;
    let id = 0x80000008;
    let mut token = ItemSaveV4::migrate_v2(ItemSaveV2 {
        entity: entity(id, 1),
        placement: ItemPlacementV2::Contained {
            container: actor,
            slot: 0,
            pack_slot: false,
            equipped: 0,
        },
    })
    .unwrap();
    token.entity.state.weenie_id = 29335;

    // NPC Give can add an item without changing the character revision.
    service.begin_critical(&[actor]).unwrap();
    let mut rows = Vec::new();
    rows.extend(
        service
            .inventory_operation_player_row(&saved(actor, 1))
            .unwrap(),
    );
    rows.push(SaveSnapshot {
        object_id: id,
        mutation_revision: 1,
        expected_version: 1,
        bytes: token.encode().unwrap(),
    });
    service.finish_critical_for(&[actor], &rows).unwrap();
    assert_eq!(service.baseline(actor).unwrap().1, 1);
    assert_eq!(service.items[&id].saved, token);

    // Returning that item must leave an already captured player save pending.
    let pending = snapshot(actor, 2, 1);
    service.dirty.mark(pending.clone()).unwrap();
    service.begin_critical(&[actor]).unwrap();
    let mut conflicting = saved(actor, 2);
    conflicting.ui.spellbook_filters = 3;
    assert!(
        service
            .inventory_operation_player_row(&conflicting)
            .is_err()
    );
    assert!(
        service
            .inventory_operation_player_row(&saved(actor, 1))
            .is_err()
    );
    assert_eq!(
        service
            .inventory_operation_player_row(&saved(actor, 3))
            .unwrap(),
        Some(snapshot(actor, 3, 1))
    );
    let mut rows = Vec::new();
    rows.extend(
        service
            .inventory_operation_player_row(&saved(actor, 2))
            .unwrap(),
    );
    token.entity.mutation_revision = 2;
    token.placement = ItemPlacementV2::Removed;
    rows.push(SaveSnapshot {
        object_id: id,
        mutation_revision: 2,
        expected_version: 2,
        bytes: token.encode().unwrap(),
    });
    service.finish_critical_for(&[actor], &rows).unwrap();
    assert_eq!(service.baseline(actor).unwrap().1, 1);
    assert!(!service.items.contains_key(&id));
    assert_eq!(service.dirty.pending_snapshot(actor), Some(&pending));
}

#[derive(Clone)]
struct Backend {
    seen: Arc<Mutex<Vec<OwnedSaveBatch>>>,
    gate: Arc<tokio::sync::Semaphore>,
}
impl SaveBackend for Backend {
    async fn routine(&self, _: &[SaveSnapshot]) -> Result<Vec<SaveAck>, SaveFailure> {
        panic!("unfenced save must never run")
    }
    async fn valuable(&self, _: &str, _: &[SaveSnapshot]) -> Result<OperationOutcome, SaveFailure> {
        panic!("routine must not use critical lane")
    }
    async fn owned_batch(&self, batch: &OwnedSaveBatch) -> Result<Vec<SaveAck>, SaveFailure> {
        self.seen.lock().unwrap().push(batch.clone());
        self.gate.acquire().await.unwrap().forget();
        Ok(batch
            .snapshots
            .iter()
            .map(|s| SaveAck {
                object_id: s.object_id,
                mutation_revision: s.mutation_revision,
                persisted_version: s.expected_version + 1,
            })
            .collect())
    }
}
#[tokio::test]
async fn exact_owned_batch_blocks_critical_and_preserves_later_notice() {
    let mut s = service();
    let unrelated_item = ItemSaveV4::migrate_v2(ItemSaveV2 {
        entity: entity(0x80000008, 1),
        placement: ItemPlacementV2::Contained {
            container: 0x50000007,
            slot: 0,
            pack_slot: false,
            equipped: 0,
        },
    })
    .unwrap();
    s.register_inventory(0x50000007, vec![(unrelated_item, 1)])
        .unwrap();
    s.dirty
        .mark_at(snapshot(0x50000007, 2, 1), Duration::ZERO)
        .unwrap();
    let backend = Backend {
        seen: Default::default(),
        gate: Arc::new(tokio::sync::Semaphore::new(0)),
    };
    let worker = spawn_save_worker(backend.clone(), SaveWorkerConfig::default()).unwrap();
    assert_eq!(
        s.submit_due(&worker.handle, Duration::from_secs(5), false, 1)
            .unwrap(),
        1
    );
    assert!(s.begin_critical(&[0x50000007]).is_err());
    s.mark_dirty(0x50000007, Duration::from_secs(5)).unwrap();
    backend.gate.add_permits(1);
    for _ in 0..100 {
        if s.poll_writes(1).unwrap() == 1 {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert_eq!(s.baseline(0x50000007).unwrap().1, 2);
    assert!(
        s.requires_drain(),
        "newer notice survives older acknowledgment"
    );
    {
        let log = backend.seen.lock().unwrap();
        assert_eq!(log.len(), 1);
        assert_eq!(log[0].participants, vec![0x50000007]);
        assert_eq!(log[0].leases[0].epoch, 3);
    }
    worker.handle.close();
    worker.task.await.unwrap();
}
#[test]
fn mismatched_batch_ack_retains_every_dirty_row_and_critical_handoff_adds_items() {
    let mut s = service();
    let request = snapshot(0x50000007, 2, 1);
    s.dirty.mark_at(request.clone(), Duration::ZERO).unwrap();
    s.dirty.drain_ready();
    s.writes.insert(
        0x50000007,
        PendingWrite {
            batch: OwnedSaveBatch {
                snapshots: vec![request],
                participants: vec![0x50000007],
                leases: vec![s.players[&0x50000007].lease],
                actor_identity: None,
                item_identities: Vec::new(),
            },
            ticket: None,
            uncertain: true,
            submitted_at: Instant::now(),
        },
    );
    assert!(
        s.accept_acks(
            0x50000007,
            &[SaveAck {
                object_id: 0x50000007,
                mutation_revision: 3,
                persisted_version: 2
            }]
        )
        .is_err()
    );
    assert_eq!(s.baseline(0x50000007).unwrap().1, 1);
    assert!(s.begin_critical(&[0x50000007]).is_err());
    s.accept_acks(
        0x50000007,
        &[SaveAck {
            object_id: 0x50000007,
            mutation_revision: 2,
            persisted_version: 2,
        }],
    )
    .unwrap();
    s.begin_critical(&[0x50000007]).unwrap();
    let mut bag = ItemSaveV4::migrate_v2(ItemSaveV2 {
        entity: entity(0x80000008, 1),
        placement: ItemPlacementV2::Contained {
            container: 0x50000007,
            slot: 0,
            pack_slot: true,
            equipped: 0,
        },
    })
    .unwrap();
    bag.entity
        .state
        .properties
        .strings
        .push(bace_content::Property {
            id: 999,
            value: "unknown metadata retained".into(),
        });
    s.finish_critical(&[
        snapshot(0x50000007, 3, 3),
        SaveSnapshot {
            object_id: 0x80000008,
            mutation_revision: 1,
            expected_version: 1,
            bytes: bag.encode().unwrap(),
        },
    ])
    .unwrap();
    assert_eq!(s.items[&0x80000008].saved, bag);
    assert!(s.dirty.is_clean());
    s.begin_critical(&[0x50000007]).unwrap();
    let mut removed = bag;
    removed.entity.mutation_revision = 2;
    removed.placement = ItemPlacementV2::Removed;
    s.finish_critical(&[
        snapshot(0x50000007, 4, 4),
        SaveSnapshot {
            object_id: 0x80000008,
            mutation_revision: 2,
            expected_version: 2,
            bytes: removed.encode().unwrap(),
        },
    ])
    .unwrap();
    assert!(!s.items.contains_key(&0x80000008));
    assert!(s.dirty.is_clean());
}
#[test]
fn item_expiry_keeps_unknown_metadata_and_requires_current_dirty_revision() {
    let actor = 0x50000007;
    let id = 0x80000008;
    let mut s = service();
    let mut item = ItemSaveV4::migrate_v2(ItemSaveV2 {
        entity: entity(id, 1),
        placement: ItemPlacementV2::Contained {
            container: actor,
            slot: 3,
            pack_slot: false,
            equipped: 0,
        },
    })
    .unwrap();
    item.entity
        .state
        .properties
        .strings
        .push(bace_content::Property {
            id: 999,
            value: "preserved unknown value".into(),
        });
    item.enchantments
        .push(bace_storage_codec::FrozenEnchantmentV1 {
            schema_version: 1,
            enchantment_category: 12,
            spell_id: 101,
            layer_id: 7,
            has_spell_set_id: false,
            spell_category: 99,
            power_level: 1,
            start_time: -15.,
            duration: 60.,
            caster_object_id: actor,
            degrade_modifier: 9.,
            degrade_limit: 8.,
            last_time_degraded: -7.,
            stat_mod_type: 0,
            stat_mod_key: 88,
            stat_mod_value: 12.5,
            spell_set_id: 42,
        });
    s.register_inventory(actor, vec![(item.clone(), 1)])
        .unwrap();
    let mut current = bace_inventory::InventoryItem {
        id: EntityId(id),
        revision: 2,
        template: 1,
        structure: None,
        stack_key: 1,
        place: bace_inventory::ItemPlace::Contained {
            container: EntityId(actor),
            slot: 3,
            equipped: 0,
        },
        stack: 1,
        maximum_stack: 1,
        unit_burden: 0,
        unit_value: 0,
        pack_slot: false,
        is_container: false,
        attuned: false,
        trade_reserved: false,
        active_pet: false,
        unique: false,
        quest_allowed: true,
        valid_wield: 0,
        incompatible_wield: 0,
        wield_requirements_met: true,
    };
    let empty = bace_magic::EnchantmentRegistry::new(4).unwrap();
    let registries = vec![(EntityId(id), empty)];
    let rows =
        inventory::freeze_item_views(actor, &s.items, std::slice::from_ref(&current), &registries)
            .unwrap();
    let after = bace_storage_codec::ItemSaveV5::decode(&rows[0].bytes).unwrap();
    assert!(after.enchantments.is_empty());
    assert_eq!(after.entity.state, item.entity.state);
    assert_eq!(after.entity.mutation_revision, 2);
    current.revision = 1;
    assert!(inventory::freeze_item_views(actor, &s.items, &[current], &registries).is_err());
    assert_eq!(
        s.items[&id].saved, item,
        "failed preparation preserves durable baseline"
    );
}

#[test]
fn routine_item_snapshot_joins_mana_and_deactivation_at_exact_revision() {
    let actor = 0x50000007;
    let id = 0x80000008;
    let mut service = service();
    let mut saved = ItemSaveV4::migrate_v2(ItemSaveV2 {
        entity: entity(id, 1),
        placement: ItemPlacementV2::Contained {
            container: actor,
            slot: 0,
            pack_slot: false,
            equipped: 1,
        },
    })
    .unwrap();
    saved
        .entity
        .state
        .properties
        .ints
        .push(bace_content::Property { id: 107, value: 3 });
    saved
        .entity
        .state
        .properties
        .bools
        .push(bace_content::Property {
            id: 56,
            value: true,
        });
    service
        .register_inventory(actor, vec![(saved.clone(), 1)])
        .unwrap();
    let mut current = bace_inventory::InventoryItem {
        id: EntityId(id),
        revision: 2,
        template: 1,
        structure: None,
        stack_key: 1,
        place: bace_inventory::ItemPlace::Contained {
            container: EntityId(actor),
            slot: 0,
            equipped: 1,
        },
        stack: 1,
        maximum_stack: 1,
        unit_burden: 0,
        unit_value: 0,
        pack_slot: false,
        is_container: false,
        attuned: false,
        trade_reserved: false,
        active_pet: false,
        unique: false,
        quest_allowed: true,
        valid_wield: 1,
        incompatible_wield: 0,
        wield_requirements_met: true,
    };
    let mana = bace_simulation::EquipmentManaRecovery {
        fresh: false,
        heartbeat: 5.,
        rating: 0,
        heartbeat_remaining: 3.,
        items: vec![bace_simulation::EquipmentManaItem {
            item: EntityId(id),
            name: "ring".into(),
            current: Some(0),
            maximum: Some(3),
            rate: Some(-1.),
            affecting: None,
            removals: vec![],
            accumulator: 2.,
            warned: true,
            removal_remaining: Some(1.),
        }],
    };
    let frozen = inventory::freeze_item_views_with_mana(
        actor,
        &service.items,
        std::slice::from_ref(&current),
        &[],
        Some(&mana),
    )
    .unwrap();
    assert_eq!(frozen.len(), 1);
    let after = bace_storage_codec::ItemSaveV5::decode(&frozen[0].bytes).unwrap();
    assert_eq!(after.entity.mutation_revision, 2);
    assert_eq!(
        after
            .entity
            .state
            .properties
            .ints
            .iter()
            .find(|p| p.id == 107)
            .unwrap()
            .value,
        0
    );
    assert!(
        !after
            .entity
            .state
            .properties
            .bools
            .iter()
            .any(|p| p.id == 56)
    );
    assert_eq!(
        mana.items[0].accumulator, 2.,
        "snapshot cannot reset source transient owner"
    );
    assert_eq!(
        service.items[&id].saved, saved,
        "freezing cannot mark baseline clean"
    );
    current.revision = 1;
    assert!(
        inventory::freeze_item_views_with_mana(actor, &service.items, &[current], &[], Some(&mana))
            .is_err()
    );
}

#[tokio::test]
async fn acquisition_lookup_fences_old_callbacks_and_qualifies_the_retained_save() {
    let cluster = crate::player_service::tests::cluster::Cluster::start();
    let store = bace_db_sqlite::SqliteStore::connect(&cluster.url(), 2)
        .await
        .unwrap();
    store.migrate().await.unwrap();
    let actor = 0x50000007;
    let id = 0x80000008;
    let mut s = service();
    let row = |revision, version, removed| {
        let placement = if removed {
            ItemPlacementV2::Removed
        } else {
            ItemPlacementV2::Contained {
                container: actor,
                slot: 0,
                pack_slot: false,
                equipped: 0,
            }
        };
        let item = ItemSaveV4::migrate_v2(ItemSaveV2 {
            entity: entity(id, revision),
            placement,
        })
        .unwrap();
        SaveSnapshot {
            object_id: id,
            mutation_revision: revision,
            expected_version: version,
            bytes: bace_storage_codec::ItemSaveV5 {
                previous: item,
                source_destination: None,
            }
            .encode()
            .unwrap(),
        }
    };
    store
        .save_batch(&[snapshot(actor, 1, 0), row(1, 0, false)])
        .await
        .unwrap();
    let actor_key = store
        .identity_for_alias(EntityId(actor))
        .await
        .unwrap()
        .unwrap();
    let item_key = store
        .identity_for_alias(EntityId(id))
        .await
        .unwrap()
        .unwrap();
    s.players.get_mut(&actor).unwrap().identity = Some(actor_key);
    s.begin_critical(&[actor]).unwrap();
    s.finish_critical_for(&[actor], &[row(1, 1, false)])
        .unwrap();
    let old_serial = s.acquisitions.pending[&id];
    for (revision, version, removed) in [(2, 2, true), (3, 3, false)] {
        store
            .save_batch(&[row(revision, version - 1, removed)])
            .await
            .unwrap();
        s.begin_critical(&[actor]).unwrap();
        s.finish_critical_for(&[actor], &[row(revision, version, removed)])
            .unwrap();
    }
    assert_ne!(old_serial, s.acquisitions.pending[&id]);
    s.accept_item_identities(vec![(id, old_serial)], vec![item_key])
        .unwrap();
    assert_eq!(s.items[&id].identity, None);
    let backend = Backend {
        seen: Default::default(),
        gate: Arc::new(tokio::sync::Semaphore::new(0)),
    };
    let worker = spawn_save_worker(backend.clone(), SaveWorkerConfig::default()).unwrap();
    s.dirty.mark_at(row(4, 3, false), Duration::ZERO).unwrap();
    assert_eq!(
        s.submit_due(&worker.handle, SAVE_INTERVAL, false, 1)
            .unwrap(),
        0
    );
    assert_eq!(s.dirty.dirty_since(id), Some(Duration::ZERO));
    tokio::time::timeout(Duration::from_secs(5), async {
        while s.items[&id].identity.is_none() {
            s.poll_item_identities(&store).unwrap();
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert!(s.acquisitions.pending.is_empty());
    assert_eq!(s.items[&id].identity, Some(item_key));
    assert_eq!(
        s.submit_due(&worker.handle, SAVE_INTERVAL, false, 1)
            .unwrap(),
        1
    );
    assert_eq!(s.writes[&actor].batch.item_identities, [item_key]);
    backend.gate.add_permits(1);
    worker.handle.close();
    worker.task.await.unwrap();
    assert_eq!(backend.seen.lock().unwrap()[0].item_identities, [item_key]);
    assert_eq!(s.poll_writes(1).unwrap(), 1);
    assert_eq!(s.items[&id].identity, Some(item_key));
    store.close().await;
}

fn add_save_player(s: &mut OnlinePlayerSaveService, actor: u32) {
    s.register(
        CharacterBinding {
            session: bace_gameplay_api::SessionId(actor.into()),
            account: AccountId(1),
            actor: EntityId(actor),
        },
        CharacterLease {
            character_id: actor,
            epoch: 3,
            state: OwnershipState::Online,
        },
        saved(actor, 1),
        1,
        Duration::ZERO,
    )
    .unwrap();
}

#[test]
fn bounded_routine_captures_keep_age_order_and_exact_out_of_order_retry_ownership() {
    let mut saves = service();
    let first = 0x50000007;
    for id in first + 1..=first + 3 {
        add_save_player(&mut saves, id);
    }
    // Age is authoritative even when the oldest actor has the largest alias.
    let now = Duration::from_secs(10);
    for offset in 0..4 {
        saves
            .mark_dirty(first + offset, Duration::from_secs((4 - offset).into()))
            .unwrap();
    }
    let worker = crate::simulation::SimulationWorker::spawn(
        bace_simulation::synthetic_scenario(1, 0).unwrap(),
        Default::default(),
    )
    .unwrap();
    let input = worker.input();
    for token in 1..=3 {
        assert!(saves.request_capture(&input, token, now, false).unwrap());
    }
    assert!(!saves.request_capture(&input, 4, now, false).unwrap());
    assert_eq!(
        saves.captures.iter().map(|c| c.actor).collect::<Vec<_>>(),
        [first + 3, first + 2, first + 1]
    );
    assert!(saves.critical_ready(&[first]).unwrap());
    assert!(!saves.critical_ready(&[first + 2]).unwrap());
    let pending = |correlation| PlayerSnapshotOutcome {
        correlation,
        result: Err(bace_simulation::CharacterRegistrationError::DurabilityPending),
    };
    // Delayed responses cannot spend their retry cooldown while still in flight.
    let received = now + Duration::from_millis(250);
    assert!(saves.accept_capture(pending(99), received, 0).is_err());
    assert!(saves.accept_capture(pending(2), received, 0).is_ok());
    assert!(!saves.owns_capture(2));
    assert!(saves.owns_capture(1) && saves.owns_capture(3));
    assert_eq!(saves.degraded(), None);
    assert_eq!(
        saves.players[&(first + 2)].first_dirty,
        Some(Duration::from_secs(2))
    );
    assert!(saves.request_capture(&input, 4, received, false).unwrap());
    assert_eq!(saves.captures.last().unwrap().actor, first);
    assert!(saves.accept_capture(pending(4), received, 0).is_ok());
    assert!(!saves.request_capture(&input, 5, received, false).unwrap());
    assert!(
        saves
            .request_capture(&input, 5, received + Duration::from_millis(100), false)
            .unwrap()
    );
    assert_eq!(saves.captures.last().unwrap().actor, first + 2);
    assert!(saves.accept_capture(pending(2), received, 0).is_err());
    assert!(saves.owns_capture(5));
    assert_eq!(saves.oldest_dirty_age(now), Duration::from_secs(9));
    // The test injects its own out-of-order responses. The worker still
    // owns each actual request, queued command or unconsumed outcome.
    let exit = worker.shutdown_recover().unwrap();
    assert!(exit.failure.is_none());
    assert!(exit.unprocessed_commands.iter().all(|command| matches!(
        command,
        Command::PlayerSnapshot(request) if (1..=5).contains(&request.correlation)
    )));
    assert!(
        exit.player_snapshots
            .outcomes
            .iter()
            .all(|outcome| { (1..=5).contains(&outcome.correlation) && outcome.result.is_err() })
    );
}

#[test]
fn thousand_registered_players_capture_ten_due_saves_in_age_order() {
    let mut saves = OnlinePlayerSaveService::new(1_000, 16 * 1024 * 1024, Instant::now()).unwrap();
    let first = 0x50000001;
    let last = first + 999;
    for actor in first..=last {
        add_save_player(&mut saves, actor);
    }
    for player in saves.players.values_mut() {
        player.last_capture = Duration::from_secs(2);
    }
    saves.mark_dirty(last, Duration::from_secs(1)).unwrap();
    let worker = crate::simulation::SimulationWorker::spawn(
        bace_simulation::synthetic_scenario(1, 0).unwrap(),
        Default::default(),
    )
    .unwrap();
    let input = worker.input();
    let now = Duration::from_secs(8);
    for token in 1..=10 {
        assert!(saves.request_capture(&input, token, now, false).unwrap());
    }
    assert!(!saves.request_capture(&input, 11, now, false).unwrap());
    assert_eq!(
        saves
            .captures
            .iter()
            .map(|capture| capture.actor)
            .collect::<Vec<_>>(),
        [
            last,
            first,
            first + 1,
            first + 2,
            first + 3,
            first + 4,
            first + 5,
            first + 6,
            first + 7,
            first + 8
        ]
    );
    for token in 1..=10 {
        let outcome = worker
            .player_snapshot_outcomes()
            .recv_timeout(Duration::from_secs(3))
            .unwrap();
        assert_eq!(outcome.correlation, token);
    }
    worker.shutdown().unwrap();
}

#[tokio::test]
async fn pending_capture_blocks_baseline_and_descendant_writes_but_an_independent_actor_saves() {
    let mut saves = service();
    let actor = 0x50000007;
    let other = actor + 1;
    let object = 0x80000008;
    let outer = object + 1;
    let inner = object + 2;
    let unrelated = object + 3;
    add_save_player(&mut saves, other);
    let contained = |id, container, slot| {
        ItemSaveV4::migrate_v2(ItemSaveV2 {
            entity: entity(id, 1),
            placement: ItemPlacementV2::Contained {
                container,
                slot,
                pack_slot: false,
                equipped: 0,
            },
        })
        .unwrap()
    };
    let mut item = contained(object, inner, 0);
    saves
        .register_inventory(
            actor,
            vec![
                (item.clone(), 1),
                (contained(inner, outer, 0), 1),
                (contained(outer, actor, 0), 1),
                (contained(unrelated, actor, 1), 1),
            ],
        )
        .unwrap();
    item.entity.mutation_revision = 2;
    let row = SaveSnapshot {
        object_id: object,
        mutation_revision: 2,
        expected_version: 1,
        bytes: bace_storage_codec::ItemSaveV5 {
            previous: item,
            source_destination: None,
        }
        .encode()
        .unwrap(),
    };
    saves
        .dirty
        .mark_batch_at(vec![snapshot(actor, 2, 1), row], Duration::ZERO)
        .unwrap();
    saves
        .dirty
        .mark_at(snapshot(other, 2, 1), Duration::from_secs(1))
        .unwrap();
    let now = Duration::from_secs(6);
    saves.captures.push(PendingCapture {
        correlation: 9,
        actor,
        requested: now,
    });
    let backend = Backend {
        seen: Default::default(),
        gate: Arc::new(tokio::sync::Semaphore::new(2)),
    };
    let worker = spawn_save_worker(backend, SaveWorkerConfig::default()).unwrap();
    assert_eq!(saves.submit_due(&worker.handle, now, false, 1).unwrap(), 1);
    assert!(saves.writes.contains_key(&other));
    assert_eq!(saves.dirty.dirty_since(object), Some(Duration::ZERO));
    assert_eq!(saves.dirty.dirty_since(actor), Some(Duration::ZERO));
    assert!(
        saves
            .accept_capture(
                PlayerSnapshotOutcome {
                    correlation: 9,
                    result: Err(bace_simulation::CharacterRegistrationError::DurabilityPending),
                },
                now,
                0
            )
            .is_ok()
    );
    // Between detach submission and its receipt neither the player nor
    // any of the player's items may advance the expected revision.
    saves.set_detach_pending(actor, true).unwrap();
    for draining in [false, true] {
        assert_eq!(
            saves.submit_due(&worker.handle, now, draining, 1).unwrap(),
            0
        );
    }
    assert_eq!(saves.dirty.dirty_since(object), Some(Duration::ZERO));
    assert_eq!(saves.dirty.dirty_since(actor), Some(Duration::ZERO));
    saves.set_detach_pending(actor, false).unwrap();
    assert_eq!(saves.submit_due(&worker.handle, now, false, 1).unwrap(), 1);
    assert_eq!(saves.writes[&actor].batch.snapshots.len(), 2);
    assert_eq!(
        saves.writes[&actor].batch.participants,
        [actor, object, outer, inner]
    );
    worker.handle.close();
    worker.task.await.unwrap();
}

#[tokio::test]
async fn only_staged_detaches_bypass_deadlines_and_older_due_work_still_wins() {
    let mut saves = service();
    let detached = 0x50000007;
    let live = detached + 1;
    let due = detached + 2;
    add_save_player(&mut saves, live);
    add_save_player(&mut saves, due);
    for (actor, age) in [(due, 0), (live, 2), (detached, 3)] {
        saves
            .dirty
            .mark_at(snapshot(actor, 2, 1), Duration::from_secs(age))
            .unwrap();
    }
    saves.players.get_mut(&detached).unwrap().detached = true;
    let backend = Backend {
        seen: Default::default(),
        gate: Arc::new(tokio::sync::Semaphore::new(3)),
    };
    let worker = spawn_save_worker(backend, SaveWorkerConfig::default()).unwrap();
    assert_eq!(
        saves
            .submit_due(&worker.handle, SAVE_INTERVAL, false, 1)
            .unwrap(),
        1
    );
    assert!(saves.writes.contains_key(&due));
    assert_eq!(
        saves
            .submit_due(&worker.handle, SAVE_INTERVAL, false, 2)
            .unwrap(),
        1
    );
    assert!(saves.writes.contains_key(&detached));
    assert!(!saves.writes.contains_key(&live));
    assert_eq!(saves.dirty.dirty_since(live), Some(Duration::from_secs(2)));
    assert_eq!(
        saves
            .submit_due(&worker.handle, Duration::from_secs(7), false, 1)
            .unwrap(),
        1
    );
    worker.handle.close();
    assert_eq!(worker.task.await.unwrap().routine_completed, 3);
    assert_eq!(saves.poll_writes(3).unwrap(), 3);
    assert!(saves.dirty.is_clean());
}

#[tokio::test]
async fn orphan_is_reported_without_stranding_an_earlier_eligible_save() {
    let mut saves = service();
    let actor = 0x50000007;
    let orphan = actor + 1;
    for id in [actor, orphan] {
        saves
            .dirty
            .mark_at(snapshot(id, 2, 1), Duration::ZERO)
            .unwrap();
    }
    let backend = Backend {
        seen: Default::default(),
        gate: Arc::new(tokio::sync::Semaphore::new(1)),
    };
    let worker = spawn_save_worker(backend, SaveWorkerConfig::default()).unwrap();
    let error = saves
        .submit_due(&worker.handle, SAVE_INTERVAL, false, 2)
        .unwrap_err();
    assert!(error.contains("0x50000008"));
    assert_eq!(saves.degraded(), Some(error.as_str()));
    worker.handle.close();
    assert_eq!(worker.task.await.unwrap().routine_completed, 1);
    assert_eq!(saves.poll_writes(1).unwrap(), 1);
    assert!(saves.dirty.is_object_clean(actor));
    assert_eq!(saves.dirty.dirty_since(orphan), Some(Duration::ZERO));
}

mod lifespans;
