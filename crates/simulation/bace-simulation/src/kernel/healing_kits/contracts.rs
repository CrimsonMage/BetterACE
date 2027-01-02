//! ACE Gem.UseGem adds a contract and consumes the gem. The distinct
//! ActivationResponse.Emote path also stamps a quest.
//! Refuse a full registry before charging the source.
use super::*;
use crate::{ItemExperienceRegistryChange, MagicEvent};

impl Kernel {
    pub(super) fn propose_contract_item(
        &mut self,
        context: ActionContext,
        item: EntityId,
        revision: u64,
        profile: PreparedItemContract,
    ) -> Result<HealingKitTicket, E> {
        let actor = context.actor;
        self.validate_contained_use(context, item, revision, profile.template)?;
        if self.healing_kits.pending.len() >= self.healing_kits.capacity
            || self.world.has_reserved_vitals(actor)
            || self.magic.busy(actor)
            || self.combat.active(actor)
            || self.world.motion_busy(actor)
        {
            return Err(E::Busy);
        }
        if self
            .social
            .directory
            .presence(actor)
            .is_some_and(|p| p.olthoi)
        {
            return Err(E::Ownership);
        }
        if self
            .inventory
            .item(item)
            .is_none_or(|i| i.stack != 1 || i.maximum_stack != 1)
        {
            return Err(E::Stale);
        }
        if profile.quest.is_none()
            && !self
                .world
                .actor_state(actor)
                .map_err(|_| E::Ownership)?
                .1
                .grounded()
        {
            return Err(E::Airborne);
        }
        let stamp = self
            .npcs
            .propose_contract_stamp(actor, profile.contract, profile.quest.as_deref(), self.tick)
            .map_err(|_| E::Content)?;
        let membership = self
            .characters
            .contracts(actor)
            .ok_or(E::Ownership)?
            .propose(profile.contract, true, true)
            .map_err(|e| match e {
                bace_quests::ContractError::Full if profile.quest.is_none() => {
                    E::ContractListFull(profile.contract)
                }
                _ => E::Capacity,
            })?;
        self.characters
            .authorize(context, true)
            .map_err(|_| E::Ownership)?;
        let operation = self
            .propose_item_take(actor, item, 1)
            .map_err(|_| E::Busy)?;
        self.claim_item_effect(
            context,
            operation,
            None,
            Some(Box::new(ItemContractChange {
                source: item,
                profile,
                membership,
                stamp,
            })),
        )
    }

    pub(super) fn item_contract_cooldown(
        &self,
        actor: EntityId,
        change: &ItemContractChange,
    ) -> Result<Arc<ItemExperienceRegistryChange>, E> {
        let registry = self.magic.registry(actor).ok_or(E::Content)?;
        let cooldown = registry
            .propose_cooldown(
                change.profile.group,
                change.source.0,
                change.profile.seconds,
            )
            .map_err(|_| E::Cooldown)?;
        let after = registry.preview(&cooldown).map_err(|_| E::Content)?;
        let entry = after.last().ok_or(E::Content)?.clone();
        let patch = ItemExperienceRegistryChange {
            actor,
            capacity: registry.capacity(),
            before_revision: registry.revision(),
            before: registry.entries().to_vec(),
            after_revision: registry.revision().checked_add(1).ok_or(E::Content)?,
            after,
            events: vec![MagicEvent::Enchantment { actor, entry }],
        };
        self.validate_food_spell(actor, &patch)?;
        Ok(Arc::new(patch))
    }
}
