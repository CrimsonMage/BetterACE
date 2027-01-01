//! Cold preparation for an inspected physical operation. Source rows remain
//! immutable, and simulation revalidates the inspection before motion admission.
use super::*;
use crate::{
    game_inventory::FrozenInventoryItem,
    region_activation::{RegionAssetManifest, VerifiedRegionAssets},
    stack_factory::prepare_instance_split,
};
use bace_content::WeenieV1;
use bace_inventory::{ItemPlace, StackSplitPreparation};
use bace_simulation::{InventoryInspection, InventoryLivePrepared};
use bace_storage_codec::{PackGeneration, PackKey, PackLookup};

pub(super) struct Inspection {
    pub evidence: InventoryInspection,
    pub goto_draw: f64,
    pub speech_draw: f64,
    pub spells: Arc<BTreeMap<u32, bace_content::SpellRowV1>>,
}

pub(super) async fn prepare(
    store: bace_db_sqlite::SqliteStore,
    generation: Arc<PackGeneration>,
    manifest: RegionAssetManifest,
    actor: WeenieV1,
    Inspection {
        evidence,
        goto_draw,
        speech_draw,
        spells,
    }: Inspection,
    mut metadata: BTreeMap<u32, FrozenInventoryItem>,
    owned: std::collections::BTreeSet<u32>,
) -> Result<cold::Prepared, String> {
    let mut bytes = 0usize;
    for item in &evidence.rows {
        if let std::collections::btree_map::Entry::Vacant(entry) = metadata.entry(item.id.0) {
            let row = store
                .load(item.id.0)
                .await
                .map_err(|e| e.to_string())?
                .ok_or("world inventory source metadata missing")?;
            bytes = bytes
                .checked_add(row.bytes.len())
                .ok_or("inventory metadata byte overflow")?;
            if bytes > 64 * 1024 * 1024 {
                return Err("inventory metadata byte capacity".into());
            }
            entry.insert(
                FrozenInventoryItem::decode(&row.bytes, None, row.persisted_version)
                    .map_err(|e| e.to_string())?,
            );
        }
        let row = &metadata[&item.id.0];
        if row.entity.object_id != item.id.0
            || row.entity.state.weenie_id != item.template
            || row.entity.mutation_revision > item.revision
        {
            return Err("inspected inventory source fence mismatch".into());
        }
    }
    if let Some(target) = evidence.target
        && let Some(target_row) = metadata.get(&target.0)
        && matches!(target_row.entity.state.weenie_type, 56 | 57)
        && evidence.house_view.is_none_or(|v| {
            v.container.id != target || v.container.template != target_row.entity.state.weenie_id
        })
    {
        return Err("missing authorized housing container view".into());
    }
    let mut constructed_acquisition = false;
    for item in &evidence.rows {
        let source = metadata
            .get(&item.id.0)
            .ok_or("inspected constructed source metadata missing")?;
        let creature =
            crate::generator_preparation::is_creature_template(source.entity.state.weenie_type);
        match (creature, source.construction.as_ref()) {
            (true, Some(construction)) => {
                construction
                    .validate(item.id.0, source.entity.state.weenie_type)
                    .map_err(|error| format!("constructed source companion: {error}"))?;
                constructed_acquisition = true;
            }
            (true, None) => return Err("creature source lacks construction companion".into()),
            (false, Some(_)) => return Err("noncreature construction companion".into()),
            (false, None) => {}
        }
    }
    let split = matches!(
        evidence.request,
        InventoryRequest::SplitToContainer { .. }
            | InventoryRequest::SplitToWorld { .. }
            | InventoryRequest::SplitToWield { .. }
    );
    // ACE Player_Inventory.HandleActionStackableSplitToContainer rejects a
    // corpse destination. The inspected external root can instead be the
    // source of a pickup into the actor's accepted inventory.
    let destination_corpse = evidence.target_corpse
        && matches!(
            evidence.request,
            InventoryRequest::SplitToContainer {container,..}
                if container != evidence.context.actor && !owned.contains(&container.0)
        );
    if destination_corpse {
        return Err("corpse split destination".into());
    }
    let fresh_id = if split {
        let source = item_id(evidence.request);
        let item = evidence
            .rows
            .iter()
            .find(|i| i.id == source)
            .ok_or("inspected split source missing")?;
        let state = &metadata
            .get(&source.0)
            .ok_or("split source metadata missing")?
            .entity
            .state;
        cold::check_split_source(evidence.request, state, Some(item.stack))?;
        let ids = store
            .allocate_dynamic_ids(1)
            .await
            .map_err(|e| e.to_string())?;
        if ids.len() != 1 {
            return Err("split identity count".into());
        }
        Some(EntityId(ids[0]))
    } else {
        None
    };
    tokio::task::spawn_blocking(move || {
        let source = &metadata
            .get(&item_id(evidence.request).0)
            .ok_or("physical source metadata missing")?
            .entity
            .state;
        if let Some(view) = evidence.house_view
            && owned.contains(&item_id(evidence.request).0)
        {
            // Pinned HookType flags and Int151/152. The retail UI filters
            // placement targets, but a submitted target is still untrusted.
            let mask = |id| {
                source
                    .properties
                    .ints
                    .iter()
                    .find(|p| p.id == id)
                    .map_or(0, |p| p.value as u32)
            };
            if !view.container.kind.accepts_item(mask(151), mask(1)) {
                return Err("incompatible house hook".into());
            }
        }
        if source.properties.bools.iter().any(|p| p.id == 1 && p.value) {
            return Err("stuck inventory source".into());
        }
        let mut assets = VerifiedRegionAssets::open(&manifest)?;
        let avatar = assets.prepare_avatar_dat(&actor)?;
        let state = evidence.motion.unwrap_or(bace_motion::SourceMotionState {
            style: avatar.motions.default_style,
            substate: *avatar
                .motions
                .style_defaults
                .get(&avatar.motions.default_style)
                .ok_or("avatar default motion missing")?,
            speed: 1.,
        });
        let scale = actor
            .properties
            .floats
            .iter()
            .find(|p| p.id == 39)
            .map_or(1., |p| p.value as f32);
        let mut motions = BTreeMap::new();
        for motion in [0x40000018, 0x40000136, 0x40000137, 0x40000138, 0x40000139] {
            motions.insert(
                motion,
                crate::world_admission::prepare_motion_chain(
                    &avatar.motions,
                    &avatar.animations,
                    crate::world_admission::MotionChainRequest {
                        style: state.style,
                        current_motion: state.substate,
                        current_speed: state.speed,
                        action: motion,
                        action_speed: 1.,
                        scale,
                        modifiers: &[],
                    },
                )?,
            );
        }
        let mut authority = cold::authority(evidence.context.actor);
        authority.new_item = fresh_id;
        let mut request = InventoryPreparedRequest {
            context: evidence.context,
            request: evidence.request,
            authority,
            split: None,
            drop: None,
        };
        let mut fresh = None;
        if let Some(id) = fresh_id {
            let PackLookup::Record(record) = generation
                .lookup(PackKey {
                    namespace: 1,
                    id: u64::from(source.weenie_id),
                })
                .map_err(|e| e.to_string())?
            else {
                return Err("fresh accepted split template missing".into());
            };
            let template = bace_content_tools::decode(record.bytes()).map_err(|e| e.to_string())?;
            let (amount, place) = match evidence.request {
                InventoryRequest::SplitToWorld { amount, .. } => (amount, ItemPlace::World),
                InventoryRequest::SplitToContainer {
                    amount,
                    container,
                    placement,
                    ..
                } => (
                    amount,
                    ItemPlace::Contained {
                        container,
                        slot: u32::try_from(placement).map_err(|_| "negative split placement")?,
                        equipped: 0,
                    },
                ),
                _ => return Err("wield split requires prepared equipment transition".into()),
            };
            let prepared = prepare_instance_split(
                &template,
                source,
                generation.revision(),
                id,
                u32::try_from(amount).map_err(|_| "negative split amount")?,
                place,
                false,
            )?;
            request.split = Some(StackSplitPreparation {
                fresh: prepared.item.clone(),
                source_stackable: bace_loot::is_stackable(source.weenie_type),
                source_stuck: false,
                source_vendor: false,
                destination_corpse,
            });
            fresh = Some(prepared);
        }
        let drop_shape = if matches!(
            evidence.request,
            InventoryRequest::Drop { .. } | InventoryRequest::SplitToWorld { .. }
        ) {
            Some(
                assets
                    .prepare_template(fresh.as_ref().map_or(source, |f| &f.frozen.entity.state))?
                    .shape,
            )
        } else {
            None
        };
        let target = evidence.target.and_then(|id| metadata.get(&id.0));
        let use_radius = target
            .and_then(|t| t.entity.state.properties.floats.iter().find(|p| p.id == 54))
            .map_or(0.6, |p| p.value as f32);
        let use_radius = if state.style == 0x80000049 {
            f32::max(0., use_radius - 0.2)
        } else {
            use_radius
        };
        let sources: Vec<_> = metadata
            .values()
            .map(|r| &r.entity.state)
            .chain(fresh.as_ref().map(|f| &f.frozen.entity.state))
            .collect();
        let appearance = assets.prepare_entry_appearance(&sources)?;
        use bace_emotes::{ItemQuestProgram, ItemTrigger};
        let trigger = match evidence.request {
            InventoryRequest::Drop { .. } => Some(ItemTrigger::Drop),
            InventoryRequest::Move { item, .. } if evidence.target.is_some() => {
                Some(if owned.contains(&item.0) {
                    ItemTrigger::Drop
                } else {
                    ItemTrigger::Pickup
                })
            }
            _ => None,
        };
        let item_quests = trigger
            .and_then(|trigger| ItemQuestProgram::prepare_transition(source, trigger, goto_draw));
        let speech = if let Some(program) =
            trigger.and_then(|t| bace_emotes::ItemSpeech::select(source, t, speech_draw, goto_draw))
        {
            let cast =
                if let Some(bace_emotes::ItemContinuation::Cast(spell)) = program.continuation {
                    Some(crate::generator_enchantments::item_instant_cast(
                        evidence.context.actor,
                        item_id(evidence.request),
                        source,
                        &avatar.spells,
                        &spells,
                        spell,
                    )?)
                } else {
                    None
                };
            Some((program, cast))
        } else {
            None
        };
        let command = InventoryCommandKind::ProposeLive(Box::new(InventoryLivePrepared {
            speech,
            item_quests,
            evidence,
            request,
            motions,
            drop_shape,
            use_radius,
            constructed_acquisition,
        }));
        Ok(cold::Prepared {
            request: Some(command),
            fresh,
            appearance: Some(appearance),
            equipment_dat: None,
            external: metadata
                .into_iter()
                .filter_map(|(id, row)| (!owned.contains(&id)).then_some(row))
                .collect(),
        })
    })
    .await
    .map_err(|e| format!("inventory physical cold worker: {e}"))?
}
