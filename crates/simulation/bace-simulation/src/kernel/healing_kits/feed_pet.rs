//! ACE Player_Inventory.GiveObjectToNPC removes one unit for a matching Give
//! emote. The actor must be the current owner so both changes use one receipt.
use super::*;
use crate::kernel::npc::player_use::PetOffer;
use crate::pets::PassiveTrigger;

impl Kernel {
    pub(super) fn begin_pet_give(
        &mut self,
        context: ActionContext,
        correlation: u64,
        pet: EntityId,
        item: EntityId,
        revision: u64,
        amount: u32,
    ) -> Result<D, E> {
        let active = self
            .pets
            .active_passive
            .get(&pet)
            .ok_or(E::UnsupportedTarget)?;
        let spell = active.owner_spell.as_ref().ok_or(E::UnsupportedTarget)?;
        let PassiveTrigger::Give { radius, .. } = spell.prepared.trigger else {
            return Err(E::UnsupportedTarget);
        };
        let offer = PetOffer {
            correlation,
            item,
            revision,
            amount,
            radius,
            device: active.device,
            device_revision: self
                .inventory
                .item(active.device)
                .ok_or(E::Ownership)?
                .revision,
            epoch: self
                .world
                .body(context.actor)
                .map_err(|_| E::Ownership)?
                .accepted()
                .epoch(),
        };
        let reachable = self.pet_give_in_range(context, pet, offer)?;
        self.characters
            .authorize(context, true)
            .map_err(|_| E::Ownership)?;
        if !reachable {
            self.walk_to_pet(context, pet, offer)
                .map_err(|_| E::MotionDisrupted)?;
            return Ok(D::Approaching);
        }
        self.finish_pet_give(context, pet, item)
    }

    pub(super) fn poll_pet_give(
        &mut self,
        context: ActionContext,
        correlation: u64,
        pet: EntityId,
        cancel: bool,
    ) -> Result<D, E> {
        match self
            .poll_walk_to_pet(context, pet, correlation, cancel)
            .map_err(|_| E::MotionDisrupted)?
        {
            None => Ok(D::Approaching),
            Some(offer) => self.finish_pet_give(context, pet, offer.item),
        }
    }

    // Player_Inventory.cs:3190–3257. Before starting and on every poll,
    // require the same session, device activation, stack and accepted body.
    pub(in crate::kernel) fn pet_give_in_range(
        &self,
        context: ActionContext,
        pet: EntityId,
        offer: PetOffer,
    ) -> Result<bool, E> {
        let PetOffer {
            item,
            revision,
            amount,
            ..
        } = offer;
        let actor = context.actor;
        if self.healing_kits.pending.len() >= self.healing_kits.capacity
            || self.healing_kits.animations.contains_key(&actor)
            || self.characters.reserved(actor)
            || self.inventory.reserved(actor)
            || self.world.has_reserved_vitals(actor)
            || self.player_death_pending(actor)
            || self.combat.active(actor)
            || self.magic.busy(actor)
            || self.recall_busy(actor)
            || self.world.motion_busy(actor)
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
            || spell.owner.account != context.account
            || spell.owner.session != context.session
            || active.device != offer.device
            || self
                .world
                .body(actor)
                .map_err(|_| E::Ownership)?
                .accepted()
                .epoch()
                != offer.epoch
            || self.pets.provenance.get(&pet) != Some(&actor)
            || !self.inventory.owned(actor, active.device)
            || self
                .inventory
                .item(active.device)
                .is_none_or(|i| !i.active_pet || i.revision != offer.device_revision)
            || self.inventory.reserved(active.device)
            || radius != offer.radius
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
        world_use::within_use_radius(&self.world, actor, pet, radius)
            .map_err(|_| E::UnsupportedTarget)
    }

    fn finish_pet_give(
        &mut self,
        context: ActionContext,
        pet: EntityId,
        item: EntityId,
    ) -> Result<D, E> {
        let actor = context.actor;
        let spell = self
            .pets
            .active_passive
            .get(&pet)
            .and_then(|a| a.owner_spell.as_ref())
            .ok_or(E::UnsupportedTarget)?;
        let PassiveTrigger::Give { creature_type, .. } = spell.prepared.trigger else {
            return Err(E::UnsupportedTarget);
        };
        // ACE 47edade3 Player_Inventory.cs:3397–3402 checks the recipient's
        // CreatureType before executing a Give emote, including passive pets.
        if creature_type != Some(1) && self.social_presence(actor).is_some_and(|p| p.olthoi) {
            return Err(E::Cowers);
        }
        let definition = spell.prepared.spell.clone();
        let operation = self
            .propose_item_take(actor, item, 1)
            .map_err(|_| E::Busy)?;
        self.claim_single_item_use(context, operation, Some((pet, &definition)))
            .map(D::Proposed)
    }
}
