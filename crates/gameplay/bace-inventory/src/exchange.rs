//! Pinned ACE Player_Inventory.GiveObjectToPlayer and Player_Trade.FinalizeTrade.
//! Calculate both placements together before the durable operation. The receiver
//! cannot acquire a source which the sender still owns after this proposal.
use crate::{
    InventoryItem, InventoryProposal, InventoryView, ItemChange, ItemPlace,
    actions::finish_proposal,
};
pub use bace_gameplay_api::ExchangeOffer;
use bace_gameplay_api::{ExchangeMember, InventoryRejection as E};
use bace_types::EntityId;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug)]
pub struct ExchangePlan {
    pub proposal: InventoryProposal,
    /// Each (transferred item, prior actor) is listed in offer order,
    /// parent before children. Only a partial gift uses a new identity.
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
        self.validate()?;
        self.inspect_offer(actor, id, amount)
    }

    fn inspect_offer(
        &self,
        actor: EntityId,
        id: EntityId,
        amount: Option<u32>,
    ) -> Result<ExchangeOffer, E> {
        let item = self.item(id)?;
        if self.owner(item)? != Some(actor) {
            return Err(E::OwnershipMismatch);
        }
        let contents = self.exchange_contents(item)?;
        // ACE 47edade3 Container.cs:983–1002 and Player_Inventory.cs:3262–3278.
        // Attunement takes priority even when another branch also fails.
        if item.attuned || contents.iter().any(|child| child.attuned) {
            return Err(E::Attuned);
        }
        for member in std::iter::once(item).chain(contents.iter().copied()) {
            // Extend the root pet safeguard to avoid transferring an active
            // device by packing it. Recheck all restrictions at acceptance.
            if member.active_pet {
                return Err(E::ActivePet);
            }
            // Player_Trade.cs:130–138,237–254 and Player_Inventory.cs:3555–3606
            // allow a worn root. Only the actor can be its direct wielder.
            if !matches!(member.place, ItemPlace::Contained { container, equipped, .. }
                if equipped == 0 || (member.id == id && container == actor))
            {
                return Err(E::OwnershipMismatch);
            }
            if member.trade_reserved {
                return Err(E::TradeReserved);
            }
            if !member.quest_allowed {
                return Err(E::Quest);
            }
        }
        let amount = amount.unwrap_or(item.stack);
        if amount == 0 || amount > item.stack || item.is_container && amount != item.stack {
            return Err(E::InvalidCount);
        }
        let mut descendants = Vec::with_capacity(contents.len());
        for child in contents {
            let ItemPlace::Contained {
                container, slot, ..
            } = child.place
            else {
                return Err(E::InvalidState);
            };
            descendants.push(ExchangeMember {
                item: child.id,
                revision: child.revision,
                stack: child.stack,
                parent: container,
                slot,
                pack_slot: child.pack_slot,
            });
        }
        Ok(ExchangeOffer {
            item: id,
            revision: item.revision,
            amount,
            descendants,
        })
    }

    /// Traverse the complete carried subtree in stable parent-first order.
    /// Only a bag offer needs this temporary bounded adjacency map.
    fn exchange_contents<'a>(
        &'a self,
        root: &'a InventoryItem,
    ) -> Result<Vec<&'a InventoryItem>, E> {
        if !root.is_container {
            if self.items.iter().any(|item| {
                matches!(item.place, ItemPlace::Contained { container, .. } if container == root.id)
            }) {
                return Err(E::InvalidState);
            }
            return Ok(vec![]);
        }
        let mut children = BTreeMap::<_, Vec<_>>::new();
        for item in self.items {
            if let ItemPlace::Contained {
                container, slot, ..
            } = item.place
            {
                children.entry(container).or_default().push((slot, item));
            }
        }
        let root_depth = self.ancestry(root.id)?.len();
        let mut pending = vec![(root, root_depth)];
        let mut contents = Vec::new();
        while let Some((current, depth)) = pending.pop() {
            if depth > 64 {
                return Err(E::InvalidState);
            }
            if current.id != root.id {
                if contents.len() >= ExchangeOffer::MAX_ITEMS - 1 {
                    return Err(E::Capacity);
                }
                contents.push(current);
            }
            if current.is_container {
                self.container(current.id)?;
            }
            if let Some(mut entries) = children.remove(&current.id) {
                if !current.is_container {
                    return Err(E::InvalidState);
                }
                entries.sort_unstable_by_key(|(slot, item)| (item.pack_slot, *slot, item.id));
                pending.extend(entries.into_iter().rev().map(|(_, item)| (item, depth + 1)));
            }
        }
        Ok(contents)
    }

    /// ACE Player_Trade.cs:154 and Player_Inventory.cs:3323,3835–3869
    /// count each unique type in the complete incoming bag against existing
    /// possessions. InventoryItem currently represents a limit of one.
    pub fn check_exchange_uniques(
        &self,
        recipient: EntityId,
        offer: &ExchangeOffer,
    ) -> Result<(), E> {
        let mut unique = BTreeSet::new();
        for id in offer.item_ids() {
            let item = self.item(id)?;
            if item.unique && (item.stack > 1 || !unique.insert(item.template)) {
                return Err(E::UniqueItem);
            }
        }
        if !unique.is_empty() {
            for item in self.items {
                if unique.contains(&item.template) && self.owner(item)? == Some(recipient) {
                    return Err(E::UniqueItem);
                }
            }
        }
        Ok(())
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
                if self.inspect_offer(from, offer.item, Some(offer.amount))? != *offer {
                    return Err(E::StaleSnapshot);
                }
                if offer.item_ids().any(|id| !seen.insert(id)) {
                    return Err(E::InvalidState);
                }
                if seen.len() > ExchangeOffer::MAX_ITEMS {
                    return Err(E::Capacity);
                }
                self.check_exchange_uniques(to, offer)?;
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
                // ACE Container.cs:499–579 inserts at slot zero. Whereas
                // ACE VerifyTrade_Inventory checks current free space up front,
                // BetterACE checks both final inventories together. This keeps
                // full-pack swaps atomic and credits outgoing slots and burden.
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
                // Although the immediate placement stays intact, effective
                // ownership changes for every descendant. Include all of them
                // in the same revision-checked operation and client handoff.
                for child in &offer.descendants {
                    let old = self.item(child.item)?;
                    let mut after = old.clone();
                    after.revision = old.revision.checked_add(1).ok_or(E::Overflow)?;
                    transfers.push((after.id, from));
                    changes.push(ItemChange {
                        before: Some(old.clone()),
                        after,
                    });
                }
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
