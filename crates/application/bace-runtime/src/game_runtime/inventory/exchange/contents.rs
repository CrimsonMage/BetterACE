//! ACE 47edade3 Player_Inventory.cs:90–114, Player_Trade.cs:257–268,
//! GameEventViewContents.cs:10–26. Prepare private descriptions from the
//! proposed save rows before submission. Never disclose contents on preview.
use super::super::output::{committed_state, object_limits};
use super::*;
use bace_inventory::ItemPlace;
use bace_replication::InventoryProjection as P;
use bace_storage_codec::{ItemPlacementV2, ItemSaveV5};
use bace_wire::{ContainerEntry, InventoryEvent, ObjectDescription};

#[derive(Default)]
pub(super) struct Contents {
    objects: BTreeMap<EntityId, ObjectDescription>,
    children: BTreeMap<EntityId, Vec<ContainerEntry>>,
}

impl Contents {
    pub(super) fn prepare(
        runtime: &GameRuntime,
        ticket: &InventoryTicket,
        transfers: &[(EntityId, EntityId)],
        save: &PendingPlacementSave,
        actors: [u32; 2],
    ) -> Result<Option<Job<Result<Self, String>>>, String> {
        let changes = ticket
            .proposal
            .changes
            .iter()
            .map(|c| (c.after.id, &c.after))
            .collect::<BTreeMap<_, _>>();
        if !transfers
            .iter()
            .any(|(id, _)| changes.get(id).is_some_and(|v| v.is_container))
        {
            return Ok(None);
        }
        let mut children = BTreeMap::<EntityId, Vec<(u32, ContainerEntry)>>::new();
        let mut by_owner = BTreeMap::new();
        for &(id, from) in transfers {
            let after = changes.get(&id).ok_or("missing exchange row")?;
            let ItemPlace::Contained {
                container,
                slot,
                equipped: 0,
            } = after.place
            else {
                return Err("invalid exchange containment".into());
            };
            if !actors.contains(&from.0) || by_owner.insert(id, from).is_some() {
                return Err("invalid exchange membership".into());
            }
            if !actors.contains(&container.0) {
                if by_owner.get(&container) != Some(&from) {
                    return Err("orphaned exchange child".into());
                }
                children
                    .get_mut(&container)
                    .ok_or("invalid exchange parent")?
                    .push((
                        slot,
                        ContainerEntry {
                            object_id: id.0,
                            container_type: if after.is_container {
                                1
                            } else if after.pack_slot {
                                2
                            } else {
                                0
                            },
                        },
                    ));
            } else if container == from {
                return Err("exchange did not change owner".into());
            }
            if after.is_container {
                children.insert(id, Vec::new());
            }
        }
        let mut rows = Vec::with_capacity(transfers.len());
        for row in &save.operation().snapshots {
            if by_owner.contains_key(&EntityId(row.object_id)) {
                rows.push(row.clone());
            }
        }
        if rows.len() != transfers.len() {
            return Err("incomplete exchange snapshots".into());
        }
        let manifest = runtime.bootstrap.assets.clone();
        let character = runtime
            .character_assets
            .clone()
            .ok_or("missing exchange character assets")?;
        let max = runtime.limits.message_bytes;
        Ok(Some(Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                let saved = rows
                    .into_iter()
                    .map(|row| {
                        let item = ItemSaveV5::decode(&row.bytes).map_err(|e| e.to_string())?;
                        if !matches!(
                            item.placement,
                            ItemPlacementV2::Contained { equipped: 0, .. }
                        ) {
                            return Err("missing exchange placement".to_string());
                        }
                        Ok(item)
                    })
                    .collect::<Result<Vec<_>, String>>()?;
                let mut assets = crate::region_activation::VerifiedRegionAssets::open(&manifest)?;
                let sources = saved
                    .iter()
                    .map(|row| &row.entity.state)
                    .collect::<Vec<_>>();
                let appearance = assets.prepare_entry_appearance(&sources)?;
                let models = appearance.borrowed(character.char_gen());
                let mut objects = BTreeMap::new();
                for row in &saved {
                    let state = &row.entity.state;
                    let id = row.entity.object_id;
                    let model = crate::player_entry::prepare_item_model(state, &models)?;
                    let object = crate::player_entry::prepare_entry_object(
                        id,
                        state,
                        model,
                        committed_state(&row.previous, &super::output::sequences()?)?,
                    )?;
                    object
                        .encode_create(object_limits(max))
                        .map_err(|e| format!("exchange description: {e:?}"))?;
                    objects.insert(EntityId(id), object);
                }
                let children = children
                    .into_iter()
                    .map(|(id, mut entries)| {
                        entries.sort_by_key(|(slot, _)| *slot);
                        (id, entries.into_iter().map(|(_, e)| e).collect())
                    })
                    .collect();
                Ok(Self { objects, children })
            })
            .await
            .map_err(|e| e.to_string())?
        })))
    }

    pub(super) fn describe<'a>(
        &'a self,
        root: EntityId,
        steps: &mut Vec<P<'a>>,
    ) -> Result<(), String> {
        steps.push(P::Create(
            self.objects
                .get(&root)
                .ok_or("exchange root description missing")?,
        ));
        // Retained old nested packs can have children. Never emit a nested
        // ViewContents before the corresponding container has been created.
        let mut pending = vec![root];
        while let Some(parent) = pending.pop() {
            let Some(items) = self.children.get(&parent) else {
                continue;
            };
            steps.push(P::Event(InventoryEvent::ViewContents {
                container_id: parent.0,
                items,
            }));
            for item in items {
                let id = EntityId(item.object_id);
                steps.push(P::Create(
                    self.objects
                        .get(&id)
                        .ok_or("exchange child description missing")?,
                ));
                if self.children.contains_key(&id) {
                    pending.push(id);
                }
            }
        }
        Ok(())
    }
}
