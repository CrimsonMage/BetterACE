use super::*;
use bace_storage_codec::{
    EntitySaveV1, ItemPlacementV2, ItemSaveV2, ItemSaveV4, ItemSaveV5, PlayerSaveV1, PlayerSaveV6,
};

pub(super) fn entity(id: u32, revision: u64) -> EntitySaveV1 {
    EntitySaveV1 {
        object_id: id,
        template_revision: 1,
        mutation_revision: revision,
        state: bace_content::WeenieV1 {
            schema_version: 1,
            weenie_id: 1,
            class_name: "journal_fixture".into(),
            weenie_type: 1,
            last_modified: None,
            properties: Default::default(),
        },
    }
}
fn identity(n: u32) -> ObjectIdentity {
    ObjectIdentity {
        alias: EntityId(0x50000000 + n),
        guid: ObjectGuid(u32::MAX as u64 + n as u64),
    }
}
fn player(n: u32, revision: u64) -> Vec<u8> {
    let mut p = PlayerSaveV6::migrate_v1(PlayerSaveV1 {
        entity: entity(identity(n).alias.0, revision),
        account_id: n as u64,
        name: format!("Player {n}"),
        metadata: Default::default(),
        quests: vec![],
    })
    .unwrap();
    p.ui.gameplay_options = vec![n as u8; 3900];
    p.encode().unwrap()
}
fn item(n: u32, revision: u64) -> Vec<u8> {
    ItemSaveV5::migrate_v4(
        ItemSaveV4::migrate_v2(ItemSaveV2 {
            entity: entity(identity(n).alias.0, revision),
            placement: ItemPlacementV2::Contained {
                container: identity(n - 1).alias.0,
                slot: 1,
                pack_slot: false,
                equipped: 0,
            },
        })
        .unwrap(),
    )
    .unwrap()
    .encode()
    .unwrap()
}
fn lease(n: u32) -> CharacterLease {
    CharacterLease {
        character_id: identity(n).alias.0,
        epoch: 1,
        state: OwnershipState::Online,
    }
}
pub(super) fn fixture(owners: usize) -> Vec<Seed> {
    (0..owners as u32)
        .flat_map(|i| {
            let actor = 3 * i + 1;
            (actor..actor + 3).map(move |n| {
                let player_row = n == actor;
                Seed {
                    aggregate: StoredAggregate {
                        object_id: identity(n).alias.0,
                        persisted_version: 1,
                        bytes: if player_row { player(n, 1) } else { item(n, 1) },
                    },
                    guid: identity(n).guid,
                    lease: player_row.then_some(lease(n)),
                }
            })
        })
        .collect()
}
pub(super) fn wave(owners: usize, round: u32) -> Vec<OwnedSaveBatch> {
    (0..owners as u32)
        .map(|i| {
            let actor = 3 * i + 1;
            let revision = 2 + round as u64 * 3;
            let snapshot = |n: u32, version: i64, bytes| SaveSnapshot {
                object_id: identity(n).alias.0,
                expected_version: version,
                mutation_revision: revision,
                bytes,
            };
            let mut b = OwnedSaveBatch {
                actor_identity: Some(identity(actor)),
                item_identities: vec![],
                participants: vec![identity(actor).alias.0],
                leases: vec![lease(actor)],
                snapshots: vec![snapshot(
                    actor,
                    i64::from(round) + 1,
                    player(actor, revision),
                )],
            };
            if i.is_multiple_of(4) {
                b.participants
                    .extend([identity(actor + 1).alias.0, identity(actor + 2).alias.0]);
                b.item_identities.push(identity(actor + 2));
                b.snapshots.push(snapshot(
                    actor + 2,
                    i64::from(round) + 1,
                    item(actor + 2, revision),
                ));
            }
            b
        })
        .collect()
}

// Fixture-only inserts run in one setup transaction. The real schema creates
// canonical GUIDs in insertion order. Verify all of them before measuring.
pub(super) async fn initialize(root: &Path, seeds: &[Seed]) -> SqliteStore {
    let store = sqlite(root).await;
    store.migrate().await.unwrap();
    let mut tx = store.pool.begin().await.unwrap();
    for chunk in seeds.chunks(300) {
        let mut rows =
            sqlx::QueryBuilder::new("INSERT INTO entity_snapshots(object_id,version,payload) ");
        rows.push_values(chunk, |mut b, s| {
            b.push_bind(i64::from(s.aggregate.object_id))
                .push_bind(1)
                .push_bind(&s.aggregate.bytes);
        });
        rows.build().execute(&mut *tx).await.unwrap();
    }
    let base = 0x50000000_i64;
    for sql in [
        "INSERT INTO accounts(id,canonical_name,password_phc) SELECT object_id-?1,'account'||(object_id-?1),'synthetic' FROM entity_snapshots WHERE (object_id-?1)%3=1",
        "INSERT INTO character_ownership(character_id,epoch,state) SELECT object_id,1,'online' FROM entity_snapshots WHERE (object_id-?1)%3=1",
        "INSERT INTO players(object_id,account_id,name,canonical_name,slot) SELECT character_id,character_id-?1,'Player '||(character_id-?1),'player '||(character_id-?1),0 FROM character_ownership",
        "INSERT INTO item_places(item_id,kind) SELECT object_id,0 FROM entity_snapshots WHERE (object_id-?1)%3<>1",
        "INSERT INTO item_ownership(item_id,container_id,slot) SELECT object_id,object_id-1,1 FROM entity_snapshots WHERE (object_id-?1)%3<>1",
    ] {
        sqlx::query(sql).bind(base).execute(&mut *tx).await.unwrap();
    }
    let matches: i64 =
        sqlx::query_scalar("SELECT count(*) FROM object_guids WHERE guid=alias-?1+4294967295")
            .bind(base)
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    assert_eq!(matches, seeds.len() as i64);
    tx.commit().await.unwrap();
    sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
        .execute(&store.pool)
        .await
        .unwrap();
    store
}
