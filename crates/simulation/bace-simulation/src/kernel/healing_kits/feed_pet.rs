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
            creature_type,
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
        // ACE 47edade3 Player_Inventory.cs:3397–3402 checks the recipient's
        // CreatureType before executing a Give emote, including passive pets.
        if creature_type != Some(1) && self.social_presence(actor).is_some_and(|p| p.olthoi) {
            return Err(E::Cowers);
        }
        let definition = spell.prepared.spell.clone();
        self.characters
            .authorize(context, true)
            .map_err(|_| E::Ownership)?;
        let operation = self
            .propose_item_take(actor, item, 1)
            .map_err(|_| E::Busy)?;
        self.claim_single_item_use(context, operation, Some((pet, &definition)))
    }
}
