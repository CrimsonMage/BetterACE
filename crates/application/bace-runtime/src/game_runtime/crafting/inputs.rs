//! Build only from a single accepted capture and preserved durable metadata.
use super::*;
use bace_crafting::{ChanceInput, CraftContext, PropertyKey, PropertyKind, PropertyValue};
use bace_storage_codec::{ItemSaveV2, ItemSaveV4};
pub(super) fn items(
    online: &OnlinePlayerSaveService,
    snapshot: &bace_simulation::PlayerReadSnapshot,
    source: u32,
    target: u32,
) -> Result<Option<(ItemSaveV4, ItemSaveV4)>, String> {
    let all = online.captured_inventory_baselines(snapshot)?;
    let find = |id| all.iter().find(|r| r.entity.object_id == id);
    let (Some(source), Some(target)) = (find(source), find(target)) else {
        return Ok(None);
    };
    let get = |row: &crate::game_inventory::FrozenInventoryItem| -> Result<ItemSaveV4, String> {
        Ok(bace_storage_codec::ItemSaveV4 {
            previous: bace_storage_codec::ItemSaveV3 {
                previous: ItemSaveV2 {
                    entity: row.entity.clone(),
                    placement: row.placement.clone().ok_or("crafting placement missing")?,
                },
                enchantments: row.enchantments.clone(),
            },
            construction: row.construction.clone(),
        })
    };
    Ok(Some((get(source)?, get(target)?)))
}
// Characters without a committed rare roll have no persisted rare stream yet.
// Use its stable, keyed bootstrap identity without incrementing either ordinal.
pub(super) fn character_identity(
    root: &bace_random::RandomRoot,
    actor: u32,
    rare: Option<bace_gameplay_api::CharacterRareState>,
) -> Result<[u8; 16], String> {
    match rare {
        Some(state) if state.character == actor && state.random_identity != [0; 16] => {
            Ok(state.random_identity)
        }
        Some(_) => Err("crafting random identity mismatch".into()),
        None => root
            .character_identity(actor)
            .map_err(|e| format!("crafting bootstrap identity: {e:?}")),
    }
}

pub(super) fn build(
    snapshot: &bace_simulation::PlayerReadSnapshot,
    saved: &bace_storage_codec::PlayerSaveV6,
    source: &ItemSaveV4,
    target: &ItemSaveV4,
    native: &bace_crafting::NativeRecipe,
    operation: [u8; 16],
    character_random_id: [u8; 16],
) -> Result<TinkerCommandInput, String> {
    let source = crate::crafting_saves::craft_item_snapshot(source, snapshot.binding().actor.0)
        .map_err(|e| e.to_string())?;
    let target = crate::crafting_saves::craft_item_snapshot(target, snapshot.binding().actor.0)
        .map_err(|e| e.to_string())?;
    let skill = snapshot
        .skill_values()
        .iter()
        .find(|s| s.skill == native.source.skill);
    let keyring = native.recipe.keyring.is_some();
    if native.recipe.has_difficulty() && skill.is_none() {
        return Err("authoritative crafting skill projection missing".into());
    }
    let properties =
        crate::crafting_saves::crafting_properties(&saved.player.entity.state.properties);
    let integer = |id| match properties.get(&PropertyKey {
        kind: PropertyKind::Int,
        id,
    }) {
        Some(PropertyValue::Int(v)) => {
            u32::try_from(*v).map_err(|_| "negative crafting augmentation".to_string())
        }
        _ => Ok(0),
    };
    let material = match source.properties.get(&PropertyKey {
        kind: PropertyKind::Int,
        id: 131,
    }) {
        Some(PropertyValue::Int(v)) => {
            u32::try_from(*v).map_err(|_| "negative crafting material")?
        }
        _ => 0,
    };
    let workmanship = |item: &bace_crafting::CraftItem| -> Result<f32, String> {
        let int = |id, default| match item.properties.get(&PropertyKey {
            kind: PropertyKind::Int,
            id,
        }) {
            Some(PropertyValue::Int(v)) => *v,
            _ => default,
        };
        let n = int(170, 1);
        if n <= 0 {
            return Err("invalid source workmanship item count".into());
        }
        let result = int(105, 0) as f32 / n as f32;
        if !(1.0..=10.0).contains(&result) {
            return Err(
                "legacy workmanship repair requires a separate durable item correction".into(),
            );
        }
        Ok(result)
    };
    let non_tinker = !native.recipe.is_tinkering();
    let chance = ChanceInput {
        skill: skill.map_or(0, |s| s.current),
        trained: skill.is_some_and(|skill| {
            matches!(
                skill.advancement,
                bace_gameplay_api::SkillAdvancement::Trained
                    | bace_gameplay_api::SkillAdvancement::Specialized
            )
        }),
        lum_craft: if keyring { 0 } else { integer(343)? },
        tool_workmanship: if non_tinker {
            0.
        } else {
            workmanship(&source)?
        },
        target_workmanship: if non_tinker {
            0.
        } else {
            workmanship(&target)?
        },
        material,
        times_tinkered: target.times_tinkered,
        imbue: native.source.salvage_type == 2,
        imbue_augmentation: !non_tinker && integer(236)? > 0,
        foolproof: !non_tinker
            && bace_crafting::is_foolproof_tinker(source_template(source.id, snapshot)?),
    };
    Ok(TinkerCommandInput {
        context: CraftContext {
            actor: snapshot.binding().actor.0,
            actor_revision: snapshot.character().progression().revision(),
            character_random_id,
            operation_id: operation,
            busy: false,
            peace_mode: snapshot.combat_mode() == Some(1),
            chance,
            properties,
        },
        source,
        target,
        recipe: Arc::new(native.recipe.clone()),
    })
}
fn source_template(id: u32, snapshot: &bace_simulation::PlayerReadSnapshot) -> Result<u32, String> {
    snapshot
        .items()
        .iter()
        .find(|i| i.id.0 == id)
        .map(|i| i.template)
        .ok_or("crafting source identity missing".into())
}
