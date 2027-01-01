//! Input consumption and the first scheduled Give row share one durable stage.
use super::Kernel;
use crate::NpcHandInRejection as Reject;
use crate::{InventoryReceipt, NpcHandInRequest, NpcHandInTicket};
use bace_gameplay_api::NpcFailure as E;
impl Kernel {
    pub fn validate_npc_handin_snapshot(
        &self,
        operation: u64,
        actor: bace_types::EntityId,
        revision: u64,
    ) -> bool {
        self.npcs
            .handins
            .get(&operation)
            .is_some_and(|(h, adopted)| !adopted && h.request.context.actor == actor)
            && self
                .characters
                .get(actor)
                .is_some_and(|c| c.revision() == revision)
    }
    pub fn prepare_npc_handin(&mut self, request: NpcHandInRequest) -> Result<NpcHandInTicket, E> {
        self.try_npc_handin(request).map_err(Reject::failure)
    }
    pub(super) fn try_npc_handin(
        &mut self,
        request: NpcHandInRequest,
    ) -> Result<NpcHandInTicket, Reject> {
        if self
            .world
            .combatant(request.context.actor)
            .is_none_or(|c| c.health() == 0)
            || self
                .world
                .combatant(request.source)
                .is_some_and(|c| c.health() == 0)
            || self.world.is_in_portal_transit(request.context.actor)
        {
            return Err(E::InvalidInput.into());
        }
        if self.characters.reserved(request.context.actor)
            || self.inventory.reserved(request.source)
            || self.housing.reserved(request.context.actor)
            || self.npcs.reserved(request.context.actor)
        {
            return Err(E::DurabilityPending.into());
        }
        if !self.inventory.owned(request.context.actor, request.item) {
            return Err(Reject::MissingItem);
        }
        let item = self.inventory.item(request.item).ok_or(E::MissingContent)?;
        if request.count == 0 || request.count > item.stack {
            return Err(Reject::InvalidAmount);
        }
        if item.trade_reserved {
            return Err(Reject::Trading);
        }
        if item.active_pet {
            return Err(Reject::ActivePet);
        }
        let properties = self
            .world
            .properties(request.source)
            .ok_or(E::MissingContent)?;
        let enabled = |id| {
            matches!(
                properties.get(bace_entity::PropertyFamily::Bool, id),
                Some(bace_entity::PropertyValue::Bool(true))
            )
        };
        let (revision, attunement) = request.item_attunement.ok_or(E::MissingContent)?;
        if revision != item.revision || attunement < 0 || (attunement >= 1) != item.attuned {
            return Err(E::Conflict.into());
        }
        // ACE Player_Inventory.cs:3417-3448 disables only automatic acceptance
        // for Sticky. Keep scripted Refuse and AllowGive for those items.
        let mut sticky = attunement >= 2;
        if item.is_container {
            let descendants = self
                .inventory
                .container_descendants(item.id)
                .map_err(|_| E::Conflict)?;
            if descendants.len() != request.contents.len() || item.stack != 1 {
                return Err(E::Conflict.into());
            }
            for (id, &(expected, revision, level)) in
                descendants.into_iter().zip(request.contents.iter())
            {
                let child = self.inventory.item(id).ok_or(E::Conflict)?;
                if expected != id
                    || child.revision != revision
                    || level < 0
                    || child.attuned != (level >= 1)
                    || !self.inventory.owned(request.context.actor, id)
                    || !matches!(
                        child.place,
                        bace_inventory::ItemPlace::Contained { equipped: 0, .. }
                    )
                {
                    return Err(E::Conflict.into());
                }
                if child.trade_reserved {
                    return Err(Reject::Trading);
                }
                if child.active_pet {
                    return Err(Reject::ActivePet);
                }
                sticky |= level >= 2;
            }
        } else if !request.contents.is_empty() {
            return Err(E::Conflict.into());
        }
        let accept_all = enabled(79) && !sticky;
        let (checkpoint, category) = self.npcs.preview_handin(
            &request,
            item.template,
            accept_all,
            &self.world,
            self.tick,
        )?;
        if category == 6 && !enabled(8) && !accept_all {
            return Err(Reject::GiveDisabled);
        }
        let accepted_count = if accept_all {
            request.count
        } else if category == 1 {
            0
        } else {
            1
        };
        self.characters
            .authorize(
                request.context,
                self.world.body(request.context.actor).is_ok(),
            )
            .map_err(|_| E::InvalidInput)?;
        let operation = self
            .stage_handin_inventory(&request, accepted_count)
            .map_err(|_| E::Conflict)?;
        let inventory = self
            .inventory
            .pending_ticket(operation)
            .ok_or(E::Conflict)?
            .clone();
        self.inventory.claim(operation).map_err(|_| E::Conflict)?;
        let ticket = NpcHandInTicket {
            category,
            accepted_count,
            character_revision: self
                .characters
                .get(request.context.actor)
                .ok_or(E::MissingActor)?
                .revision(),
            request,
            inventory,
            checkpoint,
        };
        self.npcs.handins.insert(operation, (ticket.clone(), false));
        Ok(ticket)
    }
    /// ACE WorldObject.Destroy:837–853 recursively destroys accepted contents.
    /// A Refuse inspection holds the same members without spending any item.
    fn stage_handin_inventory(
        &mut self,
        request: &NpcHandInRequest,
        accepted_count: u32,
    ) -> Result<u64, bace_gameplay_api::InventoryRejection> {
        use bace_gameplay_api::InventoryRejection as Error;
        use bace_inventory::{InventoryView, ItemChange, ItemPlace};
        let actor = request.context.actor;
        self.stage_inventory(actor, |inventory| {
            // Registry synchronization in stage_inventory can advance revisions.
            // Compare again before reserving the actor's carried graph.
            if inventory.item(request.item).map(|i| i.revision)
                != request.item_attunement.map(|row| row.0)
                || request.contents.iter().any(|&(id, revision, _)| {
                    inventory.item(id).is_none_or(|i| i.revision != revision)
                })
            {
                return Err(Error::StaleView);
            }
            let (items, containers) = inventory.carried_graph(actor)?;
            let view = InventoryView {
                items: &items,
                containers: &containers,
            };
            let proposal = if accepted_count == 0 {
                let mut inspection =
                    bace_inventory::propose_npc_inspection(actor, request.item, view)?;
                inspection.participants.extend(
                    request
                        .contents
                        .iter()
                        .map(|&(id, revision, _)| (id, revision)),
                );
                inspection.participants.sort_unstable();
                inspection
            } else if request.contents.is_empty() {
                bace_inventory::propose_take(actor, request.item, accepted_count, view)?
            } else {
                let mut removed = Vec::with_capacity(request.contents.len() + 1);
                for id in
                    std::iter::once(request.item).chain(request.contents.iter().map(|row| row.0))
                {
                    let before = inventory.item(id).ok_or(Error::MissingItem)?.clone();
                    let mut after = before.clone();
                    after.place = ItemPlace::Removed;
                    after.stack = 0;
                    removed.push(ItemChange {
                        before: Some(before),
                        after,
                    });
                }
                bace_inventory::propose_item_changes(actor, removed, view)?
            };
            // The source NPC is also a participant in the durable operation.
            if proposal.participants.len() >= 1024 {
                return Err(Error::Capacity);
            }
            inventory.reserve(actor, proposal)
        })
    }
    pub fn confirm_npc_handin_committed(
        &mut self,
        ticket: &NpcHandInTicket,
        receipt: &InventoryReceipt,
    ) -> Result<(), E> {
        let Some((held, adopted)) = self.npcs.handins.get(&receipt.operation) else {
            return Err(E::Conflict);
        };
        if held != ticket || ticket.inventory.operation != receipt.operation {
            return Err(E::Conflict);
        }
        if !adopted {
            self.inventory
                .validate_receipt(receipt)
                .map_err(|_| E::Conflict)?;
            self.confirm_inventory_committed_inner(receipt)
                .map_err(|_| E::DurabilityPending)?;
            self.npcs
                .handins
                .get_mut(&receipt.operation)
                .ok_or(E::Conflict)?
                .1 = true;
        }
        self.npcs
            .restore_source(ticket.checkpoint.clone(), self.tick)?;
        self.npcs
            .acknowledge_recovery_ready(ticket.request.source, self.tick)?;
        self.npcs.handins.remove(&receipt.operation);
        Ok(())
    }
    pub fn reject_npc_handin(&mut self, ticket: &NpcHandInTicket) -> Result<(), E> {
        if self.npcs.handins.get(&ticket.inventory.operation) != Some(&(ticket.clone(), false)) {
            return Err(E::Conflict);
        }
        self.preflight_inventory_registries(ticket.inventory.operation, false)
            .map_err(|_| E::DurabilityPending)?;
        self.inventory
            .reject(ticket.inventory.operation)
            .map_err(|_| E::Conflict)?;
        self.release_inventory_registries(ticket.inventory.operation)
            .map_err(|_| E::Conflict)?;
        self.npcs.handins.remove(&ticket.inventory.operation);
        Ok(())
    }
}
