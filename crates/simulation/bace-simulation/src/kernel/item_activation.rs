//! ACE Player_Use.HandleActionUseWithTarget -> Player_Magic.CreatePlayerSpell.
//! Only ItemType.Creature targets are admitted by the current caster templates.
use super::*;
use crate::ItemActivation;
use bace_gameplay_api::{
    CastChange, CastOrigin, CastRejection as E, CastRequest, InventoryRejection as I,
};
use bace_inventory::{ItemChange, ItemPlace, ManaChange, ManaCharge};

impl Kernel {
    pub(super) fn activate_item_spell(
        &mut self,
        context: ActionContext,
        request: CastRequest,
        activation: Box<ItemActivation>,
        program: crate::PreparedActorMagicProgram,
    ) -> Result<CastChange, E> {
        let actor = context.actor;
        let CastRequest::Targeted { target, spell } = request else {
            return Err(E::InvalidTarget);
        };
        if program.binding.actor != actor
            || program.binding.session != context.session
            || program.binding.account != context.account
            || !self.characters.binding_matches(program.binding)
        {
            return Err(E::NotBound);
        }
        if self.characters.reserved(actor)
            || self.inventory.reserved(actor)
            || self.npcs.reserved(actor)
            || self.housing.reserved(actor)
            || self.portals.reserved(actor)
            || self.recall_busy(actor)
            || self.combat.active(actor)
            || self.world.has_pending_action_motion(actor)
            || self.magic.busy(actor)
            || self.equipment_mana_pending(actor)
        {
            return Err(E::Busy);
        }
        self.characters
            .authorize(context, self.world.body(actor).is_ok())
            .map_err(|e| match e {
                ProgressionActionRejection::StaleSequence => E::StaleSequence,
                ProgressionActionRejection::MissingActor => E::MissingActor,
                _ => E::NotBound,
            })?;
        if self
            .world
            .combatant(actor)
            .is_none_or(|c| !c.profile().player || c.mode() != 8)
            || self
                .characters
                .get(actor)
                .is_none_or(|c| c.revision() != program.expected_character_revision)
            || spell != activation.spell
        {
            return Err(E::InvalidState);
        }
        let target_incarnation = self
            .world
            .combatant(target)
            .ok_or(E::InvalidTarget)?
            .incarnation();
        // ACE Player_Magic.IsInvalidTarget forbids negative self redirects.
        if self.world.is_in_portal_transit(target)
            || (actor == target && program.definition.redirects_to_shield())
            || ((activation.usable >> 16 == 0x0a || program.definition.flags & 8 != 0)
                && actor != target)
        {
            return Err(E::InvalidTarget);
        }
        let mana = self.activation_mana(actor, &activation)?;
        let item = self.magic.item_program(
            activation,
            mana.current.ok_or(E::InvalidState)? as u32,
            target_incarnation,
            program,
        )?;
        self.magic.apply_source(
            CastOrigin::Player(context),
            request,
            Some(item),
            &mut self.world,
            self.tick as f64 / 30.,
            &self.combat,
            &self.fellowships,
            Some((&self.characters, self.tick)),
        )
    }

    fn activation_mana(&self, actor: EntityId, source: &ItemActivation) -> Result<ManaCharge, E> {
        let item = self
            .inventory
            .item(source.item)
            .ok_or(E::OwnershipMismatch)?;
        let ItemPlace::Contained {
            container,
            equipped,
            ..
        } = item.place
        else {
            return Err(E::OwnershipMismatch);
        };
        if !self.inventory.owned(actor, source.item)
            || self.inventory.reserved(source.item)
            || item.template != source.template
            || item.revision != source.revision
            || item.trade_reserved
            || item.is_container
            || item.active_pet
            || item.stack != 1
            || !matches!(source.usable, 0x600004 | 0x600008 | 0x0a0004)
            || (source.usable & 4 != 0 || equipped != 0)
                && (container != actor || equipped != 0x01000000)
        {
            return Err(E::OwnershipMismatch);
        }
        if source.requirements != Default::default() {
            self.check_inventory_item_activation(actor, &source.requirements)
                .map_err(|_| E::InvalidState)?;
        }
        let item = self
            .equipment_mana
            .players
            .get(&actor)
            .and_then(|p| p.items.get(&source.item))
            .ok_or(E::MissingAssets)?;
        if !matches!((item.current,item.maximum),(Some(c),Some(m)) if c>=0 && c<=m) {
            return Err(E::InvalidState);
        }
        Ok(ManaCharge {
            current: item.current,
            maximum: item.maximum,
        })
    }

    pub(super) fn propose_item_debit(
        &mut self,
        actor: EntityId,
        source: &ItemActivation,
        cost: u32,
    ) -> Result<(u64, ManaChange), E> {
        let before = self.activation_mana(actor, source)?;
        let balance = before.current.ok_or(E::InvalidState)? as u32;
        let after = ManaCharge {
            current: Some(balance.checked_sub(cost).ok_or(E::InsufficientMana)? as i32),
            ..before
        };
        let item = self
            .inventory
            .item(source.item)
            .ok_or(E::OwnershipMismatch)?
            .clone();
        let mut revised = item.clone();
        revised.revision = revised.revision.checked_add(1).ok_or(E::InvalidState)?;
        let items: Vec<_> = self
            .inventory
            .items()
            .filter(|i| self.inventory.owned(actor, i.id))
            .cloned()
            .collect();
        let containers: Vec<_> = self
            .inventory
            .containers()
            .filter(|c| c.root_owner == Some(actor))
            .copied()
            .collect();
        let proposal = bace_inventory::propose_item_changes(
            actor,
            vec![ItemChange {
                before: Some(item),
                after: revised,
            }],
            bace_inventory::InventoryView {
                items: &items,
                containers: &containers,
            },
        )
        .map_err(|_| E::InvalidState)?;
        let operation = self
            .stage_inventory(actor, |inventory| inventory.reserve(actor, proposal))
            .map_err(|error| match error {
                I::Capacity | I::DurabilityPending => E::Busy,
                _ => E::InvalidState,
            })?;
        Ok((
            operation,
            ManaChange {
                item: source.item,
                before,
                after,
            },
        ))
    }
    pub(super) fn validate_item_debit(&self, actor: EntityId, change: ManaChange) -> Result<(), I> {
        if !self.inventory.reserved(change.item)
            || self
                .equipment_mana
                .players
                .get(&actor)
                .and_then(|p| p.items.get(&change.item))
                .is_none_or(|i| {
                    i.current != change.before.current || i.maximum != change.before.maximum
                })
        {
            return Err(I::DurabilityPending);
        }
        Ok(())
    }
    pub(super) fn adopt_item_debit(&mut self, actor: EntityId, change: ManaChange) {
        self.equipment_mana
            .players
            .get_mut(&actor)
            .and_then(|p| p.items.get_mut(&change.item))
            .expect("reserved item debit")
            .current = change.after.current;
    }
}

#[cfg(test)]
mod tests;
