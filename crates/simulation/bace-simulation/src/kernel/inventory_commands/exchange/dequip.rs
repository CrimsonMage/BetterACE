//! ACE 47edade3 Player_Inventory.cs:3555–3606 adjusts partial stacks
//! in place. A whole equipped gift and each equipped trade offer use
//! TryDequipObjectWithNetworking (396–452, Player_Trade.cs:237–255).
//! Keep all wearable changes on the single reserved placement ticket.
use super::super::equipment::{dequip_mode, token};
use super::*;
mod evidence;
mod handin;
use crate::{PreparedEquipmentEffectInputs, PreparedEquipmentPhysical};
use bace_entity::EntityVital;
pub(in crate::kernel::inventory_commands) use handin::HandInGear;
use std::sync::Arc;

#[derive(Clone)]
pub(in crate::kernel::inventory_commands) struct Dequip {
    view: InventoryOperation,
    mode: u32,
    epoch: u16,
    prepared: Option<Arc<PreparedEquipmentPhysical>>,
}

impl Hold {
    pub(super) fn wearers(&self) -> Vec<(EntityId, u64)> {
        self.dequips
            .iter()
            .map(|d| (d.view.binding.actor, d.view.actor_revision))
            .collect()
    }

    pub(in crate::kernel::inventory_commands) fn owns_capture(
        &self,
        binding: CharacterBinding,
        revision: u64,
    ) -> bool {
        self.dequips
            .iter()
            .any(|d| d.view.binding == binding && d.view.actor_revision == revision)
    }
}

fn worn(place: ItemPlace, actor: EntityId) -> Option<u32> {
    match place {
        ItemPlace::Contained {
            container,
            equipped,
            ..
        } if container == actor && equipped != 0 => Some(equipped),
        _ => None,
    }
}

impl Kernel {
    pub(super) fn reserve_exchange_dequips(
        &mut self,
        parties: [CharacterBinding; 2],
        operation: u64,
        transfers: &[(EntityId, EntityId)],
    ) -> Result<Vec<Dequip>, E> {
        let mut wearers = Vec::new();
        for (index, binding) in parties.into_iter().enumerate() {
            let actor = binding.actor;
            let peer = parties[1 - index].actor;
            let mut changes = self
                .inventory
                .pending_ticket(operation)
                .ok_or(E::InvalidState)?
                .proposal
                .changes
                .iter()
                .filter(|c| {
                    c.before
                        .as_ref()
                        .and_then(|i| worn(i.place, actor))
                        .is_some()
                })
                .cloned()
                .collect::<Vec<_>>();
            if changes.is_empty() {
                continue;
            }
            // The trade offer order controls intermediate set tiers and health clamps.
            changes.sort_by_key(|c| {
                transfers
                    .iter()
                    .position(|pair| *pair == (c.after.id, actor))
            });
            let mode = self.world.combatant(actor).ok_or(E::NotBound)?.mode();
            let mut mode_after = None;
            for c in &changes {
                let before = c.before.as_ref().ok_or(E::InvalidState)?;
                if self.inventory.item(before.id) != Some(before)
                    || before.id != c.after.id
                    || before.template != c.after.template
                {
                    return Err(E::StaleSnapshot);
                }
                match c.after.place {
                    ItemPlace::Contained {
                        container,
                        equipped: 0,
                        ..
                    } if container == peer && transfers.contains(&(before.id, actor)) => {
                        let location = worn(before.place, actor).ok_or(E::InvalidEquip)?;
                        // Trades require peace. A gift may change the active stance.
                        mode_after = self
                            .dequip_mode_after(actor, location, mode)?
                            .or(mode_after);
                    }
                    place
                        if place == before.place
                            && c.after.stack > 0
                            && c.after.stack < before.stack => {}
                    _ => return Err(E::InvalidEquip),
                }
            }
            let first = &changes[0];
            let request = if worn(first.after.place, actor).is_some() {
                let before = first.before.as_ref().ok_or(E::InvalidState)?;
                InventoryRequest::SplitToContainer {
                    item: first.after.id,
                    container: peer,
                    placement: 0,
                    amount: i32::try_from(before.stack - first.after.stack)
                        .map_err(|_| E::InvalidCount)?,
                }
            } else {
                InventoryRequest::Move {
                    item: first.after.id,
                    container: peer,
                    placement: 0,
                }
            };
            let mut view = self.capture_inventory_operation(binding, operation, request)?;
            view.ticket.actor = actor;
            view.ticket.proposal.changes = changes;
            let relevant = |id| {
                id == actor
                    || view
                        .ticket
                        .proposal
                        .changes
                        .iter()
                        .any(|c| c.after.id == id)
            };
            view.ticket
                .proposal
                .participants
                .retain(|(id, _)| relevant(*id));
            view.enchantments.retain(|id, _| relevant(*id));
            view.equipment_mode_after = mode_after;
            let epoch = self
                .world
                .body(actor)
                .map_err(|_| E::NotBound)?
                .accepted()
                .epoch();
            wearers.push(Dequip {
                view,
                epoch,
                mode,
                prepared: None,
            });
        }
        if wearers.is_empty() {
            return Ok(wearers);
        }
        self.reserve_wearers(operation, &wearers)?;
        Ok(wearers)
    }

    fn dequip_mode_after(
        &self,
        actor: EntityId,
        location: u32,
        mode: u32,
    ) -> Result<Option<u32>, E> {
        if mode == 1 {
            return Ok(None);
        }
        let source = self
            .combat
            .physical_refresh_source(actor)
            .ok_or(E::InvalidState)?;
        let thrown = source.equipment.iter().any(|gear| {
            gear.location != location
                && matches!(gear.location, 0x100000 | 0x400000 | 0x2000000)
                && gear
                    .weenie
                    .properties
                    .ints
                    .iter()
                    .any(|p| p.id == 46 && p.value == 0x80)
        });
        Ok(dequip_mode(location, mode, thrown))
    }

    fn reserve_wearers(&mut self, operation: u64, wearers: &[Dequip]) -> Result<(), E> {
        let mut resources = Vec::new();
        for d in wearers {
            let actor = d.view.binding.actor;
            resources.extend(
                [EntityVital::Health, EntityVital::Stamina, EntityVital::Mana].map(|v| (actor, v)),
            );
        }
        self.world
            .reserve_vitals(&resources, token(operation))
            .map_err(|_| E::DurabilityPending)?;
        for (i, d) in wearers.iter().enumerate() {
            if self
                .characters
                .reserve_equipment(d.view.binding.actor, operation)
                .is_err()
            {
                for previous in &wearers[..i] {
                    self.characters
                        .finish_equipment(previous.view.binding.actor, operation, false);
                }
                self.world.release_vitals(token(operation));
                return Err(E::DurabilityPending);
            }
        }
        Ok(())
    }

    fn exchange_dequips(
        &mut self,
        parties: [CharacterBinding; 2],
        operation: u64,
        count: usize,
    ) -> Result<Vec<Dequip>, E> {
        let hold = self
            .inventory_commands
            .exchange_holds
            .get(&operation)
            .ok_or(E::InvalidState)?;
        if hold.parties != parties
            || hold.dequips.is_empty()
            || hold.dequips.len() != count
            || hold.trade && !self.inventory_commands.trades.paired(parties)
            || parties.iter().any(|p| {
                self.characters.entered_binding(p.actor) != Some(*p)
                    || !self.inventory.reserved(p.actor)
            })
        {
            return Err(E::OwnershipMismatch);
        }
        Ok(hold.dequips.clone())
    }

    fn stage_exchange_dequips(
        &mut self,
        operation: u64,
        wearers: Vec<Dequip>,
    ) -> Vec<InventoryOperation> {
        let views = wearers.iter().map(|d| d.view.clone()).collect();
        self.inventory_commands
            .exchange_holds
            .get_mut(&operation)
            .expect("matched exchange")
            .dequips = wearers;
        views
    }

    pub(super) fn prepare_exchange_effects(
        &mut self,
        parties: [CharacterBinding; 2],
        operation: u64,
        inputs: Vec<PreparedEquipmentEffectInputs>,
    ) -> Result<D, E> {
        let mut wearers = self.exchange_dequips(parties, operation, inputs.len())?;
        for d in &mut wearers {
            let actor = d.view.binding.actor;
            let input = inputs
                .iter()
                .find(|i| i.actor == actor)
                .ok_or(E::OwnershipMismatch)?;
            self.prepare_dequip_effects(d, input, true)?;
        }
        Ok(D::Effects(self.stage_exchange_dequips(operation, wearers)))
    }

    fn prepare_dequip_effects(
        &self,
        d: &mut Dequip,
        input: &PreparedEquipmentEffectInputs,
        transfer: bool,
    ) -> Result<(), E> {
        let actor = d.view.binding.actor;
        let operation = d.view.ticket.operation;
        if actor != input.actor
            || d.view.equipment.is_some()
            || d.view.actor_revision != input.before_revision
            || self.characters.equipment_operation(actor) != Some(operation)
            || self.inventory.equipped_items(actor).count() != input.items.len()
        {
            return Err(E::StaleSnapshot);
        }
        let proposal = &d.view.ticket.proposal;
        self.validate_dequip_sources(input, &d.view)?;
        let effects = self.equipment_effects_for_placement(actor, proposal, input, transfer)?;
        // Mana state may move to a reserved peer, never materialize on an
        // unrelated actor after its transfer preflight has already run.
        if transfer
            && effects
                .mana
                .iter()
                .any(|(_, before, after)| before.is_some() != after.is_some())
        {
            return Err(E::StaleSnapshot);
        }
        self.validate_equipment_effects(&effects, proposal)?;
        d.view.equipment_health_update = effects.properties.iter().any(|p| {
            input
                .items
                .iter()
                .any(|i| i.item == p.item && i.gear_health.is_some())
        });
        d.view.equipment = Some(Arc::new(effects));
        Ok(())
    }

    pub(super) fn prepare_exchange_physical(
        &mut self,
        parties: [CharacterBinding; 2],
        operation: u64,
        mut prepared: Vec<PreparedEquipmentPhysical>,
    ) -> Result<D, E> {
        let mut wearers = self.exchange_dequips(parties, operation, prepared.len())?;
        for d in &mut wearers {
            let actor = d.view.binding.actor;
            let index = prepared
                .iter()
                .position(|p| p.actor == actor)
                .ok_or(E::OwnershipMismatch)?;
            let profile = prepared.swap_remove(index);
            self.validate_exchange_equipment(d, &profile)?;
            self.prepare_equipment_candidate(&mut d.view, &profile)?;
            d.prepared = Some(Arc::new(profile));
        }
        self.preflight_wearers(&wearers)?;
        let batch = crate::PreparedMagicAssetBatch::join_equipment(wearers.iter().map(|d| {
            &d.prepared
                .as_ref()
                .expect("preflighted profile")
                .server_magic
        }))
        .map_err(|_| E::InvalidState)?;
        self.magic
            .register_instant_batch(batch)
            .map_err(|_| E::InvalidState)?;
        Ok(D::Prepared(self.stage_exchange_dequips(operation, wearers)))
    }

    fn validate_exchange_equipment(
        &self,
        d: &Dequip,
        profile: &PreparedEquipmentPhysical,
    ) -> Result<(), E> {
        let actor = d.view.binding.actor;
        if self
            .world
            .body(actor)
            .map_err(|_| E::NotBound)?
            .accepted()
            .epoch()
            != d.epoch
            || self
                .world
                .combatant(actor)
                .is_none_or(|v| v.mode() != d.mode || v.health() == 0)
            || self.world.is_in_portal_transit(actor)
            || self.characters.equipment_operation(actor) != Some(d.view.ticket.operation)
        {
            return Err(E::StaleSnapshot);
        }
        let mut count = 0;
        let previous = &self
            .vital_inputs
            .get(&actor)
            .ok_or(E::InvalidState)?
            .equipped_health;
        for current in self.inventory.equipped_items(actor) {
            let after = d
                .view
                .ticket
                .proposal
                .changes
                .iter()
                .find(|c| c.after.id == current.id)
                .map_or(current, |c| &c.after);
            let Some(location) = worn(after.place, actor) else {
                continue;
            };
            let stamp = (current.id.0, after.revision, location);
            if !profile.source.equipment.iter().any(|e| {
                (e.entity, e.revision, e.location) == stamp
                    && e.weenie.weenie_id == current.template
            }) || !profile
                .source
                .profile
                .equipment
                .iter()
                .any(|e| (e.entity, e.revision, e.location) == stamp)
                || !previous.iter().any(|row| {
                    row.0 == current.id && profile.vital_inputs.equipped_health.contains(row)
                })
            {
                return Err(E::InvalidEquip);
            }
            count += 1;
        }
        if profile.source.equipment.len() != count
            || profile.vital_inputs.equipped_health.len() != count
            || !evidence::matches_retained_items(profile)
        {
            return Err(E::InvalidEquip);
        }
        Ok(())
    }

    fn preflight_wearers(&self, wearers: &[Dequip]) -> Result<(), E> {
        let mut changed = Vec::new();
        for d in wearers {
            let actor = d.view.binding.actor;
            let prepared = d.prepared.as_ref().ok_or(E::InvalidState)?;
            self.validate_exchange_equipment(d, prepared)?;
            let (_, vitals) = self.validate_equipment_candidate(&d.view, prepared)?;
            if d.view.equipment_vitals.as_ref() != Some(&vitals) {
                return Err(E::StaleSnapshot);
            }
            if vitals.before[0] != vitals.after[0] {
                changed.push(actor);
            }
            if let Some((fence, quests)) = &d.view.item_quests {
                self.characters
                    .validate_npc_aggregate(actor, *fence)
                    .map_err(|_| E::InvalidState)?;
                self.npcs.validate_item_quests(actor, quests)?;
            }
        }
        self.world
            .validate_health_observations(changed)
            .map_err(|_| E::Capacity)
    }

    pub(in crate::kernel::inventory_commands) fn preflight_exchange_dequips(
        &self,
        operation: u64,
    ) -> Result<(), E> {
        let hold = self
            .inventory_commands
            .exchange_holds
            .get(&operation)
            .ok_or(E::InvalidState)?;
        let ticket = self
            .inventory
            .pending_ticket(operation)
            .ok_or(E::InvalidState)?;
        for change in &ticket.proposal.changes {
            if let Some(before) = &change.before
                && let ItemPlace::Contained {
                    container,
                    equipped,
                    ..
                } = before.place
                && equipped != 0
                && !hold.dequips.iter().any(|d| {
                    d.view.binding.actor == container
                        && d.view.ticket.proposal.changes.contains(change)
                })
            {
                return Err(E::InvalidEquip);
            }
        }
        self.preflight_wearers(&hold.dequips)
    }

    fn finish_wearer(
        &mut self,
        operation: u64,
        d: Dequip,
        committed: bool,
    ) -> Option<(EntityId, u16, u32)> {
        let mut motion = None;
        let actor = d.view.binding.actor;
        if committed {
            let prepared = d.prepared.expect("preflighted transfer profile");
            self.adopt_equipment_candidate(&d.view, &prepared);
            if let Some((_, changes)) = d.view.item_quests {
                self.npcs.adopt_item_quests(actor, changes);
            }
            if let Some((_, _, _, command)) = prepared.item_motion {
                motion = Some((actor, d.epoch, command));
            }
        }
        self.characters
            .finish_equipment(actor, operation, committed);
        motion
    }

    pub(in crate::kernel::inventory_commands) fn finish_exchange_dequips(
        &mut self,
        operation: u64,
        committed: bool,
    ) {
        let hold = self
            .inventory_commands
            .exchange_holds
            .get_mut(&operation)
            .expect("reserved exchange");
        let mut motions = Vec::new();
        for d in std::mem::take(&mut hold.dequips) {
            if let Some(motion) = self.finish_wearer(operation, d, committed) {
                motions.push(motion);
            }
        }
        self.world.release_vitals(token(operation));
        self.inventory_commands
            .exchange_holds
            .get_mut(&operation)
            .expect("retained exchange")
            .motions = motions;
    }
}

#[cfg(test)]
mod tests;
