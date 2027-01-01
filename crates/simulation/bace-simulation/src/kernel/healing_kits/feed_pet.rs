//! ACE Player_Inventory.GiveObjectToNPC removes one unit for a matching Give
//! emote. The actor must be the current owner so both changes use one receipt.
use super::*;
use crate::pets::PassiveTrigger;

impl Kernel {
    pub(super) fn propose_pet_give(
        &mut self,
        context: ActionContext,
        item: EntityId,
        revision: u64,
        pet: EntityId,
        amount: u32,
    ) -> Result<HealingKitTicket, E> {
        let actor = context.actor;
        if self.healing_kits.pending.len() >= self.healing_kits.capacity
            || self.healing_kits.animations.contains_key(&actor)
            || self.characters.reserved(actor)
            || self.inventory.reserved(actor)
            || self.world.has_reserved_vitals(actor)
            || self.player_death_pending(actor)
            || self.combat.active(actor)
            || self.magic.busy(actor)
            || self.world.combatant(actor).is_none_or(|c| c.health() == 0)
            || self.world.is_in_portal_transit(actor)
            || self.world.is_in_portal_transit(pet)
            || self.world.actor_region_dormant(pet)
            || self.pets.retiring.values().any(|id| *id == pet)
        {
            return Err(E::Busy);
        }
        let active = self
            .pets
            .active_passive
            .get(&pet)
            .ok_or(E::UnsupportedTarget)?;
        let spell = active.owner_spell.as_ref().ok_or(E::UnsupportedTarget)?;
        let PassiveTrigger::Give {
            item: template,
            radius,
            ..
        } = spell.prepared.trigger
        else {
            return Err(E::UnsupportedTarget);
        };
        if active.owner != actor
            || self.characters.entered_binding(actor) != Some(spell.owner)
            || self.pets.provenance.get(&pet) != Some(&actor)
            || !self.inventory.owned(actor, active.device)
            || self
                .inventory
                .item(active.device)
                .is_none_or(|i| !i.active_pet)
            || self.inventory.reserved(active.device)
            || !world_use::within_use_radius(&self.world, actor, pet, radius)
                .map_err(|_| E::UnsupportedTarget)?
        {
            return Err(E::Ownership);
        }
        let gift = self.inventory.item(item).ok_or(E::Ownership)?;
        if !self.inventory.owned(actor, item)
            || !matches!(gift.place, ItemPlace::Contained { equipped: 0, .. })
            || gift.template != template
            || gift.is_container
            || gift.active_pet
            || gift.trade_reserved
        {
            return Err(E::Ownership);
        }
        if gift.revision != revision
            || amount == 0
            || amount > gift.stack
            || self.inventory.reserved(item)
        {
            return Err(E::Stale);
        }
        let definition = spell.prepared.spell.clone();
        self.characters
            .authorize(context, true)
            .map_err(|_| E::Ownership)?;
        let operation = self
            .propose_item_take(actor, item, 1)
            .map_err(|_| E::Busy)?;
        let proposed = (|| {
            self.inventory.claim(operation).map_err(|_| E::Receipt)?;
            let inventory = self
                .inventory
                .pending_ticket(operation)
                .ok_or(E::Receipt)?
                .clone();
            let change = self
                .prepare_registry_spell(actor, &definition, operation, pet, b"pet_give")?
                .ok_or(E::Content)?;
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
                unlock: None,
                inventory: Some(inventory),
                actor_revision,
                spell_change: Some(change),
                vitals: Vec::new(),
                proficiency: None,
                success: true,
                critical: false,
                heal_amount: 0,
                stamina_cost: 0,
            })
        })();
        match proposed {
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
