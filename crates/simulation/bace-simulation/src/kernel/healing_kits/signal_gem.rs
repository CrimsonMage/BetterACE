//! ACE Gem.ActOnUse returns after EmitSignal, even without listeners.
//! OnActivate starts the shared item cooldown. Nothing is consumed.
use super::*;
use crate::SkillDeviceError;
use bace_gameplay_api::CharacterBinding;
use bace_inventory::ActivationFailure;

impl Kernel {
    pub(super) fn use_signal_gem(
        &mut self,
        context: ActionContext,
        item: EntityId,
        revision: u64,
        identity: ([u8; 16], u64),
        profile: PreparedSignalGem,
    ) -> Result<D, E> {
        let actor = context.actor;
        if self.characters.entered_binding(actor)
            != Some(CharacterBinding {
                actor,
                account: context.account,
                session: context.session,
            })
            || !self.inventory.owned(actor, item)
        {
            return Err(E::Ownership);
        }
        let gem = self.inventory.item(item).ok_or(E::Ownership)?;
        if gem.revision != revision
            || gem.template != profile.template
            || gem.stack == 0
            || !matches!(gem.place, ItemPlace::Contained { equipped: 0, .. })
            || gem.active_pet
            || gem.trade_reserved
            || gem.is_container
        {
            return Err(E::Stale);
        }
        if self.characters.reserved(actor)
            || self.inventory.reserved(item)
            || self.inventory.reserved(actor)
            || self.healing_kits.animations.contains_key(&actor)
            || self.magic.busy(actor)
            || self.combat.active(actor)
            || self.player_death_pending(actor)
            || self.world.combatant(actor).is_none_or(|c| c.health() == 0)
            || self.world.is_in_portal_transit(actor)
            || self.world.motion_busy(actor)
            || self.magic.registry_reserved(actor)
            || self.magic.registry_failure(actor).is_some()
        {
            return Err(E::Busy);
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
        self.characters
            .authorize(context, true)
            .map_err(|_| E::Ownership)?;
        self.prepare_inventory_time().map_err(|_| E::Busy)?;
        if !self.magic.can_accept() {
            return Err(E::Capacity);
        }
        self.check_skill_device_activation(actor, &profile.activation)
            .map_err(|error| match error {
                SkillDeviceError::Activation(ActivationFailure::Cooldown) => E::Cooldown,
                _ => E::Ownership,
            })?;
        let group = profile
            .activation
            .cooldown
            .and_then(|v| u16::try_from(v).ok())
            .ok_or(E::Content)?;
        let cooldown = self
            .magic
            .registry(actor)
            .ok_or(E::Content)?
            .propose_cooldown(group, item.0, profile.seconds)
            .map_err(|_| E::Capacity)?;
        // Prepare every listener atomically. Neither user items nor magic state
        // can change between cooldown preflight and adoption on this owner.
        let recipients = self
            .npcs
            .emit_local_signal(
                &self.world,
                self.tick,
                &self.inventory,
                actor,
                identity,
                &profile.signal,
            )
            .map_err(|_| E::Content)?;
        self.magic.adopt_skill_device_cooldown(actor, cooldown);
        Ok(D::Signaled {
            recipients,
            announcement: profile.announcement,
        })
    }
}
