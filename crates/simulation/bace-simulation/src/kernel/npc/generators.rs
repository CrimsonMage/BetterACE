//! ACE EmoteManager.Activate / Generate. The pending script supplies the source,
//! never a client target. Only a current instance link or actual membership in
//! a generator can nominate another actor.
use super::Kernel;
use crate::{GeneratorControl, NpcEffect, NpcProposal};
use bace_entity::{PropertyFamily, PropertyValue};
use bace_gameplay_api::{DoorChange, NpcCompletion, NpcFailure as E, NpcOperation};

const USE: i32 = 2;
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
        let int = |id| match self
            .world
            .properties(target)?
            .get(PropertyFamily::Int, id)?
        {
            PropertyValue::Int(v) => Some(*v),
            _ => None,
        };
        if int(119) == Some(0) {
            return Err(E::Conflict);
        }
        let generator = self
            .generators
            .machines
            .get(&target)
            .map(|m| m.definition());
        let response = int(83).unwrap_or_else(|| generator.map_or(USE, |g| g.activation_response));
        if self.world.door(target).is_some() {
            if response != USE {
                return Err(E::Unsupported);
            }
            return match self.doors.scripted_activate(target, cell, self.tick) {
                Ok(DoorChange::Motion { .. } | DoorChange::Unchanged) => Ok(()),
                _ => Err(E::Conflict),
            };
        }
        if response == GENERATE {
            let definition = generator.ok_or(E::MissingContent)?;
            if definition.location.cell >> 16 != cell.0 >> 16 {
                return Err(E::MissingActor);
            }
            return self
                .generator_control(definition.identity, GeneratorControl::Activate)
                .map_err(|_| E::Conflict);
        }
        let category = match response {
            EMOTE => 8,
            USE => 7,
            _ => return Err(E::Unsupported),
        };
        let (target_cell, _) = self
            .world
            .actor_state(target)
            .map_err(|_| E::MissingActor)?;
        if cell.0 >> 16 != target_cell.0 >> 16 {
            return Err(E::MissingActor);
        }
        // ACE uses the invoking player only for explicit links. Generator
        // fallback invokes the parent with the child as its activator.
        let activator = explicit
            .and(expected.context.target)
            .filter(|id| self.characters.get(*id).is_some())
            .unwrap_or(source);
        let trigger = bace_emotes::NativeTrigger {
            category,
            ..Default::default()
        };
        let invocation = self
            .npcs
            .monster_emote_invocation(target, activator, trigger)
            .map_err(|_| E::Capacity)?
            .ok_or(E::MissingContent)?;
        self.start_npc_emote(
            invocation.actor,
            invocation.target,
            invocation.trigger,
            invocation.event,
            invocation.operation,
            false,
        )
        .map(|_| ())
        .map_err(|_| E::Conflict)
    }
}
