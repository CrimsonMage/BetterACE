//! Validate the frozen Int 33 decision against the durable source, including
//! every descendant of a consumed container. No survivor can be orphaned.
use super::*;
use bace_inventory::ItemPlace;
use bace_simulation::DeathDropOrigin;
use bace_storage_codec::ItemPlacementV2;
use std::collections::BTreeSet;

pub(super) fn validate(
    ticket: &PlayerDeathTicket,
    items: &[FrozenInventoryItem],
) -> Result<(), String> {
    let Some(tx) = &ticket.inventory_transcript else {
        return Ok(());
    };
    let changes = &ticket.inventory.proposal.changes;
    let sources = items
        .iter()
        .filter(|i| i.placement.is_some())
        .map(|i| (i.entity.object_id, i))
        .collect::<BTreeMap<_, _>>();
    let status = |id: u32| -> Result<i32, String> {
        let source = sources.get(&id).ok_or("death bonded source missing")?;
        Ok(source
            .entity
            .state
            .properties
            .ints
            .iter()
            .find(|v| v.id == 33)
            .map_or(0, |v| v.value))
    };
    let mut destroyed = BTreeSet::new();
    for root in &tx.destroyed {
        if status(root.item.0)? != -2 || !destroyed.insert(root.item.0) {
            return Err("death Destroy origin mismatch".into());
        }
    }
    if !destroyed.is_empty() {
        for _ in 0..64 {
            let count = destroyed.len();
            for (&id, item) in &sources {
                if let Some(ItemPlacementV2::Contained { container, .. }) = item.placement
                    && destroyed.contains(&container)
                {
                    destroyed.insert(id);
                }
            }
            if count == destroyed.len() {
                break;
            }
        }
    }
    let mut charged = BTreeSet::new();
    for row in &tx.coin_sources {
        if !charged.insert(row.source.0)
            || status(row.source.0)? != 0
            || destroyed.contains(&row.source.0)
        {
            return Err("death currency source mismatch".into());
        }
        if row.whole && tx.pyreals_destroyed {
            destroyed.insert(row.source.0);
        }
    }
    let removed = changes
        .iter()
        .filter(|c| c.after.place == ItemPlace::Removed && c.after.stack == 0)
        .map(|c| c.after.id.0)
        .collect::<BTreeSet<_>>();
    if removed != destroyed {
        return Err("death destroyed subtree mismatch".into());
    }
    for drop in &tx.drops {
        let source = drop.source;
        if drop.origin == DeathDropOrigin::Split {
            crate::stack_factory::check_stack_bindings(items, source, drop.dropped)?;
        }
        let prior = changes
            .iter()
            .find(|c| c.after.id == source)
            .and_then(|c| c.before.as_ref())
            .ok_or("death item loss prior missing")?;
        let slippery = matches!(
            drop.origin,
            DeathDropOrigin::SlipperyPack | DeathDropOrigin::SlipperyWield
        );
        if destroyed.contains(&source.0)
            || !charged.insert(source.0)
            || status(source.0)? != if slippery { -1 } else { 0 }
            || if drop.origin == DeathDropOrigin::Split {
                prior.stack <= 1 || drop.amount != 1 || drop.dropped == source
            } else {
                drop.dropped != source
                    || drop.amount != prior.stack
                    || !slippery && drop.amount != 1
            }
        {
            return Err("death bonded item quantity or origin mismatch".into());
        }
    }
    Ok(())
}
