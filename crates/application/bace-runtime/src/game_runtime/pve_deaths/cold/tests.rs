use super::*;
use bace_character::ExperienceCredit;
use bace_persistence::{CharacterLease, OperationOutcome, OwnershipState, WorldPlacementOperation};
use bace_simulation::NativeDeathLoot;
use bace_storage_codec::{PlayerSaveV1, PlayerSaveV6};

fn repeatable_spawn_death() -> DeathProposal {
    DeathProposal {
        awaiting_loot_stage: false,
        operation: 1,
        native: Some(NativeDeathLoot {
            source_items: None,
            source_parents: None,
            event_id: [7; 16],
            key_version: 1,
            graph_id: 1,
            graph_revision: [3; 32],
            content_generation: [4; 32],
            rare_profile_revision: None,
            generated: Vec::new(),
            rare: None,
        }),
        victim: EntityId(0x8000_0100),
        owner: None,
        position: Some(bace_content::Position {
            obj_cell_id: 0x1234_0001,
            position_x: 1.0,
            position_y: 2.0,
            position_z: 3.0,
            rotation_w: 1.0,
            rotation_x: 0.0,
            rotation_y: 0.0,
            rotation_z: 0.0,
        }),
        no_corpse: true,
        olthoi_killer: false,
        corpse_template: 21,
        corpse_decay_ticks: 150,
        drops: Vec::new(),
        experience: Vec::new(),
        experience_state: Vec::new(),
        social: None,
    }
}

fn freeze_death(epoch: u64, marker: u32) -> WorldPlacementOperation {
    let mut proposal = repeatable_spawn_death();
    scope_death_receipt(&mut proposal, epoch).unwrap();
    let (mut inventory, _) = freeze_placement(
        &proposal,
        &FrozenLoot {
            created: 1000,
            corpse: None,
            items: Vec::new(),
            expires_at: 1,
        },
        &RewardInput {
            epoch,
            players: Vec::new(),
            item_baselines: BTreeMap::new(),
            leases: Vec::new(),
            social_before: None,
        },
    )
    .unwrap();
    attach_death_receipt(&mut inventory, &proposal, EntityId(marker), epoch).unwrap();
    WorldPlacementOperation {
        world_epoch: epoch,
        inventory,
    }
}

fn freeze_corpse(
    world_epoch: u64,
    death: u64,
    victim: EntityId,
    corpse: u32,
) -> WorldPlacementOperation {
    let mut proposal = repeatable_spawn_death();
    proposal.no_corpse = false;
    proposal.operation = death;
    proposal.victim = victim;
    scope_death_receipt(&mut proposal, world_epoch).unwrap();
    let (inventory, _) = freeze_placement(
        &proposal,
        &FrozenLoot {
            created: 1000,
            corpse: Some(EntitySaveV1 {
                object_id: corpse,
                template_revision: 1,
                mutation_revision: 1,
                state: bace_content::WeenieV1 {
                    schema_version: 1,
                    weenie_id: proposal.corpse_template,
                    class_name: "corpse".into(),
                    weenie_type: 11,
                    last_modified: None,
                    properties: Default::default(),
                },
            }),
            items: vec![],
            expires_at: 100,
        },
        &RewardInput {
            epoch: world_epoch,
            players: vec![],
            item_baselines: BTreeMap::new(),
            leases: vec![],
            social_before: None,
        },
    )
    .unwrap();
    WorldPlacementOperation {
        world_epoch,
        inventory,
    }
}

#[tokio::test]
async fn concurrent_corpses_replay_without_receipt_object_ids() {
    let location = crate::player_service::tests::cluster::Cluster::start();
    let store = bace_db_sqlite::SqliteStore::connect(&location.url(), 2)
        .await
        .unwrap();
    store.migrate().await.unwrap();
    let owner = store.acquire_world_owner().await.unwrap();
    let ids = store.allocate_dynamic_ids(2).await.unwrap();
    let first = freeze_corpse(owner.epoch(), 1, EntityId(0x8000_0100), ids[0]);
    let second = freeze_corpse(owner.epoch(), 2, EntityId(0x8000_0101), ids[1]);
    assert_ne!(first.inventory.operation_id, second.inventory.operation_id);
    for (death, &corpse) in [&first, &second].into_iter().zip(&ids) {
        assert_eq!(death.inventory.participants, [corpse]);
        assert_eq!(death.inventory.snapshots.len(), 1);
        assert_eq!(death.inventory.snapshots[0].object_id, corpse);
    }
    let (first_result, second_result) = tokio::join!(
        store.world_placement_operation(&first),
        store.world_placement_operation(&second)
    );
    for result in [first_result, second_result] {
        assert!(matches!(result.unwrap(), OperationOutcome::Committed(rows) if rows.len() == 1));
    }
    owner.close().await.unwrap();
    store.close().await;

    let store = bace_db_sqlite::SqliteStore::connect(&location.url(), 2)
        .await
        .unwrap();
    let owner = store.acquire_world_owner().await.unwrap();
    for operation in [first, second] {
        assert!(matches!(
            store.world_placement_operation(&operation).await.unwrap(),
            OperationOutcome::AlreadyCommitted
        ));
        let expected = &operation.inventory.snapshots[0];
        assert_eq!(
            store.load(expected.object_id).await.unwrap().unwrap().bytes,
            expected.bytes
        );
        let mut changed = operation;
        changed.inventory.snapshots[0].expected_version = 1;
        assert!(matches!(
            store.world_placement_operation(&changed).await,
            Err(bace_db_sqlite::StoreError::OperationMismatch)
        ));
    }
    assert_eq!(store.allocate_dynamic_ids(1).await.unwrap(), [ids[1] + 1]);
    owner.close().await.unwrap();
    store.close().await;
}

#[test]
fn zero_experience_keeps_its_lease_without_rewriting_the_player() {
    let unchanged = EntityId(0x5000_0001);
    let rewarded = EntityId(0x5000_0002);
    let mut proposal = repeatable_spawn_death();
    proposal.owner = Some(unchanged);
    proposal.experience = vec![(unchanged, 0), (rewarded, 25)];
    proposal.experience_state = vec![
        (
            unchanged,
            ExperienceCredit {
                before_revision: 4,
                after_revision: 4,
                before_available: 0,
                after_available: 0,
            },
        ),
        (
            rewarded,
            ExperienceCredit {
                before_revision: 4,
                after_revision: 5,
                before_available: 0,
                after_available: 25,
            },
        ),
    ];
    let input = RewardInput {
        epoch: 1,
        players: [unchanged, rewarded]
            .into_iter()
            .map(|actor| crate::death_saves::DeathPlayer {
                saved: PlayerSaveV6::migrate_v1(PlayerSaveV1 {
                    entity: EntitySaveV1 {
                        object_id: actor.0,
                        template_revision: 1,
                        mutation_revision: 4,
                        state: bace_content::WeenieV1 {
                            schema_version: 1,
                            weenie_id: 1,
                            class_name: "player".into(),
                            weenie_type: 1,
                            last_modified: None,
                            properties: Default::default(),
                        },
                    },
                    account_id: 1,
                    name: "Alice".into(),
                    metadata: Default::default(),
                    quests: vec![],
                })
                .unwrap(),
                persisted_version: 11,
            })
            .collect(),
        leases: [unchanged, rewarded]
            .into_iter()
            .map(|actor| CharacterLease {
                character_id: actor.0,
                epoch: 3,
                state: OwnershipState::Online,
            })
            .collect(),
        item_baselines: BTreeMap::new(),
        social_before: None,
    };
    let (placement, _) = freeze_placement(
        &proposal,
        &FrozenLoot {
            created: 1000,
            corpse: None,
            items: Vec::new(),
            expires_at: 1,
        },
        &input,
    )
    .unwrap();
    assert_eq!(placement.leases, input.leases);
    assert!(placement.participants.contains(&unchanged.0));
    let [saved] = placement.snapshots.as_slice() else {
        panic!("only the player with a new revision is written");
    };
    assert_eq!(saved.object_id, rewarded.0);
    assert_eq!(saved.mutation_revision, 5);
    assert_eq!(saved.expected_version, 11);
}

#[tokio::test]
async fn durable_death_receipts_distinguish_reused_spawn_seeds_across_restart() {
    let location = crate::player_service::tests::cluster::Cluster::start();
    let store = bace_db_sqlite::SqliteStore::connect(&location.url(), 2)
        .await
        .unwrap();
    store.migrate().await.unwrap();
    let owner = store.acquire_world_owner().await.unwrap();
    let first = freeze_death(owner.epoch(), 0x8000_1000);
    assert_eq!(
        first.inventory,
        freeze_death(owner.epoch(), 0x8000_1000).inventory
    );
    assert!(matches!(
        store.world_placement_operation(&first).await.unwrap(),
        OperationOutcome::Committed(_)
    ));
    owner.close().await.unwrap();
    store.close().await;

    let store = bace_db_sqlite::SqliteStore::connect(&location.url(), 2)
        .await
        .unwrap();
    let owner = store.acquire_world_owner().await.unwrap();
    let second = freeze_death(owner.epoch(), 0x8000_1001);
    assert_ne!(first.inventory.operation_id, second.inventory.operation_id);
    assert!(matches!(
        store.world_placement_operation(&second).await.unwrap(),
        OperationOutcome::Committed(_)
    ));
    for operation in [first, second] {
        assert_eq!(
            store.world_placement_operation(&operation).await.unwrap(),
            OperationOutcome::AlreadyCommitted
        );
        let marker = &operation.inventory.snapshots[0];
        assert_eq!(
            store.load(marker.object_id).await.unwrap().unwrap().bytes,
            marker.bytes
        );
    }
    owner.close().await.unwrap();
    store.close().await;
}
