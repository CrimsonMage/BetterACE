//! Freeze one retained native PVE proposal into exact item snapshots and an
//! immutable simulation admission. Asset and SQL work stays off the owner tick.
use super::*;
use bace_persistence::{DurableItemPlace, LocatedSnapshot, StoredAggregate};
use bace_storage_codec::{EntitySaveV1, PackKey, PackLookup};
use sha2::{Digest, Sha256};

mod corpse;
#[cfg(test)]
mod tests;

pub(super) struct Prepared {
    pub operation: bace_persistence::PlacementOperation,
    pub allegiance: Option<bace_persistence::AllegianceOperation>,
    pub forest: bace_simulation::PreparedWorldRegionItems,
    pub sources: Vec<crate::region_unload_saves::RegionItemSource>,
    pub visibility: Vec<crate::visibility_assets::PreparedVisibilityObject>,
    pub loot: Arc<FrozenLoot>,
    receipt_marker: Option<EntityId>,
}
pub(super) type FrozenPlacement = (
    bace_persistence::PlacementOperation,
    Option<bace_persistence::AllegianceOperation>,
);
impl Prepared {
    pub(super) fn join_rewards(
        &mut self,
        (mut operation, allegiance): FrozenPlacement,
    ) -> Result<(), String> {
        let marker = self.receipt_marker.map(|id| id.0);
        let loot_matches = self.operation.operation_id == operation.operation_id
            && self
                .operation
                .changes
                .iter()
                .all(|change| operation.changes.contains(change))
            && self
                .operation
                .snapshots
                .iter()
                .filter(|row| Some(row.object_id) != marker)
                .all(|row| operation.snapshots.contains(row));
        if !loot_matches || marker.is_some_and(|id| operation.participants.contains(&id)) {
            return Err("PVE reward join changed staged loot".into());
        }
        if let Some(marker) = marker {
            let receipt = self
                .operation
                .snapshots
                .iter()
                .find(|row| row.object_id == marker)
                .ok_or("PVE admitted marker snapshot missing")?;
            operation.snapshots.push(receipt.clone());
            operation.participants.push(marker);
            operation.participants.sort_unstable();
        }
        if operation.snapshots.len() > 1024 || operation.participants.len() > 1024 {
            return Err("PVE death receipt participant bound".into());
        }
        self.operation = operation;
        self.allegiance = allegiance;
        Ok(())
    }
}
pub(super) struct Completion {
    pub ids: Vec<EntityId>,
    pub result: Result<Prepared, String>,
}
pub(super) struct Input {
    pub proposal: bace_simulation::DeathProposal,
    pub ids: Vec<EntityId>,
    pub victim_appearance: Option<Arc<bace_wire::ObjectDescription>>,
    pub generation: Arc<bace_storage_codec::PackGeneration>,
    pub region: Arc<crate::region_activation::PreparedRegionActivation>,
    pub manifest: crate::region_activation::RegionAssetManifest,
    pub epoch: u64,
    pub unix_seconds: i64,
    pub tick: u64,
    pub rewards: RewardInput,
}
pub(super) struct RewardInput {
    pub epoch: u64,
    pub players: Vec<crate::death_saves::DeathPlayer>,
    pub item_baselines: BTreeMap<EntityId, Vec<crate::game_inventory::FrozenInventoryItem>>,
    pub leases: Vec<bace_persistence::CharacterLease>,
    pub social_before: Option<(
        Vec<bace_persistence::StoredAllegiance>,
        Vec<bace_persistence::StoredAllegiance>,
    )>,
}
pub(super) async fn prepare(store: bace_db_sqlite::SqliteStore, mut input: Input) -> Completion {
    if let Err(error) = load_reward_leases(&store, &input.proposal, &mut input.rewards).await {
        return Completion {
            ids: input.ids,
            result: Err(error),
        };
    }
    // The journal records the semantic receipt. A death with no world rows
    // still needs one invisible legacy snapshot for placement admission.
    let count = death_world_id_count(&input.proposal).max(1);
    if input.ids.is_empty() {
        let count = match u16::try_from(count) {
            Ok(count) => count,
            Err(_) => {
                return Completion {
                    ids: input.ids,
                    result: Err("PVE identity count".into()),
                };
            }
        };
        match store.allocate_dynamic_ids(count).await {
            Ok(ids) if ids.len() == usize::from(count) => {
                input.ids = ids.into_iter().map(EntityId).collect();
            }
            Ok(_) => {
                return Completion {
                    ids: input.ids,
                    result: Err("PVE identity allocation count".into()),
                };
            }
            Err(error) => {
                return Completion {
                    ids: input.ids,
                    result: Err(error.to_string()),
                };
            }
        }
    }
    let ids = input.ids.clone();
    let result = tokio::task::spawn_blocking(move || prepare_blocking(input))
        .await
        .map_err(|e| e.to_string())
        .and_then(|result| result);
    Completion { ids, result }
}
pub(super) fn death_world_id_count(proposal: &DeathProposal) -> usize {
    proposal.drops.len() + usize::from(!proposal.no_corpse)
}

fn prepare_blocking(mut input: Input) -> Result<Prepared, String> {
    scope_death_receipt(&mut input.proposal, input.epoch)?;
    let created = u64::try_from(input.unix_seconds)
        .ok()
        .and_then(|s| s.checked_mul(1000))
        .ok_or("PVE item creation clock")?;
    stamp_new_loot(&mut input.proposal, created);
    let proposal = &input.proposal;
    let native = proposal
        .native
        .as_ref()
        .ok_or("non-native PVE death unsupported")?;
    let world_id_count = death_world_id_count(proposal);
    if input.ids.len() != world_id_count.max(1)
        || input.ids.iter().any(|id| id.0 < 0x8000_0000)
        || input
            .ids
            .iter()
            .copied()
            .collect::<std::collections::BTreeSet<_>>()
            .len()
            != input.ids.len()
    {
        return Err("PVE frozen identity partition".into());
    }
    let lookup = |generation: &bace_storage_codec::PackGeneration,
                  id|
     -> Result<bace_content::WeenieV1, String> {
        let PackLookup::Record(record) = generation
            .lookup(PackKey {
                namespace: 1,
                id: u64::from(id),
            })
            .map_err(|e| e.to_string())?
        else {
            return Err(format!("accepted PVE template {id} missing"));
        };
        let source = bace_content_tools::decode(record.bytes()).map_err(|e| e.to_string())?;
        if source.weenie_id != id {
            return Err("accepted PVE template identity".into());
        }
        Ok(source)
    };
    let mut at = 0;
    let corpse = if proposal.no_corpse {
        None
    } else {
        let id = input.ids[at];
        at += 1;
        let appearance = input
            .victim_appearance
            .as_deref()
            .ok_or("PVE victim appearance missing")?;
        let victim = lookup(&input.region.generation, appearance.game.class_id)?;
        let mut state = lookup(&input.generation, proposal.corpse_template)?;
        corpse::freeze_appearance(&mut state, appearance, &victim)?;
        bace_inventory::lifespan::stamp_new(&mut state, created);
        Some(EntitySaveV1 {
            object_id: id.0,
            template_revision: input.generation.revision(),
            mutation_revision: 1,
            state,
        })
    };
    let mut items = Vec::with_capacity(proposal.drops.len());
    for (index, drop) in proposal.drops.iter().enumerate() {
        let source = if let Some(rows) = &native.source_items {
            rows.get(index)
                .filter(|row| row.weenie_id == drop.template)
                .ok_or("PVE exact selected source item missing")?
                .clone()
        } else {
            let mut template = lookup(&input.generation, drop.template)?;
            bace_inventory::lifespan::stamp_new(&mut template, created);
            template
        };
        items.push(EntitySaveV1 {
            object_id: input.ids[at].0,
            template_revision: input.generation.revision(),
            mutation_revision: 1,
            state: source,
        });
        at += 1;
    }
    let expires_at = input
        .unix_seconds
        .checked_add(
            i64::try_from(proposal.corpse_decay_ticks.div_ceil(30))
                .map_err(|_| "PVE decay overflow")?,
        )
        .ok_or("PVE expiry overflow")?;
    let loot = Arc::new(FrozenLoot {
        created,
        corpse,
        items,
        expires_at,
    });
    let (mut operation, allegiance) = freeze_placement(proposal, &loot, &input.rewards)?;
    if at != world_id_count {
        return Err("PVE world identity partition".into());
    }
    let receipt_marker = input.ids.get(world_id_count).copied();
    if let Some(marker) = receipt_marker {
        attach_death_receipt(&mut operation, proposal, marker, input.epoch)?;
    }
    if operation.snapshots.len() > 1024 || operation.participants.len() > 1024 {
        return Err("PVE death receipt participant bound".into());
    }
    let mut snapshots = Vec::new();
    for change in &operation.changes {
        if !input.ids[..world_id_count].contains(&EntityId(change.item)) {
            // Shared item-XP placements belong to the player's inventory owner,
            // not the new corpse or NoCorpse world forest.
            continue;
        }
        let snapshot = operation
            .snapshots
            .iter()
            .find(|snapshot| snapshot.object_id == change.item)
            .ok_or("PVE placement snapshot missing")?;
        let depth = match change.destination {
            DurableItemPlace::World { .. } => 0,
            DurableItemPlace::Contained { .. } => 1,
            DurableItemPlace::Removed => return Err("removed PVE item".into()),
        };
        snapshots.push(LocatedSnapshot {
            aggregate: StoredAggregate {
                object_id: snapshot.object_id,
                persisted_version: snapshot.expected_version + 1,
                bytes: snapshot.bytes.clone(),
            },
            placement: change.destination,
            depth,
        });
    }
    let mut assets = crate::region_activation::VerifiedRegionAssets::open(&input.manifest)?;
    let spells = assets.prepare_world_spell_table()?;
    let (forest, indexed) = crate::region_service::world_items::prepare_live_death(
        &snapshots,
        &input.region,
        &mut assets,
        &spells,
        crate::region_service::world_items::WorldItemRestoreClock {
            epoch: input.epoch,
            unix_seconds: input.unix_seconds,
            tick: input.tick,
        },
        proposal.no_corpse.then_some(proposal.victim),
    )?;
    let sources = snapshots
        .iter()
        .map(|snapshot| {
            indexed
                .get(&snapshot.aggregate.object_id)
                .cloned()
                .ok_or("PVE prepared source missing".to_string())
        })
        .collect::<Result<Vec<_>, _>>()?;
    let visibility = if forest.roots.is_empty() {
        Vec::new()
    } else {
        let rows = forest
            .roots
            .iter()
            .map(|root| {
                let source = indexed
                    .get(&root.entity.0)
                    .ok_or("PVE visible root source absent")?;
                Ok(crate::visibility_assets::VisibilitySource {
                    entity: root.entity,
                    incarnation: proposal.operation,
                    revision: u64::try_from(source.item.persisted_version)
                        .map_err(|_| "PVE visible source version")?,
                    source: &source.item.entity.state,
                    equipment: Vec::new(),
                    missile_combat: false,
                })
            })
            .collect::<Result<Vec<_>, &str>>()?;
        assets.prepare_visibility_sources(rows)?
    };
    Ok(Prepared {
        operation,
        allegiance,
        forest,
        sources,
        visibility,
        loot,
        receipt_marker,
    })
}

// Exact native sources are compared with the frozen rows on both the
// staging and reward writes. Stamp the persistence copy at the same instant
// on each pass. Transferred creature equipment already has a clock.
fn stamp_new_loot(proposal: &mut DeathProposal, created: u64) {
    if let Some(items) = proposal
        .native
        .as_mut()
        .and_then(|native| native.source_items.as_mut())
    {
        for item in items {
            if !item.properties.ints.iter().any(|p| p.id == 98) {
                bace_inventory::lifespan::stamp_new(item, created);
            }
        }
    }
}

pub(super) struct FrozenLoot {
    created: u64,
    corpse: Option<EntitySaveV1>,
    items: Vec<EntitySaveV1>,
    expires_at: i64,
}

/// Generator occurrences may restart with the same loot stream seed. Scope
/// only the persistence copy to the accepted death and durable world epoch.
fn scope_death_receipt(proposal: &mut DeathProposal, epoch: u64) -> Result<(), String> {
    let native = proposal
        .native
        .as_mut()
        .ok_or("PVE death context missing")?;
    if native.event_id == [0; 16] || epoch == 0 || proposal.operation == 0 || proposal.victim.0 == 0
    {
        return Err("PVE death receipt source identity".into());
    }
    let mut hash = Sha256::new();
    hash.update(b"BetterACE.PveDeathReceipt.v1\0");
    hash.update(epoch.to_le_bytes());
    hash.update(proposal.operation.to_le_bytes());
    hash.update(proposal.victim.0.to_le_bytes());
    hash.update(native.event_id);
    native.event_id.copy_from_slice(&hash.finalize()[..16]);
    Ok(())
}

fn attach_death_receipt(
    operation: &mut bace_persistence::PlacementOperation,
    proposal: &DeathProposal,
    marker: EntityId,
    epoch: u64,
) -> Result<(), String> {
    let native = proposal
        .native
        .as_ref()
        .ok_or("PVE death context missing")?;
    let position = proposal
        .position
        .clone()
        .ok_or("PVE accepted death pose missing")?;
    operation.snapshots.push(bace_persistence::SaveSnapshot {
        object_id: marker.0,
        mutation_revision: 1,
        expected_version: 0,
        bytes: bace_storage_codec::PveDeathReceiptV1 {
            marker_object_id: marker.0,
            event_id: native.event_id,
            victim_object_id: proposal.victim.0,
            position,
            world_epoch: epoch,
            killed: true,
        }
        .encode()
        .map_err(|e| e.to_string())?,
    });
    operation.participants.push(marker.0);
    operation.participants.sort_unstable();
    operation.participants.dedup();
    Ok(())
}

async fn load_reward_leases(
    store: &bace_db_sqlite::SqliteStore,
    proposal: &DeathProposal,
    input: &mut RewardInput,
) -> Result<(), String> {
    if let Some(ticket) = &proposal.social {
        let participants = crate::allegiance_service::AllegianceService::participants(ticket);
        let leases = store
            .character_leases(&participants)
            .await
            .map_err(|error| error.to_string())?;
        if !leases
            .iter()
            .map(|lease| lease.character_id)
            .eq(participants)
        {
            return Err("PVE allegiance participant lease mismatch".into());
        }
        input.leases = leases;
    }
    Ok(())
}

pub(super) async fn freeze_rewards(
    store: bace_db_sqlite::SqliteStore,
    mut proposal: DeathProposal,
    loot: Arc<FrozenLoot>,
    mut input: RewardInput,
) -> Result<FrozenPlacement, String> {
    scope_death_receipt(&mut proposal, input.epoch)?;
    load_reward_leases(&store, &proposal, &mut input).await?;
    tokio::task::spawn_blocking(move || {
        stamp_new_loot(&mut proposal, loot.created);
        freeze_placement(&proposal, &loot, &input)
    })
    .await
    .map_err(|error| error.to_string())?
}

fn freeze_placement(
    proposal: &DeathProposal,
    loot: &FrozenLoot,
    input: &RewardInput,
) -> Result<FrozenPlacement, String> {
    let position = proposal
        .position
        .as_ref()
        .ok_or("PVE accepted death pose missing")?;
    let mut operation = if let Some(corpse) = loot.corpse.clone() {
        let freeze = if proposal.awaiting_loot_stage {
            crate::death_saves::freeze_native_death_for_staging
        } else {
            crate::death_saves::freeze_native_death
        };
        freeze(crate::death_saves::DeathFreezeInput {
            proposal,
            corpse,
            position: position.clone(),
            expires_at: loot.expires_at,
            items: &loot.items,
            players: &input.players,
            leases: &input.leases,
        })
    } else {
        let freeze = if proposal.awaiting_loot_stage {
            crate::death_saves::freeze_native_no_corpse_for_staging
        } else {
            crate::death_saves::freeze_native_no_corpse_death
        };
        freeze(crate::death_saves::NoCorpseFreezeInput {
            proposal,
            position: position.clone(),
            items: &loot.items,
            players: &input.players,
            leases: &input.leases,
            olthoi_killer: proposal.olthoi_killer,
        })
    }
    .map_err(|e| e.to_string())?;
    let allegiance = if let Some(ticket) = &proposal.social {
        let (nodes, metadata) = input
            .social_before
            .as_ref()
            .ok_or("PVE allegiance before-image missing")?;
        let mut item_operations = Vec::new();
        for (reward, inventory) in &ticket.item_experience {
            let Some(inventory) = inventory else { continue };
            let items = input
                .item_baselines
                .get(&reward.actor)
                .ok_or("PVE item reward baseline absent")?;
            let vitae = ticket
                .vitae
                .iter()
                .find(|patch| patch.actor == reward.actor)
                .map(|patch| &patch.registry);
            let frozen = crate::item_experience::freeze_item_experience_with_vitae(
                crate::game_inventory::InventoryFreezeInput {
                    operation_id: &operation.operation_id,
                    proposal: &inventory.proposal,
                    items,
                    other_snapshots: &operation.snapshots,
                    leases: &input.leases,
                    storage_views: &[],
                    admitted_positions: &BTreeMap::new(),
                },
                reward,
                inventory,
                vitae,
            )
            .map_err(|e| e.to_string())?;
            item_operations.push((inventory.operation, frozen));
        }
        operation = crate::item_reward_join::join_allegiance_item_operations(
            operation,
            ticket,
            &item_operations,
        )
        .map_err(|e| e.to_string())?;
        let mut allegiance = crate::allegiance_saves::freeze_allegiance(
            crate::allegiance_saves::AllegianceFreezeInput {
                world_epoch: input.epoch,
                operation: ticket.operation,
                patch: &ticket.patch,
                stored_nodes: nodes,
                stored_metadata: metadata,
                players: &[],
                leases: &input.leases,
            },
        )
        .map_err(|e| e.to_string())?;
        allegiance.operation_id = operation.operation_id.clone();
        operation
            .participants
            .extend(allegiance.nodes.iter().map(|row| row.character));
        operation
            .participants
            .extend(allegiance.metadata.iter().map(|row| row.character));
        operation.participants.sort_unstable();
        operation.participants.dedup();
        Some(allegiance)
    } else {
        None
    };
    // A zero-credit participant can still fence the death with its lease.
    // Rewriting its unchanged revision conflicts with the same revision
    // already queued for a routine save. Keep that exact save with its owner.
    let unchanged_players: std::collections::BTreeSet<_> = proposal
        .experience_state
        .iter()
        .filter(|(_, credit)| credit.before_revision == credit.after_revision)
        .map(|(actor, _)| actor.0)
        .collect();
    operation
        .snapshots
        .retain(|snapshot| !unchanged_players.contains(&snapshot.object_id));
    Ok((operation, allegiance))
}
