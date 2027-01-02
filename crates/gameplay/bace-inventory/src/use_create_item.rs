//! Pinned ACE Gem.HandleUseCreateItem and Entity.ItemsToReceive.
//! Select a destination while the original gem is still in the pack. A
//! consumed wrapper cannot supply either free space or carrying capacity.
use crate::{InventoryItem, InventoryProposal, InventoryView, ItemChange, ItemPlace};
use bace_gameplay_api::InventoryRejection as Error;
use bace_types::EntityId;

/// One authored gift stack and one spent source unit, including the final
/// slot changes and revisions of all affected possessions.
pub fn propose_use_create_item(
    actor: EntityId,
    source: EntityId,
    reward: &InventoryItem,
    view: InventoryView<'_>,
) -> Result<InventoryProposal, Error> {
    if reward.is_container || reward.template == 0 {
        return Err(Error::InvalidState);
    }
    let gift = crate::propose_npc_grants(
        actor,
        std::slice::from_ref(reward),
        InventoryView {
            items: view.items,
            containers: view.containers,
        },
    );
    // ACE prioritizes the burden message if both checks failed. Only repeat
    // the bounded burden walk on a rejected placement.
    if matches!(gift, Err(Error::Capacity))
        && view
            .actor_burden(actor)?
            .checked_add(u64::from(reward.unit_burden) * u64::from(reward.stack))
            .ok_or(Error::Overflow)?
            > view.container(actor)?.burden_limit
    {
        return Err(Error::Burden);
    }
    let grant = gift?
        .changes
        .into_iter()
        .find(|c| c.before.is_none() && c.after.id == reward.id)
        .ok_or(Error::InvalidState)?;
    let before = view.item(source)?;
    if view.owner(before)? != Some(actor)
        || !matches!(before.place, ItemPlace::Contained { equipped: 0, .. })
    {
        return Err(Error::OwnershipMismatch);
    }
    if before.trade_reserved || before.active_pet || before.is_container || !before.quest_allowed {
        return Err(Error::Requirements);
    }
    let mut after = before.clone();
    after.stack = after.stack.checked_sub(1).ok_or(Error::InvalidCount)?;
    if after.stack == 0 {
        after.place = ItemPlace::Removed;
    }
    // Recompute lane shifts once for the committed result. Preflight slot
    // revisions are never published or added to player revisions.
    let debit = ItemChange {
        before: Some(before.clone()),
        after,
    };
    crate::actions::finish_proposal(&view, actor, vec![debit, grant], false)
}
