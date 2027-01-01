//! ACE EmoteManager.Activate / Generate. The pending script supplies the source,
//! never a client target. Only a current instance link or actual membership in
//! a generator can nominate another actor.
use super::Kernel;
use crate::{GeneratorControl, NpcEffect, NpcProposal};
use bace_entity::{PropertyFamily, PropertyValue};
use bace_gameplay_api::{DoorChange, NpcCompletion, NpcContext, NpcFailure as E, NpcOperation};
use bace_types::EntityId;

const USE: i32 = 2;
const TALK: i32 = 0x10;
const EMOTE: i32 = 0x800;
const GENERATE: i32 = 0x10000;

impl Kernel {
    pub fn apply_npc_generate(&mut self, expected: &NpcProposal) -> Result<(), E> {
        self.npcs.validate_service(expected)?;
        match expected.effect {
            NpcEffect::Service(NpcOperation::Generate) => {
                let identity = self
                    .generators
                    .machines
                    .get(&expected.context.source)
                    .ok_or(E::MissingContent)?
                    .definition()
                    .identity;
                self.generator_control(identity, GeneratorControl::Generate)
                    .map_err(|_| E::Conflict)?;
            }
            NpcEffect::Service(NpcOperation::Activate) => self.activate_npc_target(expected)?,
            _ => return Err(E::Unsupported),
        }
        self.npcs
            .mark_service_adopted(expected, NpcCompletion::Applied { post_delay: 0.0 })?;
        self.confirm_npc_committed(expected)
    }

    fn activate_npc_target(&mut self, expected: &NpcProposal) -> Result<(), E> {
        let source = expected.context.source;
        let (cell, _) = self
            .world
            .actor_state(source)
            .map_err(|_| E::MissingActor)?;
        let explicit = self.npcs.activation_target(source)?;
        let target = if let Some(target) = explicit {
            target
        } else if let Some(origin) = self.population.generated_origin(source) {
            let owner = self
                .generators
                .machines
                .get(&origin.generator)
                .ok_or(E::MissingContent)?;
            if !owner.accepts_revision(origin.incarnation, origin.content_revision)
                || !owner.owns_member(source)
            {
                return Err(E::Conflict);
            }
            origin.generator
        } else {
            // Restored contained members can have occupancy without a population origin.
            self.generators
                .machines
                .iter()
                .find(|(_, machine)| {
                    machine.definition().location.cell >> 16 == cell.0 >> 16
                        && machine.owns_member(source)
                })
                .map(|(&id, _)| id)
                .ok_or(E::MissingContent)?
        };
        if source == target {
            return Err(E::InvalidInput);
        }
        // ACE passes the player only on explicit links. Generator fallback
        // invokes the parent with the child as its activator.
        let activator = explicit
            .and(expected.context.target)
            .filter(|id| self.characters.get(*id).is_some())
            .unwrap_or(source);
        if self.world.door(target).is_some() {
            if let Some(properties) = self.world.properties(target) {
                if matches!(
                    properties.get(PropertyFamily::Int, 119),
                    Some(PropertyValue::Int(0))
                ) {
                    return Err(E::Conflict);
                }
                if matches!(properties.get(PropertyFamily::Int, 83), Some(PropertyValue::Int(flags)) if *flags & !(USE | TALK) != 0)
                {
                    return Err(E::Unsupported);
                }
            }
            return match self.doors.scripted_activate(target, cell, self.tick) {
                Ok(DoorChange::Motion { .. } | DoorChange::Unchanged) => Ok(()),
                _ => Err(E::Conflict),
            };
        }
        let block = self.world.actor_state(target).ok().map(|(c, _)| c.0 >> 16);
        let generator = self
            .generators
            .machines
            .get(&target)
            .map(|m| m.definition().location.cell >> 16);
        if block.or(generator) != Some(cell.0 >> 16) || generator.is_some_and(|g| g != cell.0 >> 16)
        {
            return Err(E::MissingActor);
        }
        self.activate_scripted_object(target, activator, expected.context.operation, None)
            .map(|_| ())
    }

    /// ACE WorldObject_Use.OnActivate. A direct Use already passed accepted
    /// approach/range. A remote link was resolved in the source landblock.
    pub(super) fn activate_scripted_object(
        &mut self,
        target: EntityId,
        activator: EntityId,
        operation: u64,
        player_event: Option<[u8; 16]>,
    ) -> Result<bool, E> {
        let properties = self.world.properties(target);
        let int = |id| match properties?.get(PropertyFamily::Int, id)? {
            PropertyValue::Int(v) => Some(*v),
            _ => None,
        };
        let generator = self
            .generators
            .machines
            .get(&target)
            .map(|m| m.definition());
        let response = int(83).unwrap_or_else(|| generator.map_or(USE, |g| g.activation_response));
        if int(119) == Some(0) || response == 0 {
            return if player_event.is_some() {
                Ok(false)
            } else {
                Err(E::Conflict)
            };
        }
        if response & !(USE | EMOTE | GENERATE | TALK) != 0 {
            // CastSpell and Animate require their own effect owners. Do not
            // publish a visible subset of an unsupported combination.
            return Err(E::Unsupported);
        }
        if response != USE
            && player_event.is_some()
            && int(16).is_some_and(|usable| usable & 0x20 == 0)
        {
            // A pressure plate's collision trigger cannot be requested as Use.
            return Err(E::InvalidInput);
        }
        let player = self.characters.get(activator).is_some();
        if response != USE
            && player
            && [109, 115, 257, 259, 280, 366, 367, 368, 369]
                .iter()
                .any(|&id| int(id).is_some())
        {
            return Err(E::Unsupported);
        }
        if self.inventory.reserved(target)
            || self.portals.reserved(target)
            || self.housing.reserved(target)
        {
            return Err(E::DurabilityPending);
        }
        let category = self.npcs.activation_category(target, response, self.tick)?;
        let ready_at = match properties.and_then(|p| p.get(PropertyFamily::Float, 11)) {
            Some(PropertyValue::Float(seconds)) if response != USE && *seconds > 0. => {
                if !seconds.is_finite() || *seconds > u32::MAX as f64 / 30. {
                    return Err(E::InvalidInput);
                }
                self.tick.saturating_add((*seconds * 30.).ceil() as u64)
            }
            _ => self.tick,
        };
        let talk = if response & TALK != 0 && player {
            let context = NpcContext {
                source: target,
                target: Some(activator),
                operation,
            };
            match properties.and_then(|p| p.get(PropertyFamily::String, 17)) {
                Some(PropertyValue::String(text)) => {
                    Some(self.npcs.preview_activation_talk(text, context)?)
                }
                // WCID 70090 has Generate|Talk but no String17.
                None if response & GENERATE != 0 => None,
                _ => return Err(E::MissingContent),
            }
        } else {
            None
        };
        let pending = if response & GENERATE != 0 {
            let identity = generator.ok_or(E::MissingContent)?.identity;
            Some(
                self.preview_generator_control(identity, GeneratorControl::Activate)
                    .map_err(|_| E::Conflict)?,
            )
        } else {
            None
        };
        if category.is_none() && pending.is_none() && talk.is_none() {
            return if player_event.is_some() {
                Ok(false)
            } else {
                Err(E::MissingContent)
            };
        }
        // Starting a VM only schedules its first row. Generation can now be
        // adopted before any scheduled action (including DeleteSelf) executes.
        let started = if let Some(category) = category {
            let trigger = bace_emotes::NativeTrigger {
                category,
                ..Default::default()
            };
            let (event, operation) = if let Some(event) = player_event {
                (event, operation)
            } else {
                let invocation = self
                    .npcs
                    .monster_emote_invocation(target, activator, trigger.clone())
                    .map_err(|_| E::Capacity)?
                    .ok_or(E::MissingContent)?;
                (invocation.event, invocation.operation)
            };
            self.start_npc_emote(
                target,
                Some(activator),
                trigger,
                event,
                operation,
                player_event.is_some(),
            )
            .map_err(|error| match error {
                bace_emotes::NativeError::Owner(error) => error,
                bace_emotes::NativeError::Busy => E::DurabilityPending,
                _ => E::InvalidInput,
            })?
        } else {
            false
        };
        let applied = started || pending.is_some() || talk.is_some();
        if let Some((machine, transition)) = pending {
            self.generators
                .adopt(target, machine, transition)
                .expect("capacity preflighted before scheduling the script");
        }
        self.npcs.finish_activation(target, ready_at, talk);
        Ok(applied)
    }
}
