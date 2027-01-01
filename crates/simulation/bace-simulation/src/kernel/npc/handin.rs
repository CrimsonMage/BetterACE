//! Input consumption and the first scheduled Give row share one durable stage.
use super::Kernel;
use crate::NpcHandInRejection as Reject;
use crate::{InventoryReceipt, NpcHandInRequest, NpcHandInTicket};
use bace_gameplay_api::NpcFailure as E;
pub(super) struct Offer {
    template: u32,
    sticky: bool,
    active_pet: bool,
}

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
        self.try_npc_handin(request, false).map_err(Reject::failure)
    }
    pub(super) fn validate_handin_offer(
        &self,
        request: &NpcHandInRequest,
    ) -> Result<Offer, Reject> {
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
        let mut active_pet = item.active_pet;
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
                active_pet |= child.active_pet;
                sticky |= level >= 2;
            }
        } else if !request.contents.is_empty() {
            return Err(E::Conflict.into());
        }
        Ok(Offer {
            template: item.template,
            sticky,
            active_pet,
        })
    }

    pub(super) fn try_npc_handin(
        &mut self,
        request: NpcHandInRequest,
        approached: bool,
    ) -> Result<NpcHandInTicket, Reject> {
        let offer = self.validate_handin_offer(&request)?;
        if offer.active_pet {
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
        // ACE Player_Inventory.cs:3397–3402. Player.cs:171 uses the
        // giver's heritage. The recipient uses PropertyInt.CreatureType.
        if self
            .social_presence(request.context.actor)
            .is_some_and(|p| p.olthoi)
            && !matches!(
                properties.get(bace_entity::PropertyFamily::Int, 2),
                Some(bace_entity::PropertyValue::Int(1))
            )
        {
            return Err(Reject::Cowers);
        }
        let accept_all = enabled(79) && !offer.sticky;
        let (checkpoint, category) = self.npcs.preview_handin(
            &request,
            offer.template,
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
        let live = self.world.body(request.context.actor).is_ok();
        if approached {
            // The original sequence was consumed before starting MoveTo.
            // Authenticate the current binding again without replaying it.
            self.characters.authorize_locomotion(request.context, live)
        } else {
            self.characters.authorize(request.context, live)
        }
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
        if let Err(error) = self.reserve_handin_equipment(
            operation,
            request.context.actor,
            request.item,
            request.source,
            accepted_count,
        ) {
            self.reject_inventory_inner(operation)
                .map_err(|_| E::DurabilityPending)?;
            return Err(match error {
                bace_gameplay_api::InventoryRejection::Busy => Reject::Busy,
                _ => E::Conflict.into(),
            });
        }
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
        self.confirm_npc_handin_with_motion(ticket, receipt)
            .map(|_| ())
    }

    pub(super) fn confirm_npc_handin_with_motion(
        &mut self,
        ticket: &NpcHandInTicket,
        receipt: &InventoryReceipt,
    ) -> Result<Option<crate::InventoryMotion>, E> {
        let Some((held, adopted)) = self.npcs.handins.get(&receipt.operation) else {
            return Err(E::Conflict);
        };
        if held != ticket || ticket.inventory.operation != receipt.operation {
            return Err(E::Conflict);
        }
        if *adopted {
            // Inventory has already retired its reservation. A retry can only
            // restore the source for the exact same item revisions. Like
            // Inventory::validate_receipt, ignore order but reject duplicates.
            let changes = &held.inventory.proposal.changes;
            if changes.len() != receipt.revisions.len() {
                return Err(E::Conflict);
            }
            let mut expected: Vec<_> = changes
                .iter()
                .map(|c| (c.after.id, c.after.revision))
                .collect();
            let mut supplied = receipt.revisions.clone();
            expected.sort_unstable();
            supplied.sort_unstable();
            if expected != supplied {
                return Err(E::Conflict);
            }
        } else {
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
        Ok(self.finish_handin_motion(receipt.operation))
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
        self.finish_inventory_equipment(ticket.inventory.operation, false);
        self.release_inventory_registries(ticket.inventory.operation)
            .map_err(|_| E::Conflict)?;
        self.npcs.handins.remove(&ticket.inventory.operation);
        Ok(())
    }
}
