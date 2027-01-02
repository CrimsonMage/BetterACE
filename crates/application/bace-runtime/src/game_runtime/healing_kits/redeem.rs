//! Pinned ACE OnUse -> optional DirectBroadcast -> Give -> DeleteSelf,
//! Gem OnUse -> Goto -> Give, and Gem.HandleUseCreateItem.
//! The grant is immutable from cold selection through delivery retries.
use super::*;
use crate::{
    game_inventory::FrozenInventoryItem,
    npc_items,
    region_activation::{RegionAssetManifest, VerifiedRegionAssets},
};
use bace_content::WeenieV1;
use bace_emotes::{NativeProgram, NativeTrigger};
use bace_inventory::{ActivationObject, ActivationRequirements, InventoryItem, ItemPlace};
use bace_simulation::ItemRewardKind;
#[cfg(test)]
mod tests;

pub(super) struct Reward {
    pub source: u32,
    pub kind: ItemRewardKind,
    pub item: InventoryItem,
    pub message: Option<String>,
    pub frozen: Arc<FrozenInventoryItem>,
    description: bace_wire::ObjectDescription,
}
impl Reward {
    pub(super) fn placed(
        &self,
        ticket: &HealingKitTicket,
    ) -> Result<(bace_wire::ObjectDescription, EntityId), String> {
        let change = ticket
            .inventory
            .as_ref()
            .and_then(|i| {
                i.proposal
                    .changes
                    .iter()
                    .find(|c| c.after.id == self.item.id && c.before.is_none())
            })
            .ok_or("reward receipt missing new item")?;
        let ItemPlace::Contained {
            container,
            equipped: 0,
            slot: 0,
        } = change.after.place
        else {
            return Err("invalid reward placement".into());
        };
        let mut description = self.description.clone();
        description.game.options.container = Some(container.0);
        Ok((description, container))
    }
}

pub(super) fn candidate(w: &WeenieV1) -> bool {
    has_create_item(w)
        || matches!(w.weenie_type, 38 | 44)
            && w.properties
                .emotes
                .iter()
                .any(|e| e.category == 7 && e.actions.iter().any(|a| matches!(a.r#type, 3 | 67)))
}

fn has_create_item(w: &WeenieV1) -> bool {
    w.weenie_type == 38 && w.properties.data_ids.iter().any(|p| p.id == 38)
}

// ACE Gem.HandleUseCreateItem, not an emote Give. Only immediate creations
// that fit one target object are admitted. The owner rechecks the live stack.
fn create_item(w: &WeenieV1, actor: EntityId) -> Option<(u32, u32)> {
    let p = &w.properties;
    let int = |id| p.ints.iter().find(|v| v.id == id).map(|v| v.value);
    let target = p.data_ids.iter().find(|v| v.id == 38)?.value;
    let count = u32::try_from(int(269).unwrap_or(1)).ok()?;
    if w.weenie_type != 38
        || w.weenie_id == 0
        || target == 0
        || !(1..=i32::MAX as u32).contains(&count)
        || int(16) != Some(8)
        || int(119) == Some(0)
        || int(83).unwrap_or(2) != 2
        || !(1..=int(11)?).contains(&int(12)?)
        || int(17).is_some()
        || int(349).is_some()
        || !p.emotes.is_empty()
        || p.bools.iter().any(|v| matches!(v.id, 63 | 108) && v.value)
        || p.data_ids.iter().any(|v| matches!(v.id, 23 | 27 | 28))
        || p.strings.iter().any(|v| v.id == 51)
        || p.instance_ids.iter().any(|v| v.id == 16 && v.value != 0)
        || p.floats.iter().any(|v| v.id == 167 && v.value != 0.)
        || !super::direct_gem_activation(w, actor, None)
    {
        return None;
    }
    Some((target, count))
}

fn select(w: &WeenieV1, draw: f64) -> Option<(u32, Option<String>)> {
    let p = &w.properties;
    let int = |id| p.ints.iter().find(|v| v.id == id).map(|v| v.value);
    let flag = |id| p.bools.iter().any(|v| v.id == id && v.value);
    let gem = w.weenie_type == 38;
    let object = if gem {
        ActivationObject::RestrictedOlthoi
    } else {
        ActivationObject::Ordinary
    };
    if !candidate(w)
        || w.weenie_id == 0
        || int(16) != Some(8)
        || int(119) == Some(0)
        || int(83).unwrap_or(2) != 2
        || int(11) != Some(1)
        || int(12) != Some(1)
        || !flag(90)
        || flag(63)
        || p.instance_ids.iter().any(|v| v.id == 16 && v.value != 0)
        || p.floats.iter().any(|v| v.id == 167 && v.value != 0.)
        || p.emotes.len() > 64
        || crate::player_assets::prepare_item_activation_requirements(w).ok()?
            != (ActivationRequirements {
                object,
                ..Default::default()
            })
        || (gem
            && (int(17).is_some()
                || int(349).is_some()
                || flag(108)
                || p.data_ids.iter().any(|v| matches!(v.id, 23 | 27 | 28 | 38))
                || p.strings.iter().any(|s| s.id == 51)))
    {
        return None;
    }
    let program = NativeProgram::prepare(p.emotes.clone(), Default::default()).ok()?;
    let row = |category, quest| {
        let trigger = NativeTrigger {
            category,
            quest,
            random: true,
            ..Default::default()
        };
        let i = program.select(&trigger, Some(draw)).ok()??;
        let row = &p.emotes[i];
        (row.style.is_none()
            && row.substyle.is_none()
            && row.min_health.is_none()
            && row.max_health.is_none()
            && row.vendor_type.is_none()
            && row.weenie_class_id.is_none()
            && row.actions.iter().all(|a| a.delay == 0.))
        .then_some(row)
    };
    let use_set = row(7, None)?;
    if use_set.quest.is_some() {
        return None;
    }
    let (give, message) = match use_set.actions.as_slice() {
        [give, delete] if !gem && delete.r#type == 77 => (give, None),
        [text, give, delete] if !gem && text.r#type == 18 && delete.r#type == 77 => {
            let message = text
                .message
                .as_ref()
                .filter(|m| !m.is_empty() && m.len() <= 1024 && !m.contains(['%', '\0']))?;
            (give, Some(message.clone()))
        }
        [goto] if gem && goto.r#type == 67 && use_set.probability == 1. => {
            let label = goto.message.as_ref().filter(|m| !m.is_empty())?;
            let [give] = row(32, Some(label.clone()))?.actions.as_slice() else {
                return None;
            };
            (give, None)
        }
        _ => return None,
    };
    if give.r#type != 3
        || give.stack_size.unwrap_or(1) != 1
        || give.try_to_bond == Some(true)
        || give.palette.unwrap_or(0) != 0
        || give.shade.unwrap_or(0.) != 0.
    {
        return None;
    }
    Some((give.weenie_class_id.filter(|v| *v != 0)?, message))
}

pub(super) async fn prepare(
    store: bace_db_sqlite::SqliteStore,
    generation: Arc<bace_storage_codec::PackGeneration>,
    manifest: RegionAssetManifest,
    actor: EntityId,
    source: WeenieV1,
    unix: u64,
) -> Result<Box<Reward>, String> {
    let template = source.weenie_id;
    let kind = if has_create_item(&source) {
        ItemRewardKind::UseCreateItem
    } else if source.weenie_type == 38 {
        ItemRewardKind::GemEmote
    } else {
        ItemRewardKind::ToolEmote
    };
    let (plan, message) = tokio::task::spawn_blocking(move || {
        let (target, count, message) = if kind == ItemRewardKind::UseCreateItem {
            let (target, count) = create_item(&source, actor).ok_or("unsupported gem creation")?;
            (target, count, None)
        } else {
            let mut random = [0u8; 8];
            OsRng
                .try_fill_bytes(&mut random)
                .map_err(|e| e.to_string())?;
            let draw = (u64::from_le_bytes(random) >> 11) as f64 / 9007199254740992.;
            let (target, message) = select(&source, draw).ok_or("unsupported item reward")?;
            (target, 1, message)
        };
        let mut plan = npc_items::plan(&generation, target, count, 0, 0.)?;
        if plan.roots != 1 {
            return Err("item reward requires multiple objects".into());
        }
        bace_inventory::lifespan::stamp_new(Arc::make_mut(&mut plan.template), unix);
        Ok::<_, String>((plan, message))
    })
    .await
    .map_err(|e| e.to_string())??;
    let ids = store
        .allocate_dynamic_ids(1)
        .await
        .map_err(|e| e.to_string())?;
    let [id] = ids.as_slice() else {
        return Err("reward allocation count".into());
    };
    let id = EntityId(*id);
    tokio::task::spawn_blocking(move || {
        let mut assets = VerifiedRegionAssets::open(&manifest)?;
        build(&mut assets, actor, template, kind, message, plan, id)
    })
    .await
    .map_err(|e| e.to_string())?
}

fn build(
    assets: &mut VerifiedRegionAssets,
    actor: EntityId,
    source: u32,
    kind: ItemRewardKind,
    message: Option<String>,
    plan: npc_items::NpcGivePlan,
    id: EntityId,
) -> Result<Box<Reward>, String> {
    let mut gift = npc_items::build(assets, actor, &plan, &[id])?;
    if !gift.containers.is_empty() || gift.items.len() != 1 || gift.frozen.len() != 1 {
        return Err("reward requires a single item".into());
    }
    Ok(Box::new(Reward {
        source,
        kind,
        message,
        item: gift.items.pop().ok_or("missing reward item")?,
        frozen: Arc::new(gift.frozen.pop().ok_or("missing reward baseline")?),
        description: gift
            .descriptions
            .remove(&id)
            .ok_or("missing reward appearance")?,
    }))
}
