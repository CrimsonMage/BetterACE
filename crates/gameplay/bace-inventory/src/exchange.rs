//! Pinned ACE Player_Inventory.GiveObjectToPlayer and Player_Trade.FinalizeTrade.
//! Calculate both placements together before the durable operation. The receiver
//! cannot acquire a source which the sender still owns after this proposal.
use crate::{
    InventoryItem, InventoryProposal, InventoryView, ItemChange, ItemPlace,
    actions::finish_proposal,
};
use bace_gameplay_api::InventoryRejection as E;
use bace_types::EntityId;
use std::collections::{BTreeMap, BTreeSet};

/// An item and the exact mutation revision inspected when it was offered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExchangeOffer {
    pub item: EntityId,
    pub revision: u64,
    pub amount: u32,
}
#[derive(Debug)]
pub struct ExchangePlan {
    pub proposal: InventoryProposal,
    pub transfers: Vec<(EntityId, EntityId)>,
    pub burden: [u64; 2],
}

impl InventoryView<'_> {
    pub fn exchange_offer(
        &self,
        actor: EntityId,
        id: EntityId,
        amount: Option<u32>,
    ) -> Result<ExchangeOffer, E> {
        let item = self.item(id)?;
        if self.owner(item)? != Some(actor) {
            return Err(E::OwnershipMismatch);
        }
        // ACE Container.cs:983 recursively checks the complete bag before
        // player gifts and trade. Preserve the more specific refusal even
        // when nonempty bag settlement is unavailable.
        if item.is_container {
            for child in self.items.iter().filter(|child| child.attuned) {
                if self.ancestry(child.id)?.contains(&id) {
                    return Err(E::Attuned);
                }
            }
        }
        if item.attuned {
            return Err(E::Attuned);
        }
        if item.active_pet {
            return Err(E::ActivePet);
        }
        if !matches!(item.place, ItemPlace::Contained { equipped: 0, .. }) {
            return Err(E::OwnershipMismatch);
        }
        if item.trade_reserved {
            return Err(E::TradeReserved);
        }
        if !item.quest_allowed {
            return Err(E::Quest);
        }
        if item.is_container
            && self.items.iter().any(
                |child| matches!(child.place, ItemPlace::Contained{container,..} if container==id),
            )
        {
            // A nonempty bag needs a separately approved descendant roster.
            return Err(E::AccessDenied);
        }
        let amount = amount.unwrap_or(item.stack);
        if amount == 0 || amount > item.stack {
            return Err(E::InvalidCount);
        }
        Ok(ExchangeOffer {
            item: id,
            revision: item.revision,
            amount,
        })
    }

    /// The offers belong to the corresponding actor. Only Give can supply a
    /// partial stack and it must carry a new factory-created object.
    pub fn propose_exchange(
        &self,
        actors: [EntityId; 2],
        offers: [&[ExchangeOffer]; 2],
        mut fresh: Option<InventoryItem>,
    ) -> Result<ExchangePlan, E> {
        self.validate()?;
        let count = offers[0].len() + offers[1].len();
        if actors[0] == actors[1] || count == 0 || count > 64 || (fresh.is_some() && count != 1) {
            return Err(E::InvalidState);
        }
        let mut seen = BTreeSet::new();
        let mut changes = Vec::new();
        let mut transfers = Vec::new();
        for (side, offers) in offers.iter().enumerate() {
            let from = actors[side];
            let to = actors[1 - side];
            if self.container(from)?.root_owner != Some(from)
                || self.container(to)?.root_owner != Some(to)
            {
                return Err(E::OwnershipMismatch);
            }
            for offer in *offers {
                if !seen.insert(offer.item) {
                    return Err(E::InvalidState);
                }
                if self.exchange_offer(from, offer.item, Some(offer.amount))? != *offer {
                    return Err(E::StaleSnapshot);
                }
                let item = self.item(offer.item)?;
                let (before, mut moved) = if offer.amount == item.stack {
                    (Some(item.clone()), item.clone())
                } else {
                    let mut split = fresh.take().ok_or(E::InvalidCount)?;
                    if item.pack_slot
                        || item.is_container
                        || item.unique
                        || split.is_container
                        || split.pack_slot
                        || split.attuned
                        || split.active_pet
                        || split.trade_reserved
                        || split.unique
                        || !split.quest_allowed
                        || split.template != item.template
                        || split.stack != offer.amount
                        || split.maximum_stack != item.maximum_stack
                        || split.unit_burden != item.unit_burden
                        || split.unit_value != item.unit_value
                        || split.revision != 0
                        || !(0x80000000..=0xfffffffe).contains(&split.id.0)
                        || self.items.iter().any(|i| i.id == split.id)
                        || self.containers.iter().any(|c| c.id == split.id)
                    {
                        return Err(E::InvalidState);
                    }
                    split.revision = 1;
                    let mut remainder = item.clone();
                    remainder.stack -= offer.amount;
                    changes.push(ItemChange {
                        before: Some(item.clone()),
                        after: remainder,
                    });
                    (None, split)
                };
                // ACE inserts at slot zero. finish_proposal removes all outgoing
                // items first and shifts each insertion in its own lane.
                moved.place = ItemPlace::Contained {
                    container: to,
                    slot: 0,
                    equipped: 0,
                };
                transfers.push((moved.id, from));
                changes.push(ItemChange {
                    before,
                    after: moved,
                });
            }
        }
        if fresh.is_some() {
            return Err(E::InvalidCount);
        }
        let proposal = finish_proposal(self, actors[0], changes, false)?;
        if proposal.participants.len() > 1024 || proposal.changes.len() > 1024 {
            return Err(E::Capacity);
        }
        let mut next: BTreeMap<_, _> = self.items.iter().map(|i| (i.id, i.clone())).collect();
        next.extend(
            proposal
                .changes
                .iter()
                .map(|c| (c.after.id, c.after.clone())),
        );
        let items: Vec<_> = next.into_values().collect();
        let after = InventoryView {
            items: &items,
            containers: self.containers,
        };
        let mut totals = [0; 2];
        let mut uniques = BTreeSet::new();
        for item in &items {
            let owner = after.owner(item)?.ok_or(E::OwnershipMismatch)?;
            let side = actors
                .iter()
                .position(|id| *id == owner)
                .ok_or(E::OwnershipMismatch)?;
            totals[side] += 1;
            if totals[side] > 1023 {
                return Err(E::Capacity);
            }
            if item.unique && !uniques.insert((owner, item.template)) {
                return Err(E::UniqueItem);
            }
        }
        let burden = [proposal.actor_burden, after.actor_burden(actors[1])?];
        if burden[1] > after.container(actors[1])?.burden_limit {
            return Err(E::Burden);
        }
        Ok(ExchangePlan {
            proposal,
            transfers,
            burden,
        })
    }
}
