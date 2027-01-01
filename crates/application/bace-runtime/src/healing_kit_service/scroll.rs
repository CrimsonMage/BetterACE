//! The exact owned scroll and the spellbook share one placement transaction.
use super::{HealingKitTicket, OnlinePlayerSaveService};
use bace_inventory::ItemPlace;
use bace_storage_codec::PlayerSaveV6;

pub(super) fn freeze(
    player: &mut PlayerSaveV6,
    ticket: &HealingKitTicket,
    online: &OnlinePlayerSaveService,
) -> Result<(), String> {
    let Some(spell) = ticket.learned_spell else {
        return Ok(());
    };
    let actor = ticket.context.actor;
    let inventory = ticket
        .inventory
        .as_ref()
        .ok_or("scroll inventory missing")?;
    // Removing the last scroll compacts every following item in its bag.
    // Those rows participate in the transaction without changing quantity.
    let mut charges = inventory.proposal.changes.iter().filter(|change| {
        change
            .before
            .as_ref()
            .is_none_or(|b| b.stack != change.after.stack)
    });
    let change = charges.next().ok_or("missing scroll charge")?;
    if charges.next().is_some() {
        return Err("scroll requires exactly one stack change".into());
    }
    let before = change
        .before
        .as_ref()
        .ok_or("scroll cannot create a new item")?;
    let saved = online
        .inventory_baseline(actor.0, before.id.0)
        .ok_or("scroll source missing")?;
    let original = &saved.entity;
    let book = &mut player.player.entity.state.properties.spell_book;
    if spell == 0
        || ticket.target != actor
        || ticket.patient.is_some()
        || !ticket.success
        || !ticket.vitals.is_empty()
        || ticket.spell_change.is_some()
        || ticket.proficiency.is_some()
        || inventory.actor != actor
        || inventory.operation != ticket.operation
        || original.state.weenie_type != 34
        || original.state.weenie_id != before.template
        || !original
            .state
            .properties
            .data_ids
            .iter()
            .any(|p| p.id == 28 && p.value == u32::from(spell))
        || before.id != change.after.id
        || before.stack.checked_sub(1) != Some(change.after.stack)
        || (change.after.stack == 0) != matches!(change.after.place, ItemPlace::Removed)
        || book.len() >= 4096
        || book.iter().any(|p| p.id == i32::from(spell))
    {
        return Err("scroll source/spellbook mismatch".into());
    }
    book.push(bace_content::Property {
        id: i32::from(spell),
        value: 1.0,
    });
    Ok(())
}
