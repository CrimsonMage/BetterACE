//! Pinned ACE 47edade3 Chest.CheckUseRequirements, Open, Close and Reset.
//! A viewer owns exactly one generation. No partial reset while a pickup
//! or generator operation is waiting for its receipt.
use super::*;
use bace_gameplay_api::{DoorChange, DoorRejection as Error};

fn binding(context: ActionContext) -> CharacterBinding {
    CharacterBinding {
        actor: context.actor,
        session: context.session,
        account: context.account,
    }
}

impl Chests {
    pub(in crate::kernel) fn is_chest(&self, id: EntityId) -> bool {
        self.roots.contains_key(&id)
    }
    pub(in crate::kernel) fn permits(
        &self,
        context: ActionContext,
        id: EntityId,
        tick: u64,
    ) -> bool {
        self.roots.get(&id).is_some_and(|state| {
            !self.draining.contains(&state.block)
                && !state.close_pending
                && state.viewer.map(binding) == Some(binding(context))
                && state.reset_at.is_some_and(|deadline| tick < deadline)
        })
    }
}
impl Kernel {
    pub(in crate::kernel) fn use_chest(
        &mut self,
        context: ActionContext,
        id: EntityId,
        close_only: bool,
    ) {
        let result = self.change_chest(context, id, close_only);
        // StopViewing is a notification, never an additional UseDone.
        if !close_only || matches!(result, Ok(DoorChange::ChestView { .. })) {
            self.door_outcomes
                .push_back(ActionResult { context, result });
        }
    }
    fn change_chest(
        &mut self,
        context: ActionContext,
        id: EntityId,
        close_only: bool,
    ) -> Result<DoorChange, Error> {
        if self.characters.entered_binding(context.actor) != Some(binding(context)) {
            return Err(Error::NotBound);
        }
        self.characters
            .authorize(context, self.world.body(context.actor).is_ok())
            .map_err(|_| Error::StaleSequence)?;
        let chest = self.chests.roots.get(&id).ok_or(Error::MissingDoor)?;
        if close_only
            && self.inventory.reserved(id)
            && chest.viewer.map(binding) == Some(binding(context))
        {
            self.chests
                .roots
                .get_mut(&id)
                .expect("checked chest")
                .close_pending = true;
            return Ok(DoorChange::Unchanged);
        }
        if self.inventory.reserved(id)
            || chest.operation.is_some()
            || self.chests.draining.contains(&chest.block)
        {
            return Ok(DoorChange::ChestInUse);
        }
        if let Some(previous) = chest.viewer {
            if binding(previous) != binding(context) {
                return Ok(DoorChange::ChestInUse);
            }
            self.close_chest(id);
            return Ok(DoorChange::ChestView {
                chest: id,
                open: false,
                quest_stamped: false,
                close_only,
            });
        }
        if close_only {
            return Ok(DoorChange::Unchanged);
        }
        if self.inventory.reserved(context.actor)
            || self.characters.reserved(context.actor)
            || self.magic.busy(context.actor)
            || self.combat.active(context.actor)
            || self
                .world
                .combatant(context.actor)
                .is_some_and(|c| c.health() == 0)
            || self.player_death_pending(context.actor)
        {
            return Ok(DoorChange::ChestInUse);
        }
        if !self.chests.in_range(&self.world, context.actor, id) {
            return Err(Error::OutOfRange);
        }
        if chest.prepared.locked && chest.unlocked_by.is_none() {
            return Ok(DoorChange::Locked { door: id });
        }
        // ACE PropertyManager unlocker_window defaults to 10 seconds.
        if chest.reset_at.is_none()
            && chest.unlocked_by.is_some_and(|(actor, tick)| {
                actor != context.actor && self.tick < tick.saturating_add(300)
            })
            || chest.reset_at.is_some_and(|deadline| self.tick >= deadline)
            || self
                .generators
                .machines
                .get(&id)
                .is_some_and(|m| self.generator_inventory_busy(m.definition().identity))
            || self
                .generators
                .requests
                .keys()
                .any(|k| k.generator.entity == id)
        {
            return Ok(DoorChange::ChestInUse);
        }
        if self
            .chests
            .active
            .iter()
            .any(|other| self.chests.roots[other].viewer.map(binding) == Some(binding(context)))
        {
            return Ok(DoorChange::ChestInUse);
        }
        // Chest.CheckUseRequirements runs OnQuest only after exclusivity
        // and lock checks. No mutation until the actual open succeeds.
        let stamp = if let Some(name) = &chest.prepared.quest {
            if chest.prepared.quest_emotes {
                return Err(Error::InvalidState);
            }
            match self.npcs.chest_quest(context.actor, name, self.tick)? {
                Ok(change) => {
                    if self
                        .characters
                        .get(context.actor)
                        .is_none_or(|c| c.revision() == u64::MAX)
                    {
                        return Err(Error::InvalidState);
                    }
                    Some(change)
                }
                Err(denial) => return Ok(denial),
            }
        } else {
            None
        };
        // Chest.SetEphemeralValues supplies Use even on Generate|Talk
        // chests. Reserve generation only after the viewer and lock checks.
        let response = self
            .generators
            .machines
            .get(&id)
            .map(|machine| machine.definition())
            .filter(|definition| definition.activation_response & 0x10000 != 0)
            .map(|definition| definition.identity);
        let pending = response
            .map(|identity| {
                self.preview_generator_control(identity, crate::GeneratorControl::Activate)
            })
            .transpose()
            .map_err(|_| Error::Capacity)?;
        let generation = self
            .inventory
            .open_chest(id)
            .map_err(|_| Error::InvalidState)?;
        let quest_stamped = stamp.is_some();
        if let Some(change) = stamp {
            self.npcs.apply_chest_quest(context.actor, change);
            assert_eq!(
                self.characters.touch_auxiliary(context.actor),
                Ok(true),
                "preflighted unreserved player revision"
            );
        }
        if let Some((machine, transition)) = pending {
            self.generators
                .adopt(id, machine, transition)
                .expect("preflighted generator capacity before opening chest");
        }
        let chest = self.chests.roots.get_mut(&id).expect("checked chest");
        chest.viewer = Some(context);
        chest
            .reset_at
            .get_or_insert(self.tick.saturating_add(chest.prepared.reset_ticks));
        self.chests.active.insert(id);
        self.doors.chest_event(
            id,
            chest.prepared.has_motion.then_some((true, generation)),
            false,
        );
        Ok(DoorChange::ChestView {
            chest: id,
            open: true,
            close_only: false,
            quest_stamped,
        })
    }
    fn close_chest(&mut self, id: EntityId) {
        let chest = self.chests.roots.get_mut(&id).expect("admitted chest");
        chest.viewer = None;
        chest.close_pending = false;
        self.inventory.close_house_container(id);
        if chest.prepared.regen_on_close {
            chest.reset_at = Some(self.tick);
        }
        if chest.prepared.has_motion {
            let generation = self
                .inventory
                .container(id)
                .expect("admitted chest container")
                .generation;
            self.doors.chest_event(id, Some((false, generation)), false);
        }
    }
    pub(in crate::kernel) fn poll_chests(&mut self) {
        self.chests.scratch.clear();
        self.chests
            .scratch
            .extend(self.chests.active.iter().copied());
        while let Some(id) = self.chests.scratch.pop() {
            let entry = &self.chests.roots[&id];
            let due = entry.reset_at.is_some_and(|d| self.tick >= d);
            if self.inventory.reserved(id)
                || entry.operation.is_some()
                || self.chests.draining.contains(&entry.block)
            {
                continue;
            }
            if let Some(context) = entry.viewer {
                let attached =
                    self.characters.entered_binding(context.actor) == Some(binding(context));
                if !due
                    && !entry.close_pending
                    && attached
                    && self.chests.in_range(&self.world, context.actor, id)
                {
                    continue;
                }
                if !self.doors.can_accept()
                    || (attached && self.door_outcomes.len() >= self.outcome_capacity)
                {
                    continue;
                }
                self.close_chest(id);
                if attached {
                    self.door_outcomes.push_back(ActionResult {
                        context,
                        result: Ok(DoorChange::ChestView {
                            chest: id,
                            open: false,
                            quest_stamped: false,
                            close_only: true,
                        }),
                    });
                }
            }
            if !due || !self.doors.can_accept() {
                continue;
            }
            // GeneratorControl stages teardown and regeneration as one bounded
            // transition. Busy means retry the same deadline on a later tick.
            if let Some(m) = self.generators.machines.get(&id)
                && self
                    .generator_control(m.definition().identity, crate::GeneratorControl::Regenerate)
                    .is_err()
            {
                continue;
            }
            let chest = self.chests.roots.get_mut(&id).expect("active chest");
            let relock = chest.prepared.locked && chest.unlocked_by.take().is_some();
            chest.reset_at = None;
            self.chests.active.remove(&id);
            self.doors.chest_event(id, None, relock);
        }
    }
}
