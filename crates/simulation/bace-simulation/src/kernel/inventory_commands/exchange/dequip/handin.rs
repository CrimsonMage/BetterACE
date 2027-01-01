//! ACE Player_Inventory.cs:3417–3477,3555–3606. A Give consumes the
//! selected amount. Only the last unit leaves the equipment slot. The NPC
//! checkpoint and the equipment candidate share a single inventory receipt.
use super::*;

pub(in crate::kernel::inventory_commands) enum HandInGear {
    Held(Box<Dequip>),
    // Source restoration can be retried after inventory adoption. Keep the
    // motion until the checkpoint succeeds, without reapplying the effects.
    Motion(EntityId, u16, u32),
}

impl Kernel {
    pub(in crate::kernel) fn reserve_handin_equipment(
        &mut self,
        operation: u64,
        actor: EntityId,
        item: EntityId,
        source: EntityId,
        accepted: u32,
    ) -> Result<(), E> {
        let before = self.inventory.item(item).ok_or(E::MissingItem)?;
        let Some(location) = worn(before.place, actor) else {
            return Ok(());
        };
        if accepted == 0 {
            return Ok(());
        }
        if self.recall_busy(actor)
            || self.magic.busy(actor)
            || self.combat.active(actor)
            || self.equipment_mana_pending(actor)
            || self.world.motion_busy(actor)
            || self.portals.reserved(actor)
            || self
                .inventory_commands
                .handin_equipment
                .contains_key(&operation)
        {
            return Err(E::Busy);
        }
        let binding = self.characters.entered_binding(actor).ok_or(E::NotBound)?;
        let ticket = self
            .inventory
            .pending_ticket(operation)
            .ok_or(E::InvalidState)?;
        let [change] = ticket.proposal.changes.as_slice() else {
            return Err(E::InvalidState);
        };
        let remaining = before.stack.checked_sub(accepted).ok_or(E::InvalidCount)?;
        if ticket.actor != actor
            || change.before.as_ref() != Some(before)
            || change.after.id != item
            || change.after.template != before.template
            || change.after.stack != remaining
            || change.after.place
                != if remaining == 0 {
                    ItemPlace::Removed
                } else {
                    before.place
                }
        {
            return Err(E::StaleSnapshot);
        }
        let mode = self.world.combatant(actor).ok_or(E::NotBound)?.mode();
        let epoch = self
            .world
            .body(actor)
            .map_err(|_| E::NotBound)?
            .accepted()
            .epoch();
        // Unlike a player gift, partial consumption produces no new stack.
        let mut view = self.capture_inventory_operation(
            binding,
            operation,
            InventoryRequest::Move {
                item,
                container: source,
                placement: 0,
            },
        )?;
        if remaining == 0 {
            view.equipment_mode_after = self.dequip_mode_after(actor, location, mode)?;
        }
        let d = Dequip {
            view,
            epoch,
            mode,
            prepared: None,
        };
        self.reserve_wearers(operation, std::slice::from_ref(&d))?;
        self.inventory_commands
            .handin_equipment
            .insert(operation, HandInGear::Held(Box::new(d)));
        Ok(())
    }

    fn held_handin_equipment(&self, operation: u64) -> Result<&Dequip, E> {
        let Some(HandInGear::Held(d)) = self.inventory_commands.handin_equipment.get(&operation)
        else {
            return Err(E::InvalidState);
        };
        let actor = d.view.binding.actor;
        if self.inventory.pending_ticket(operation) != Some(&d.view.ticket)
            || self.characters.entered_binding(actor) != Some(d.view.binding)
            || !self.inventory.reserved(actor)
        {
            return Err(E::StaleSnapshot);
        }
        Ok(d)
    }

    pub(in crate::kernel) fn prepare_npc_handin_effects(
        &mut self,
        operation: u64,
        inputs: PreparedEquipmentEffectInputs,
    ) -> Result<InventoryOperation, E> {
        let mut d = self.held_handin_equipment(operation)?.clone();
        // Keep metadata for a retained stack, retire it on complete consumption.
        let retained = d.view.ticket.proposal.changes[0].after.place != ItemPlace::Removed;
        self.prepare_dequip_effects(&mut d, &inputs, retained)?;
        let result = d.view.clone();
        self.inventory_commands
            .handin_equipment
            .insert(operation, HandInGear::Held(Box::new(d)));
        Ok(result)
    }

    pub(in crate::kernel) fn prepare_npc_handin_physical(
        &mut self,
        operation: u64,
        prepared: PreparedEquipmentPhysical,
    ) -> Result<InventoryOperation, E> {
        let mut d = self.held_handin_equipment(operation)?.clone();
        self.validate_exchange_equipment(&d, &prepared)?;
        self.prepare_equipment_candidate(&mut d.view, &prepared)?;
        d.prepared = Some(Arc::new(prepared));
        self.preflight_wearers(std::slice::from_ref(&d))?;
        self.magic
            .register_instant_batch(
                d.prepared
                    .as_ref()
                    .expect("preflighted hand-in")
                    .server_magic
                    .clone(),
            )
            .map_err(|_| E::InvalidState)?;
        let result = d.view.clone();
        self.inventory_commands
            .handin_equipment
            .insert(operation, HandInGear::Held(Box::new(d)));
        Ok(result)
    }

    pub(in crate::kernel::inventory_commands) fn preflight_handin_equipment(
        &self,
        operation: u64,
    ) -> Result<(), E> {
        self.preflight_wearers(std::slice::from_ref(self.held_handin_equipment(operation)?))
    }

    pub(in crate::kernel::inventory_commands) fn finish_handin_equipment(
        &mut self,
        operation: u64,
        committed: bool,
    ) {
        let Some(HandInGear::Held(d)) = self.inventory_commands.handin_equipment.remove(&operation)
        else {
            unreachable!("preflighted hand-in");
        };
        if let Some((actor, epoch, command)) = self.finish_wearer(operation, *d, committed) {
            self.inventory_commands
                .handin_equipment
                .insert(operation, HandInGear::Motion(actor, epoch, command));
        }
        self.world.release_vitals(token(operation));
    }

    pub(in crate::kernel) fn finish_handin_motion(
        &mut self,
        operation: u64,
    ) -> Option<crate::InventoryMotion> {
        let HandInGear::Motion(actor, epoch, command) = self
            .inventory_commands
            .handin_equipment
            .remove(&operation)?
        else {
            unreachable!("hand-in equipment already adopted");
        };
        self.apply_equipment_motion(actor, epoch, command)
    }
}
