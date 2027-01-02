//! One accepted inventory operation contains both the one-unit debit and
//! the grant. No detached Give may survive rejection of its source item.
use super::*;
use bace_inventory::{InventoryItem, propose_vendor_sale};

impl Kernel {
    pub(super) fn propose_item_reward(
        &mut self,
        context: ActionContext,
        item: EntityId,
        revision: u64,
        template: u32,
        reward: &InventoryItem,
        kind: ItemRewardKind,
    ) -> Result<HealingKitTicket, E> {
        let actor = context.actor;
        self.validate_contained_use(context, item, revision, template)?;
        if self.healing_kits.pending.len() >= self.healing_kits.capacity
            || self.world.has_reserved_vitals(actor)
            || self.magic.busy(actor)
            || self.combat.active(actor)
            || self.world.motion_busy(actor)
        {
            return Err(E::Busy);
        }
        if kind != ItemRewardKind::ToolEmote {
            if self
                .social
                .directory
                .presence(actor)
                .is_some_and(|p| p.olthoi)
            {
                return Err(E::Ownership);
            }
            if !self
                .world
                .actor_state(actor)
                .map_err(|_| E::Ownership)?
                .1
                .grounded()
            {
                return Err(E::Airborne);
            }
        }
        let create = kind == ItemRewardKind::UseCreateItem;
        if (!create
            && self
                .inventory
                .item(item)
                .is_none_or(|i| i.stack != 1 || i.maximum_stack != 1))
            || !self.available_generator_id(reward.id)
            || self.pets.reserves_identity(reward.id)
            || self.inventory.reserved(reward.id)
        {
            return Err(E::Stale);
        }
        self.characters
            .authorize(context, true)
            .map_err(|_| E::Ownership)?;
        let operation = self
            .stage_inventory(actor, |inventory| {
                let (items, containers) = inventory.carried_graph(actor)?;
                let view = InventoryView {
                    items: &items,
                    containers: &containers,
                };
                let proposal = if create {
                    bace_inventory::propose_use_create_item(actor, item, reward, view)?
                } else {
                    propose_vendor_sale(actor, &[(item, 1)], std::slice::from_ref(reward), view)?
                };
                inventory.reserve(actor, proposal)
            })
            .map_err(|error| {
                use bace_gameplay_api::InventoryRejection as I;
                match error {
                    I::Burden if create => E::RewardBurden,
                    I::Capacity if create && reward.pack_slot => E::RewardContainerSlotsFull,
                    I::Capacity if create => E::RewardPackFull,
                    _ => E::Capacity,
                }
            })?;
        self.claim_single_item_use(context, operation, None)
    }

    pub(super) fn claim_single_item_use(
        &mut self,
        context: ActionContext,
        operation: u64,
        owner_spell: Option<(EntityId, &crate::PreparedMagicDefinition)>,
    ) -> Result<HealingKitTicket, E> {
        self.claim_item_effect(context, operation, owner_spell, None)
    }

    pub(super) fn claim_item_effect(
        &mut self,
        context: ActionContext,
        operation: u64,
        owner_spell: Option<(EntityId, &crate::PreparedMagicDefinition)>,
        contract: Option<Box<ItemContractChange>>,
    ) -> Result<HealingKitTicket, E> {
        let actor = context.actor;
        let result = (|| {
            self.inventory.claim(operation).map_err(|_| E::Receipt)?;
            let inventory = self
                .inventory
                .pending_ticket(operation)
                .ok_or(E::Receipt)?
                .clone();
            let spell_change = match owner_spell {
                Some((pet, definition)) => Some(
                    self.prepare_registry_spell(actor, definition, operation, pet, b"pet_give")?
                        .ok_or(E::Content)?,
                ),
                None => contract
                    .as_deref()
                    .map(|change| self.item_contract_cooldown(actor, change))
                    .transpose()?,
            };
            let actor_revision = self
                .characters
                .reserve_healing_kit(actor, operation)
                .map_err(|_| E::Busy)?;
            Ok(HealingKitTicket {
                operation,
                context,
                target: actor,
                patient: None,
                learned_spell: None,
                contract,
                unlock: None,
                inventory: Some(inventory),
                actor_revision,
                spell_change,
                vitals: Vec::new(),
                proficiency: None,
                success: true,
                critical: false,
                heal_amount: 0,
                stamina_cost: 0,
            })
        })();
        match result {
            Ok(ticket) => {
                self.healing_kits.pending.insert(operation, ticket.clone());
                Ok(ticket)
            }
            Err(error) => {
                self.release_inventory_registries(operation)
                    .map_err(|_| E::Receipt)?;
                self.inventory.reject(operation).map_err(|_| E::Receipt)?;
                Err(error)
            }
        }
    }
}
