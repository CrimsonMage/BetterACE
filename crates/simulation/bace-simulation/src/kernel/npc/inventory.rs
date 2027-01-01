//! Native Give/Take rows use the existing inventory owner and one joint durable
//! workflow stage. Detached Give timing is established before item preparation.
use super::Kernel;
use super::enlightenment::{CEREMONY_VITALS, ceremony_vital_token};
use crate::{InventoryReceipt, NpcEffect, NpcProposal, npc::NpcInventoryTicket};
use bace_gameplay_api::{NpcCompletion, NpcFailure as E, NpcOperation, NpcRewardKind};
use bace_inventory::InventoryItem;

impl Kernel {
    /// `prepared` is a fresh content-owned item for Give, including the authored
    /// palette/shade. Take never accepts a caller-selected replacement item.
    /// Give's source rotation/detachment must already have completed admission.
    pub fn prepare_npc_inventory(
        &mut self,
        expected: &NpcProposal,
        prepared: Option<InventoryItem>,
    ) -> Result<NpcInventoryTicket, E> {
        self.prepare_npc_inventory_batch(expected, prepared.into_iter().collect(), vec![])
    }
    pub fn prepare_npc_inventory_batch(
        &mut self,
        expected: &NpcProposal,
        prepared: Vec<InventoryItem>,
        containers: Vec<bace_inventory::InventoryContainer>,
    ) -> Result<NpcInventoryTicket, E> {
        self.prepare_npc_inventory_batch_for(expected, prepared, containers, None, None)
    }

    pub(super) fn prepare_npc_inventory_batch_for(
        &mut self,
        expected: &NpcProposal,
        prepared: Vec<InventoryItem>,
        containers: Vec<bace_inventory::InventoryContainer>,
        enlightenment_credits: Option<u32>,
        treasure: Option<bace_loot::EmoteTreasureGrant>,
    ) -> Result<NpcInventoryTicket, E> {
        self.npcs.validate_service(expected)?;
        if treasure.is_some()
            != matches!(
                expected.effect,
                NpcEffect::Service(NpcOperation::Treasure { .. })
            )
        {
            return Err(E::InvalidInput);
        }
        if self
            .npcs
            .inventory_services
            .values()
            .any(|t| t.npc.ticket == expected.ticket)
        {
            return Err(E::Conflict);
        }
        let actor = expected.context.target.ok_or(E::MissingActor)?;
        let character_revision = self
            .characters
            .get(actor)
            .ok_or(E::MissingActor)?
            .revision();
        if self.characters.reserved(actor)
            || self.housing.reserved(actor)
            || self.npcs.reserved_except(actor, expected.ticket)
        {
            return Err(E::DurabilityPending);
        }
        self.prepare_inventory_time()
            .map_err(|_| E::DurabilityPending)?;
        let mut ceremony = None;
        let operation = match &expected.effect {
            NpcEffect::Service(NpcOperation::Give {
                template, count, ..
            }) => {
                if !self.npcs.service_detached(expected.ticket) {
                    return Err(E::DurabilityPending);
                }
                if prepared.is_empty()
                    || prepared.len() > 1024
                    || prepared
                        .iter()
                        .try_fold(0u32, |n, i| n.checked_add(i.stack))
                        != Some(*count)
                    || prepared.iter().any(|item| {
                        item.template != *template
                            || self.world.contains_identity(item.id)
                            || self.population.reserves_identity(item.id)
                            || self.generator_reserves_identity(item.id)
                            || self.magic.reserves_identity(item.id)
                    })
                    || containers.len() != prepared.iter().filter(|i| i.is_container).count()
                    || containers
                        .iter()
                        .any(|c| !prepared.iter().any(|i| i.id == c.id && i.is_container))
                {
                    return Err(E::InvalidInput);
                }
                self.inventory.grant_many(actor, &prepared)
            }
            // CreateTreasure runs on the source chain. Only a successful loot
            // roll bound to this request can admit one fresh, non-stack item.
            NpcEffect::Service(NpcOperation::Treasure {
                tier,
                category,
                class,
            }) => {
                let [item] = prepared.as_slice() else {
                    return Err(E::InvalidInput);
                };
                if self.npcs.service_detached(expected.ticket)
                    || enlightenment_credits.is_some()
                    || !containers.is_empty()
                    || item.stack != 1
                    || item.is_container
                    || !(0x80000000..=0xfffffffe).contains(&item.id.0)
                    || !treasure.is_some_and(|grant| {
                        grant.matches(expected.ticket, *tier, *category, *class, item.template)
                    })
                    || self.world.contains_identity(item.id)
                    || self.population.reserves_identity(item.id)
                    || self.generator_reserves_identity(item.id)
                    || self.magic.reserves_identity(item.id)
                {
                    return Err(E::InvalidInput);
                }
                self.inventory.grant_many(actor, &prepared)
            }
            NpcEffect::Service(NpcOperation::Take { template, count })
                if prepared.is_empty() && containers.is_empty() =>
            {
                self.inventory.take_template(actor, *template, *count)
            }
            NpcEffect::Service(NpcOperation::Reward {
                kind: NpcRewardKind::Enlightenment,
                ..
            }) if prepared.len() == 1 && containers.is_empty() => {
                let award = &prepared[0];
                if !self.npcs.service_detached(expected.ticket)
                    || award.template != bace_character::ENLIGHTENMENT_CERTIFICATE
                    || award.stack != 1
                    || award.is_container
                    || self.world.contains_identity(award.id)
                    || self.population.reserves_identity(award.id)
                    || self.generator_reserves_identity(award.id)
                    || self.magic.reserves_identity(award.id)
                {
                    return Err(E::InvalidInput);
                }
                ceremony = Some(self.prepare_npc_enlightenment(
                    actor,
                    enlightenment_credits.ok_or(E::MissingContent)?,
                )?);
                self.inventory.grant_many(actor, &prepared)
            }
            _ => return Err(E::Unsupported),
        }
        .map_err(|_| E::Conflict)?;
        if self.inventory_generator_destruction_pending(operation) {
            self.inventory.reject(operation).map_err(|_| E::Conflict)?;
            return Err(E::DurabilityPending);
        }
        if self.reserve_inventory_registries(operation, &[]).is_err() {
            self.inventory.reject(operation).map_err(|_| E::Conflict)?;
            return Err(E::DurabilityPending);
        }
        let inventory = self
            .inventory
            .pending_ticket(operation)
            .ok_or(E::Conflict)?
            .clone();
        let receipt = InventoryReceipt {
            operation,
            revisions: inventory
                .proposal
                .changes
                .iter()
                .map(|c| (c.after.id, c.after.revision))
                .collect(),
        };
        if self
            .inventory
            .validate_grant_containers(&receipt, &containers)
            .is_err()
        {
            self.inventory.reject(operation).map_err(|_| E::Conflict)?;
            self.release_inventory_registries(operation)
                .map_err(|_| E::Conflict)?;
            return Err(E::InvalidInput);
        }
        if ceremony.is_some()
            && self
                .world
                .reserve_vitals(
                    &CEREMONY_VITALS.map(|vital| (actor, vital)),
                    ceremony_vital_token(operation),
                )
                .is_err()
        {
            self.inventory.reject(operation).map_err(|_| E::Conflict)?;
            self.release_inventory_registries(operation)
                .map_err(|_| E::Conflict)?;
            return Err(E::DurabilityPending);
        }
        if self.inventory.claim(operation).is_err() {
            if ceremony.is_some() {
                self.world.release_vitals(ceremony_vital_token(operation));
            }
            self.inventory.reject(operation).map_err(|_| E::Conflict)?;
            self.release_inventory_registries(operation)
                .map_err(|_| E::Conflict)?;
            return Err(E::Conflict);
        }
        let ticket = NpcInventoryTicket {
            containers,
            character_revision,
            npc: expected.clone(),
            inventory,
            enlightenment: ceremony.as_ref().map(|hold| hold.snapshot()),
        };
        if let Some(ceremony) = ceremony {
            self.npcs.enlightenments.insert(operation, ceremony);
        }
        self.npcs
            .inventory_services
            .insert(operation, ticket.clone());
        Ok(ticket)
    }

    /// The caller supplies the receipt from the atomic inventory+NPC checkpoint
    /// operation, never a standalone inventory write or queue-admission result.
    pub fn confirm_npc_inventory_committed(
        &mut self,
        ticket: &NpcInventoryTicket,
        receipt: &InventoryReceipt,
    ) -> Result<(), E> {
        if self.npcs.inventory_services.get(&receipt.operation) != Some(ticket)
            || ticket.inventory.operation != receipt.operation
        {
            return Err(E::Conflict);
        }
        self.npcs.validate_service(&ticket.npc)?;
        if let Some(ceremony) = self.npcs.enlightenments.get(&receipt.operation)
            && self
                .world
                .properties(ticket.inventory.actor)
                .is_none_or(|properties| properties.revision() != ceremony.expected_properties)
        {
            return Err(E::Conflict);
        }
        if ticket.enlightenment.is_some()
            && self
                .characters
                .get(ticket.inventory.actor)
                .is_none_or(|character| character.revision() != ticket.character_revision)
        {
            return Err(E::Conflict);
        }
        self.inventory
            .validate_receipt(receipt)
            .map_err(|_| E::Conflict)?;
        self.confirm_inventory_committed_with_containers(receipt, &ticket.containers)
            .map_err(|_| E::DurabilityPending)?;
        if let Some(ceremony) = self.npcs.enlightenments.remove(&receipt.operation) {
            self.world
                .release_vitals(ceremony_vital_token(receipt.operation));
            self.adopt_npc_enlightenment(ticket.inventory.actor, ceremony)?;
        }
        // Record adoption before resuming any row: capacity or a later owner
        // error must never cause the inventory effect to run twice.
        self.npcs
            .mark_service_adopted(&ticket.npc, NpcCompletion::Applied { post_delay: 0.0 })?;
        self.npcs.inventory_services.remove(&receipt.operation);
        self.confirm_npc_committed(&ticket.npc)
    }

    /// Only a definitely rolled-back joint operation permits releasing its item
    /// reservation. The authored row remains pending for an explicit retry.
    pub fn reject_npc_inventory(&mut self, ticket: &NpcInventoryTicket) -> Result<(), E> {
        let operation = ticket.inventory.operation;
        if self.npcs.inventory_services.get(&operation) != Some(ticket) {
            return Err(E::Conflict);
        }
        self.preflight_inventory_registries(operation, false)
            .map_err(|_| E::DurabilityPending)?;
        self.inventory.reject(operation).map_err(|_| E::Conflict)?;
        self.release_inventory_registries(operation)
            .map_err(|_| E::Conflict)?;
        self.npcs.inventory_services.remove(&operation);
        if self.npcs.enlightenments.remove(&operation).is_some() {
            self.world.release_vitals(ceremony_vital_token(operation));
        }
        Ok(())
    }
}
