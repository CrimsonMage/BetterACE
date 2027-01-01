//! ACE Key.HandleActionUseOnTarget and UnlockerHelper.ConsumeUnlocker.
//! One owner stages the source, player and transient lock together.
use super::*;
use bace_interactions::{KeyCharge, KeyState, KeyTarget, KeyUseError, plan_key_unlock};
use bace_inventory::{InventoryItem, InventoryProposal, InventoryView, ItemChange};

fn effective_skill(current: u32, pick: crate::PreparedLockpick) -> Result<i32, E> {
    let multiplier = if pick.multiplier > 1. {
        1. + pick.multiplier * 0.01
    } else {
        pick.multiplier
    };
    let effective = (f64::from(current) * multiplier + f64::from(pick.additive)).round_ties_even();
    if !effective.is_finite() || effective > f64::from(i32::MAX) {
        return Err(E::Content);
    }
    Ok(effective.max(0.) as i32)
}

impl Kernel {
    fn pick_contest(
        &mut self,
        actor: EntityId,
        operation: u64,
        contest: Option<(i32, i32)>,
    ) -> Result<(bool, Option<crate::CraftingProficiency>), E> {
        let Some((effective, resistance)) = contest else {
            return Ok((true, None));
        };
        let mut stream = self
            .combat
            .healing_stream(operation)
            .map_err(|_| E::Content)?
            .fork(b"lockpick", 0)
            .map_err(|_| E::Content)?;
        let draw =
            (stream.next_u64().map_err(|_| E::Capacity)? >> 11) as f64 / (1_u64 << 53) as f64;
        if draw >= bace_combat::skill_chance(effective, resistance).map_err(|_| E::Content)? {
            return Ok((false, None));
        }
        let proficiency = self.item_use_proficiency(actor, 23, Some(resistance as u32))?;
        if let Some(p) = &proficiency
            && !p.vitals.is_empty()
        {
            let resources: Vec<_> = p.vitals.iter().map(|v| (v.actor, v.vital)).collect();
            self.world
                .reserve_vitals(&resources, token(operation))
                .map_err(|_| E::Busy)?;
            self.world
                .validate_vital_batch_reserved(&p.vitals, None, token(operation))
                .map_err(|_| E::Busy)?;
        }
        Ok((true, proficiency))
    }

    pub(super) fn propose_key(
        &mut self,
        context: ActionContext,
        item: EntityId,
        item_revision: u64,
        target: EntityId,
        profile: &PreparedKey,
    ) -> Result<HealingKitTicket, E> {
        let actor = context.actor;
        if self
            .characters
            .entered_binding(actor)
            .is_none_or(|b| b.account != context.account || b.session != context.session)
        {
            return Err(E::Ownership);
        }
        if self.characters.reserved(actor)
            || self.inventory.reserved(actor)
            || self.healing_kits.animations.contains_key(&actor)
            || self.healing_kits.pending.len() >= self.healing_kits.capacity
            || self.magic.busy(actor)
            || self.combat.active(actor)
            || self.player_death_pending(actor)
            || self.world.has_reserved_vitals(actor)
            || self.world.is_in_portal_transit(actor)
            || self.world.combatant(actor).is_none_or(|c| c.health() == 0)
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
        let source = self.inventory.item(item).ok_or(E::Ownership)?;
        if !self.inventory.owned(actor, item)
            || !matches!(source.place, ItemPlace::Contained { equipped: 0, .. })
            || source.is_container
            || source.active_pet
            || source.trade_reserved
            || source.stack != 1
        {
            return Err(E::Ownership);
        }
        if source.revision != item_revision || self.inventory.reserved(item) {
            return Err(E::Stale);
        }
        if let Some(requirements) = &profile.activation {
            self.check_inventory_item_activation(actor, requirements)
                .map_err(|_| E::Ownership)?;
        }
        if self.world.actor_region_dormant(target)
            || self.world.door(target).is_some_and(|door| {
                self.region_unloads
                    .pending
                    .contains_key(&((door.cell.0 >> 16) as u16))
            })
        {
            return Err(E::Busy);
        }
        let lock = if let Some(state) = self.doors.lock_state(target) {
            if !self.doors.key_in_range(&self.world, actor, target) {
                return Err(E::Key(KeyUseError::OutOfRange));
            }
            KeyTarget::Door(state)
        } else if let Some(state) = self.chests.lock_state(target) {
            if !self.chests.in_range(&self.world, actor, target) {
                return Err(E::Key(KeyUseError::OutOfRange));
            }
            KeyTarget::Chest(state)
        } else {
            return Err(E::Key(KeyUseError::CannotLockOrUnlock));
        };
        let tool = KeyState {
            code: profile.code.as_deref(),
            opens_any_lock: profile.opens_any_lock,
            unlimited_use: profile.unlimited_use,
            structure: source.structure,
            max_structure: profile.max_structure,
            value: source.unit_value,
            template_value: profile.template_value,
            template_max_structure: profile.template_max_structure,
        };
        let (plan, contest) = if let Some(pick) = profile.pick {
            let skill = self
                .combat
                .skills
                .get(&actor)
                .and_then(|s| s.values.get(&23))
                .filter(|s| {
                    matches!(
                        s.advancement,
                        SkillAdvancement::Trained | SkillAdvancement::Specialized
                    )
                })
                .ok_or(E::Key(KeyUseError::NotTrained))?;
            let (plan, resist) = tool.plan_pick(lock, pick.resistance).map_err(E::Key)?;
            (plan, Some((effective_skill(skill.current, pick)?, resist)))
        } else {
            (plan_key_unlock(tool, lock).map_err(E::Key)?, None)
        };
        let proposal = self.key_inventory_proposal(actor, source, plan.charge)?;
        let operation = self
            .stage_inventory(actor, |inventory| inventory.reserve(actor, proposal))
            .map_err(|_| E::Busy)?;
        let held = if plan.record_chest_unlocker {
            self.chests.reserve_unlock(target, operation)
        } else {
            self.doors.reserve_unlock(target, operation)
        };
        let result = if held && self.inventory.claim(operation).is_ok() {
            self.pick_contest(actor, operation, contest)
                .and_then(|(success, proficiency)| {
                    let revision = self
                        .characters
                        .reserve_healing_kit(actor, operation)
                        .map_err(|_| E::Busy)?;
                    Ok((revision, success, proficiency))
                })
        } else {
            Err(E::Busy)
        };
        let Ok((actor_revision, success, proficiency)) = result else {
            self.world.release_vitals(token(operation));
            if held {
                self.finish_lock(target, operation, None);
            }
            self.release_inventory_registries(operation)
                .map_err(|_| E::Receipt)?;
            self.inventory.reject(operation).map_err(|_| E::Receipt)?;
            return Err(result.unwrap_err());
        };
        let inventory = (plan.charge != KeyCharge::Unchanged).then(|| {
            self.inventory
                .pending_ticket(operation)
                .expect("claimed key operation")
                .clone()
        });
        let ticket = HealingKitTicket {
            operation,
            context,
            target: actor,
            patient: None,
            unlock: Some(target),
            learned_spell: None,
            contract: None,
            inventory,
            actor_revision,
            vitals: proficiency
                .as_ref()
                .map(|p| p.vitals.clone())
                .unwrap_or_default(),
            spell_change: None,
            proficiency,
            success,
            critical: false,
            heal_amount: 0,
            stamina_cost: 0,
        };
        self.healing_kits.pending.insert(operation, ticket.clone());
        Ok(ticket)
    }

    fn key_inventory_proposal(
        &self,
        actor: EntityId,
        source: &InventoryItem,
        charge: KeyCharge,
    ) -> Result<InventoryProposal, E> {
        let mut after = source.clone();
        match charge {
            KeyCharge::Unchanged => {
                return Ok(InventoryProposal {
                    changes: vec![],
                    participants: vec![(source.id, source.revision)],
                    actor_burden: 0,
                    requires_pickup_motion: false,
                });
            }
            KeyCharge::Update { structure, value } => {
                after.structure = Some(structure);
                after.unit_value = value;
            }
            KeyCharge::ConsumeOne => {
                after.structure = Some(0);
                after.stack = 0;
                after.place = ItemPlace::Removed;
            }
        }
        after.revision = source.revision.checked_add(1).ok_or(E::Capacity)?;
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
        bace_inventory::propose_item_changes(
            actor,
            vec![ItemChange {
                before: Some(source.clone()),
                after,
            }],
            InventoryView {
                items: &items,
                containers: &containers,
            },
        )
        .map_err(|_| E::Content)
    }

    pub(super) fn validate_key_hold(&self, ticket: &HealingKitTicket) -> Result<(), E> {
        if let Some(target) = ticket.unlock
            && !self.doors.holds_unlock(target, ticket.operation)
            && !self.chests.holds_unlock(target, ticket.operation)
        {
            return Err(E::Receipt);
        }
        Ok(())
    }

    pub(super) fn finish_key_hold(&mut self, ticket: &HealingKitTicket, committed: bool) {
        if let Some(target) = ticket.unlock {
            self.finish_lock(
                target,
                ticket.operation,
                (committed && ticket.success).then_some(ticket.context.actor),
            );
        }
    }

    fn finish_lock(&mut self, target: EntityId, operation: u64, actor: Option<EntityId>) {
        if self.doors.holds_unlock(target, operation) {
            self.doors.finish_unlock(target, operation, actor.is_some());
        } else {
            self.chests
                .finish_unlock(target, operation, actor, self.tick);
        }
    }
}

#[cfg(test)]
mod tests;
