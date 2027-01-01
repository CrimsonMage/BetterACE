//! Verify world loot observed over UDP against the isolated SQLite store.
use super::*;
use bace_storage_codec::{CorpseSaveV5, ItemPlacementV2, ItemSaveV5};
use bace_wire::Reader;

#[derive(Default)]
pub(super) struct LootEvidence {
    observed: BTreeSet<EntityId>,
    verified: BTreeSet<EntityId>,
    rows: usize,
    pending: Option<tokio::task::JoinHandle<Vec<(EntityId, usize)>>>,
}

impl LootEvidence {
    pub(super) fn observe(&mut self, runtime: &GameRuntime, peer: &client::Client) {
        for message in peer.messages.iter().filter(|message| message.queue == 10) {
            let mut reader = Reader::new(&message.bytes);
            if reader.u32() != Ok(Op::ObjectCreate.0) {
                continue;
            }
            let Ok(id) = reader.u32().map(EntityId) else {
                continue;
            };
            if runtime.visibility.service.registered_object_name(id)
                == Some("Corpse of Sparring Golem")
            {
                self.observed.insert(id);
            }
        }
    }

    pub(super) fn schedule(
        &mut self,
        runtime: &GameRuntime,
        store: &bace_db_sqlite::SqliteStore,
    ) -> bool {
        if self.pending.is_some() {
            return true;
        }
        let Some(world) = runtime.world.as_ref() else {
            return false;
        };
        let ready: Vec<_> = world
            .regions
            .durable_corpse_sources()
            .filter(|source| {
                source
                    .item
                    .entity
                    .state
                    .properties
                    .strings
                    .iter()
                    .any(|property| {
                        property.id == 1 && property.value == "Corpse of Sparring Golem"
                    })
            })
            .map(|source| EntityId(source.item.entity.object_id))
            .filter(|id| !self.verified.contains(id))
            .take(16)
            .map(|id| {
                let (direct, nested) = world.regions.corpse_open_contents(id).unwrap();
                let contents = direct
                    .into_iter()
                    .chain(nested)
                    .map(|child| {
                        let object = child.item.entity.object_id;
                        let placement = child.item.placement.expect("observed loot has placement");
                        (object, placement)
                    })
                    .collect::<Vec<_>>();
                (id, contents)
            })
            .collect();
        if ready.is_empty() {
            return false;
        }
        let store = store.clone();
        self.pending = Some(tokio::spawn(async move { verify(&store, ready).await }));
        true
    }

    pub(super) async fn collect_verified(&mut self) {
        if self
            .pending
            .as_ref()
            .is_some_and(|pending| pending.is_finished())
        {
            let completed = self.pending.take().unwrap().await.unwrap();
            for (id, rows) in completed {
                assert!(self.verified.insert(id));
                self.rows += rows;
            }
        }
    }

    pub(super) fn corpses(&self) -> usize {
        self.verified.len()
    }

    pub(super) fn rows(&self) -> usize {
        self.rows
    }

    pub(super) fn visible_corpses(&self) -> usize {
        self.observed.intersection(&self.verified).count()
    }
}

type CorpseContents = (EntityId, Vec<(u32, ItemPlacementV2)>);

async fn verify(
    store: &bace_db_sqlite::SqliteStore,
    ready: Vec<CorpseContents>,
) -> Vec<(EntityId, usize)> {
    let mut verified = Vec::with_capacity(ready.len());
    for (id, contents) in ready {
        let corpse = store
            .load(id.0)
            .await
            .unwrap()
            .expect("observed corpse has a durable row");
        let saved = CorpseSaveV5::decode_or_migrate(&corpse.bytes, None).unwrap();
        assert_eq!(saved.corpse.entity.object_id, id.0);
        assert!(saved.source.is_some());
        for (object, placement) in &contents {
            let stored = store
                .load(*object)
                .await
                .unwrap()
                .expect("observed corpse loot row");
            let saved = ItemSaveV5::decode_or_migrate(&stored.bytes, None).unwrap();
            let ItemPlacementV2::Contained { container, .. } = placement else {
                panic!("observed corpse loot has no container");
            };
            assert_eq!(saved.entity.object_id, *object);
            assert_eq!(&saved.placement, placement);
            assert_eq!(
                store
                    .item_location(*object)
                    .await
                    .unwrap()
                    .unwrap()
                    .container,
                *container
            );
        }
        verified.push((id, contents.len()));
    }
    verified
}
