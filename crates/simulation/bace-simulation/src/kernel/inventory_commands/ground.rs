//! A committed ground placement is the root of the retirement transaction.
//! Reserve the exact tree before persistence. Pickup and unload use the same holds.
use super::*;
use crate::InventoryReceipt;
use bace_inventory::{InventoryProposal, ItemChange};

impl Kernel {
    pub(super) fn reserve_ground_expiry(
        &mut self,
        root: EntityId,
        revision: u64,
    ) -> Result<InventoryDecision, E> {
        let item = self.inventory.item(root).ok_or(E::MissingItem)?;
        if item.place != ItemPlace::World
            || item.revision != revision
            || self.world.corpse(root).is_some()
            || self.world.body(root).is_err()
            || self.corpse_expiry.deadlines.contains_key(&root)
        {
            return Err(E::StaleSnapshot);
        }
        if self.inventory_commands.ground.len() >= self.inventory_commands.capacity {
            return Err(E::Capacity);
        }
        let proposal = if item.is_container {
            super::super::generated_retirement::retirement_proposal(&self.inventory, root)?
        } else {
            // No scan of unrelated inventories for a loose object or stack.
            let mut after = item.clone();
            after.place = ItemPlace::Removed;
            after.revision = revision.checked_add(1).ok_or(E::Overflow)?;
            InventoryProposal {
                changes: vec![ItemChange {
                    before: Some(item.clone()),
                    after,
                }],
                participants: vec![(root, revision)],
                actor_burden: 0,
                requires_pickup_motion: false,
            }
        };
        for before in proposal.changes.iter().filter_map(|c| c.before.as_ref()) {
            let id = before.id;
            if before.trade_reserved
                || before.active_pet
                || self.inventory.reserved(id)
                || self.inventory.item_transient(id)
                || self.generator_reserves_identity(id)
                || self
                    .inventory
                    .container(id)
                    .is_some_and(|c| c.open || c.root_owner.is_some())
                || self.world.has_reserved_vitals(id)
                || !self.world.can_retire_actor_motion(id)
                || !self.npcs.can_retire_idle_source(id)
            {
                return Err(E::DurabilityPending);
            }
        }
        let operation =
            self.stage_inventory(root, |inventory| inventory.reserve(root, proposal))?;
        self.inventory.claim(operation)?;
        self.inventory_commands.ground.insert(operation, root);
        let ticket = self
            .inventory
            .pending_ticket(operation)
            .expect("just reserved");
        Ok(InventoryDecision::Expiring(Box::new(ticket.clone())))
    }

    pub(super) fn commit_ground_expiry(
        &mut self,
        root: EntityId,
        receipt: &InventoryReceipt,
    ) -> Result<InventoryDecision, E> {
        if self.world.body(root).is_err()
            || self.world.has_reserved_vitals(root)
            || !self.world.can_retire_actor_motion(root)
        {
            return Err(E::DurabilityPending);
        }
        let ticket = self.confirm_inventory_committed_inner(receipt)?;
        self.world.remove(root);
        self.inventory_commands.ground.remove(&receipt.operation);
        Ok(InventoryDecision::Committed(ticket))
    }
}
