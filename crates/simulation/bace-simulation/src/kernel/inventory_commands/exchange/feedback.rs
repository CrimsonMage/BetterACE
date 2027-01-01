//! ACE Player_Trade.cs:362–427 identifies the first blocked player, checking
//! burden before pack space. Explain a failed proposal only. Never let this
//! diagnostic grant or refuse a placement.
use super::*;

pub(super) fn inventory_limit(
    view: InventoryView<'_>,
    actors: [EntityId; 2],
    offers: &[Vec<ExchangeOffer>; 2],
) -> Option<N> {
    let items: BTreeMap<_, _> = view.items.iter().map(|item| (item.id, item)).collect();
    for (side, actor) in actors.into_iter().enumerate() {
        let capacity = view.containers.iter().find(|c| c.id == actor)?;
        let mut burden = i128::from(view.actor_burden(actor).ok()?);
        let mut slots = [i64::from(capacity.slots), i64::from(capacity.pack_slots)];
        for item in view.items {
            if matches!(item.place, ItemPlace::Contained {container, equipped:0,..} if container == actor)
            {
                slots[usize::from(item.pack_slot)] -= 1;
            }
        }
        // BetterACE credits outgoing placement. Only the incoming roots
        // need slots, while every carried member contributes weight.
        for (sender, outgoing) in offers.iter().enumerate() {
            for offer in outgoing {
                let root = items.get(&offer.item)?;
                let lane = usize::from(root.pack_slot);
                if sender != side {
                    slots[lane] -= 1;
                } else if matches!(root.place, ItemPlace::Contained {container,..} if container == actor)
                {
                    slots[lane] += 1;
                }
                for id in offer.item_ids() {
                    let item = items.get(&id)?;
                    let weight = i128::from(item.stack) * i128::from(item.unit_burden);
                    burden += if sender == side { -weight } else { weight };
                }
            }
        }
        if burden > i128::from(capacity.burden_limit) {
            return Some(N::Overburdened(actor));
        }
        if slots.into_iter().any(|n| n < 0) {
            return Some(N::NoSlots(actor));
        }
    }
    // Other failures (e.g. journal capacity) still get TradeIncomplete.
    None
}
