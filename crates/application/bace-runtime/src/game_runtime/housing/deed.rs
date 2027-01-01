//! ACE Player_Inventory.cs:3460–3472 and Player_House.cs:150–185,466–539.
//! Only the exact deed issued for the current tenure may release the house.
use super::*;
use crate::game_inventory::{FrozenInventoryItem, set};
use bace_content::WeenieV1;
use bace_storage_codec::ItemPlacementV2;

#[derive(Clone, Copy)]
pub(super) struct Offer {
    pub recipient: EntityId,
    pub item: EntityId,
}

// ACE 47edade3 Player_Inventory.cs:3397–3402,3419,3460. Leave explicit
// scripts and Olthoi refusals on the NPC path for approach and feedback.
fn needs_npc_handin(heritage: i32, target: &WeenieV1) -> bool {
    (crate::player_assets::olthoi_heritage(heritage) && source::int(target, 2) != 1)
        || target
            .properties
            .emotes
            .iter()
            .any(|e| matches!(e.category, 1 | 6) && e.weenie_class_id == Some(9549))
}

impl GameRuntime {
    /// Called after admission of the NPC source, before a generic Give owns
    /// any work. Explicit Give/Refuse scripts keep precedence.
    pub(in crate::game_runtime) fn give_housing_deed(
        &mut self,
        key: SessionKey,
        binding: CharacterBinding,
        sequence: u32,
        recipient: EntityId,
        item: EntityId,
        amount: u32,
    ) -> Option<inventory::InventoryIngress> {
        use inventory::InventoryIngress as I;
        let row = self
            .online_saves
            .inventory_baseline(binding.actor.0, item.0)?;
        if row.entity.state.weenie_id != 9549 {
            return None;
        }
        let target = self.npc.appraisal_source(recipient);
        let (player, _, _) = self.online_saves.baseline(binding.actor.0)?;
        if target
            .is_some_and(|t| needs_npc_handin(source::int(&player.player.entity.state, 188), t))
        {
            return None;
        }
        if self.housing.has_pending()
            || self
                .bootstrap
                .save_pressure
                .load(std::sync::atomic::Ordering::Acquire)
        {
            return Some(I::Blocked);
        }
        let admitted =
            amount == 1 && target.is_some() && self.visibility.service.knows(key, recipient);
        self.begin_housing(
            key,
            binding,
            sequence,
            Mode::Abandon(Some(Offer { recipient, item })),
        );
        if !admitted {
            let work = self.housing.pending.as_mut().expect("new deed request");
            work.phase = work.reject("unknown deed recipient or invalid amount".into());
        }
        Some(I::Accepted)
    }
}

pub(super) fn issue(deed: &mut WeenieV1, house: &bace_housing::HousingState) -> Result<(), String> {
    let owner = house.owner.ok_or("deed without purchase owner")?;
    let purchased = i32::try_from(house.purchased_at).map_err(|_| "deed purchase time range")?;
    if !is_deed(deed) || purchased <= 0 {
        return Err("invalid housing deed or purchase time".into());
    }
    set(&mut deed.properties.instance_ids, 32, owner.0);
    set(&mut deed.properties.instance_ids, 33, house.house.0);
    set(&mut deed.properties.ints, 199, purchased);
    Ok(())
}

fn is_deed(state: &WeenieV1) -> bool {
    state.weenie_id == 9549
        && state.weenie_type == 54
        && source::int(state, 114) == 2
        && source::int(state, 33) == 1
}

/// Unbound older deeds and deeds of other tenures are deliberately left alone.
/// The owner's explicit command remains available without a usable deed.
pub(super) fn current(
    rows: &[FrozenInventoryItem],
    actor: EntityId,
    house: &bace_housing::HousingState,
    offered: Option<Offer>,
) -> Result<Option<EntityId>, String> {
    let mut candidate = None;
    for row in rows {
        let state = &row.entity.state;
        let iid = |id| {
            state
                .properties
                .instance_ids
                .iter()
                .find(|p| p.id == id)
                .map(|p| p.value)
        };
        if !is_deed(state)
            || !matches!(
                row.placement,
                Some(ItemPlacementV2::Contained { equipped: 0, .. })
            )
            || house.owner != Some(actor)
            || iid(32) != Some(actor.0)
            || iid(33) != Some(house.house.0)
            || house.purchased_at <= 0
            || i64::from(source::int(state, 199)) != house.purchased_at
        {
            continue;
        }
        if candidate.replace(EntityId(row.entity.object_id)).is_some() {
            return Err("ambiguous current housing deed".into());
        }
    }
    if offered.is_some_and(|offer| candidate != Some(offer.item)) {
        return Err("offered deed is not the current dwelling's deed".into());
    }
    Ok(candidate)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn deed_cowering_and_scripts_take_precedence_over_abandonment() {
        let mut target = WeenieV1 {
            schema_version: 1,
            weenie_id: 1,
            class_name: "recipient".into(),
            weenie_type: 10,
            last_modified: None,
            properties: Default::default(),
        };
        assert!(needs_npc_handin(12, &target));
        set(&mut target.properties.ints, 2, 31);
        assert!(needs_npc_handin(13, &target));
        assert!(!needs_npc_handin(14, &target));
        set(&mut target.properties.ints, 2, 1);
        assert!(!needs_npc_handin(12, &target));
        target.properties.emotes.push(bace_content::Emote {
            category: 6,
            weenie_class_id: Some(9549),
            ..Default::default()
        });
        assert!(needs_npc_handin(12, &target));
        assert!(needs_npc_handin(1, &target));
    }
}
