//! Exact cold-input evidence for a new unreserved equipment capture.
use super::*;
use bace_motion::SourceMotionState;
use bace_simulation::{PreparedEquipmentEffectInputs, PreparedItemExperience};
use bace_storage_codec::{ItemSaveV3, ItemSaveV4, PlayerSaveV6};

#[cfg(test)]
mod tests;

#[derive(PartialEq)]
pub(super) struct Evidence {
    pub(super) avatar: AvatarKey,
    clothing_base: Option<u32>,
    pub(super) items: Vec<ItemSaveV4>,
    pub(super) experience: Vec<PreparedItemExperience>,
    pub(super) stance: Option<SourceMotionState>,
}

impl Evidence {
    pub(super) fn restamp(
        &self,
        current: &Self,
        revision: u64,
        effects: &mut PreparedEquipmentEffectInputs,
    ) -> bool {
        if self != current || revision == 0 {
            return false;
        }
        effects.before_revision = revision;
        true
    }
}

impl GameRuntime {
    pub(super) fn equipment_preparation_sources(
        &self,
        request: InventoryRequest,
        snapshot: &PlayerReadSnapshot,
        unix: u64,
        ground: Option<&crate::game_inventory::FrozenInventoryItem>,
    ) -> Result<(PlayerSaveV6, Evidence), String> {
        let baseline = self
            .online_saves
            .baseline(snapshot.binding().actor.0)
            .ok_or("equipment baseline missing")?
            .0;
        let player = crate::player_saves::freeze_player_snapshot(baseline, snapshot, unix)
            .map_err(|error| error.to_string())?;
        let source = &player.player.entity.state;
        let avatar = AvatarKey::from_source(
            source,
            self.bootstrap.pack.generation.revision(),
            &self.bootstrap.assets.portal_sha256,
        )?;
        let clothing_base = source
            .properties
            .data_ids
            .iter()
            .find(|property| property.id == 7)
            .map(|property| property.value);
        let requested = item_id(request);
        let mut items = self.online_saves.captured_inventory_baselines(snapshot)?
            .into_iter()
            .filter(|item| {
                item.entity.object_id == requested.0
                    || matches!(item.placement, Some(ItemPlacementV2::Contained { equipped, .. }) if equipped != 0)
            })
            .map(|item| Ok(ItemSaveV4 {
                previous: ItemSaveV3 {
                    previous: ItemSaveV2 {
                        entity: item.entity,
                        placement: item.placement.ok_or("equipment item placement missing")?,
                    },
                    enchantments: item.enchantments,
                },
                construction: item.construction,
            }))
            .collect::<Result<Vec<_>, String>>()?;
        if let Some(source) = ground {
            items.push(ItemSaveV4 {
                previous: ItemSaveV3 {
                    previous: ItemSaveV2 {
                        entity: source.entity.clone(),
                        placement: source
                            .placement
                            .clone()
                            .ok_or("missing ground equipment position")?,
                    },
                    enchantments: source.enchantments.clone(),
                },
                construction: source.construction.clone(),
            });
        }
        let experience = snapshot
            .item_experience()
            .iter()
            .filter(|experience| {
                items
                    .iter()
                    .any(|item| item.entity.object_id == experience.item.0)
            })
            .cloned()
            .collect();
        let before_location = items
            .iter()
            .find(|item| item.entity.object_id == requested.0)
            .and_then(|item| match item.placement {
                ItemPlacementV2::Contained { equipped, .. } => Some(equipped),
                ItemPlacementV2::World(_) if ground.is_some() => Some(0),
                _ => None,
            })
            .ok_or("equipment source placement missing")?;
        let needs_transition = snapshot.combat_mode().is_some_and(|mode| mode != 1)
            && matches!(request, InventoryRequest::Move { .. })
            && matches!(
                before_location,
                0x100000 | 0x200000 | 0x400000 | 0x1000000 | 0x2000000
            );
        let stance = if needs_transition {
            let state = snapshot
                .entry_motion()
                .ok_or("equipment accepted motion missing")?;
            (state.style != 0x8000_003c).then_some(state)
        } else {
            None
        };
        Ok((
            player,
            Evidence {
                avatar,
                clothing_base,
                items,
                experience,
                stance,
            },
        ))
    }
}
