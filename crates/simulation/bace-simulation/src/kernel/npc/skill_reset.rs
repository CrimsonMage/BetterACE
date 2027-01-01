//! Skill awards and UntrainSkill delegate to character proposals and derived
//! profile validation, without forging a player action sequence.
use super::Kernel;
use crate::{NpcEffect, NpcProposal, npc::NpcSkillResetTicket};
use bace_entity::{EntityVital, VitalMutation};
use bace_gameplay_api::{NpcCompletion, NpcFailure as E, NpcOperation, NpcRewardKind};

const POOLS: [EntityVital; 3] = [EntityVital::Health, EntityVital::Stamina, EntityVital::Mana];
fn token(operation: u64) -> bace_world::VitalReservationToken {
    bace_world::VitalReservationToken {
        domain: bace_world::VitalReservationDomain::NpcSkill,
        operation,
    }
}
impl Kernel {
    pub fn prepare_npc_skill_reset(
        &mut self,
        expected: &NpcProposal,
    ) -> Result<NpcSkillResetTicket, E> {
        self.npcs.validate_service(expected)?;
        if self.npcs.skill_resets.contains_key(&expected.ticket) {
            return Err(E::Conflict);
        }
        let NpcEffect::Service(
            operation @ NpcOperation::Reward {
                kind,
                stat: Some(skill),
                ..
            },
        ) = &expected.effect
        else {
            return Err(E::Unsupported);
        };
        let actor = expected.context.target.ok_or(E::MissingActor)?;
        if self.characters.reserved(actor)
            || self.inventory.reserved(actor)
            || self.housing.reserved(actor)
            || self.magic.busy(actor)
            || self.magic.registry_reserved(actor)
            || self.world.has_reserved_vitals(actor)
            || self.npcs.reserved_except(actor, expected.ticket)
        {
            return Err(E::DurabilityPending);
        }
        self.prepare_inventory_time()
            .map_err(|_| E::DurabilityPending)?;
        let character = self.characters.get(actor).ok_or(E::MissingActor)?;
        let (proposal, earned) = match kind {
            NpcRewardKind::UntrainSkill => (
                character
                    .propose_reset_skill(*skill)
                    .map_err(|_| E::InvalidInput)?,
                None,
            ),
            NpcRewardKind::SkillExperience
            | NpcRewardKind::SkillPoints
            | NpcRewardKind::LevelSkillExperience => {
                if self.player_death_pending(actor)
                    || self.world.combatant(actor).is_some_and(|c| c.health() == 0)
                {
                    return Err(E::DurabilityPending);
                }
                let state = self
                    .characters
                    .native_services(actor)
                    .ok_or(E::MissingActor)?;
                let levels = self.npcs.level_table.as_ref().ok_or(E::InvalidInput)?;
                let (proposal, earned) = character
                    .propose_emote_skill(state, levels, operation)
                    .map_err(|_| E::InvalidInput)?;
                (proposal, Some(Box::new(earned)))
            }
            _ => return Err(E::Unsupported),
        };
        self.validate_proposed_skill_refresh(actor, proposal.proposed_state())
            .map_err(|_| E::Conflict)?;
        let mut vitals = Vec::new();
        let mut vitae = None;
        let mut rank_effect = None;
        let mut maximum_level = 0;
        let mut next_credit_level = None;
        if let Some(xp) = &earned
            && xp.credited != 0
        {
            let table = self.npcs.level_table.as_ref().ok_or(E::InvalidInput)?;
            maximum_level = table.maximum_level();
            let level = xp.services.after.level;
            if level > xp.services.before.level {
                if level < maximum_level && xp.earned_skill_credits == 0 {
                    next_credit_level = Some(table.next_skill_credit_level(level));
                }
                for vital in POOLS {
                    let pool = self
                        .world
                        .vital(actor, vital)
                        .map_err(|_| E::MissingActor)?;
                    vitals.push(VitalMutation {
                        actor,
                        vital,
                        before: pool.current,
                        after: pool.maximum,
                    });
                }
                self.world
                    .validate_vital_batch(&vitals, None)
                    .map_err(|_| E::DurabilityPending)?;
            }
            if self.magic.registry(actor).is_some_and(|registry| {
                registry
                    .entries()
                    .iter()
                    .any(|e| e.spell == 666 && e.spec.value < 1.)
            }) {
                let patch = self
                    .prepare_player_vitae_recovery(actor, xp.credited)
                    .map_err(|_| E::DurabilityPending)?
                    .ok_or(E::Conflict)?;
                self.validate_player_vitae_recoveries(std::slice::from_ref(&patch))
                    .map_err(|_| E::DurabilityPending)?;
                vitae = Some(Box::new(patch));
            }
            let change = proposal.change();
            if change.after.ranks != change.before.ranks {
                let profile = self.combat.skills.get(&actor).ok_or(E::InvalidInput)?;
                let values = super::super::skill_refresh::project_skills(
                    proposal.proposed_state(),
                    &profile.prepared,
                    self.magic.registry(actor),
                )
                .map_err(|_| E::Conflict)?;
                rank_effect = Some(bace_gameplay_api::RankEffect {
                    base: values
                        .iter()
                        .find(|v| v.skill == *skill)
                        .ok_or(E::Conflict)?
                        .base,
                    reached_maximum: character.maximum_rank(change.after.target)
                        == Some(change.after.ranks),
                });
            }
        }
        let ticket = NpcSkillResetTicket {
            vitals,
            vitae,
            rank_effect,
            maximum_level,
            next_credit_level,
            npc: expected.clone(),
            earned,
            actor,
            change: proposal.change(),
            before_revision: proposal.expected_revision(),
        };
        if !ticket.vitals.is_empty() {
            self.world
                .reserve_vitals(&POOLS.map(|v| (actor, v)), token(expected.ticket))
                .map_err(|_| E::DurabilityPending)?;
        }
        if self.magic.registry(actor).is_some() {
            if self
                .magic
                .reserve_registry(actor, true, self.tick as f64 / 30.0)
                .is_err()
            {
                if !ticket.vitals.is_empty() {
                    self.world.release_vitals(token(expected.ticket));
                }
                return Err(E::DurabilityPending);
            }
            self.npcs.spellbook_registries.insert(expected.ticket);
        }
        self.npcs
            .skill_resets
            .insert(expected.ticket, (ticket.clone(), Some(proposal)));
        Ok(ticket)
    }
    pub fn confirm_npc_skill_reset_committed(
        &mut self,
        ticket: &NpcSkillResetTicket,
    ) -> Result<(), E> {
        let (held, proposal) = self
            .npcs
            .skill_resets
            .get(&ticket.npc.ticket)
            .ok_or(E::Conflict)?;
        if held != ticket {
            return Err(E::Conflict);
        }
        self.npcs.validate_service(&ticket.npc)?;
        if let Some(proposal) = proposal {
            self.validate_proposed_skill_refresh(ticket.actor, proposal.proposed_state())
                .map_err(|_| E::Conflict)?;
            if !ticket.vitals.is_empty() {
                self.world
                    .validate_vital_batch_reserved(&ticket.vitals, None, token(ticket.npc.ticket))
                    .map_err(|_| E::DurabilityPending)?;
            }
            if let Some(patch) = &ticket.vitae {
                self.validate_player_vitae_recoveries(std::slice::from_ref(patch.as_ref()))
                    .map_err(|_| E::DurabilityPending)?;
            }
            let proposal = self
                .npcs
                .skill_resets
                .get_mut(&ticket.npc.ticket)
                .and_then(|(_, p)| p.take())
                .ok_or(E::Conflict)?;
            if let Err(stale) = self.characters.adopt_npc_skill_reset(
                ticket.actor,
                proposal,
                ticket.earned.as_deref(),
            ) {
                self.npcs
                    .skill_resets
                    .get_mut(&ticket.npc.ticket)
                    .ok_or(E::Conflict)?
                    .1 = Some(stale.0);
                return Err(E::Conflict);
            }
            if !ticket.vitals.is_empty() {
                self.world
                    .apply_vital_batch_reserved(&ticket.vitals, None, token(ticket.npc.ticket))
                    .map_err(|_| E::Conflict)?;
                // The exact three currents are already frozen in the player snapshot.
                if let Some(seen) = self.player_world_seen.get_mut(&ticket.actor) {
                    for (pool, change) in seen.vitals.iter_mut().zip(&ticket.vitals) {
                        if let Some(pool) = pool {
                            pool.current = change.after;
                        }
                    }
                }
                self.world.release_vitals(token(ticket.npc.ticket));
            }
            if let Some(patch) = &ticket.vitae {
                if patch.registry.entries() == patch.before_enchantments {
                    // Below the next threshold ACE only updates VitaeCpPool.
                    self.player_deaths
                        .states
                        .insert(ticket.actor, patch.after.clone());
                } else {
                    // Magic owns enchantment updates and the delayed final removal.
                    self.adopt_player_vitae_recovery((**patch).clone())
                        .map_err(|_| E::Conflict)?;
                    if self.combat.physical_refresh_source(ticket.actor).is_some() {
                        self.physical_refresh_dirty.insert(ticket.actor);
                    }
                }
            }
        }
        self.refresh_character_skills(ticket.actor)
            .map_err(|_| E::Conflict)?;
        if self.npcs.spellbook_registries.contains(&ticket.npc.ticket) {
            self.magic
                .reserve_registry(ticket.actor, false, self.tick as f64 / 30.0)
                .map_err(|_| E::DurabilityPending)?;
            self.npcs.spellbook_registries.remove(&ticket.npc.ticket);
        }
        self.npcs
            .mark_service_adopted(&ticket.npc, NpcCompletion::Applied { post_delay: 0.0 })?;
        self.npcs.skill_resets.remove(&ticket.npc.ticket);
        self.confirm_npc_committed(&ticket.npc)
    }
    pub fn reject_npc_skill_reset(&mut self, ticket: &NpcSkillResetTicket) -> Result<(), E> {
        if self
            .npcs
            .skill_resets
            .get(&ticket.npc.ticket)
            .is_none_or(|(t, p)| t != ticket || p.is_none())
        {
            return Err(E::Conflict);
        }
        if self.npcs.spellbook_registries.contains(&ticket.npc.ticket) {
            self.magic
                .reserve_registry(ticket.actor, false, self.tick as f64 / 30.0)
                .map_err(|_| E::DurabilityPending)?;
            self.npcs.spellbook_registries.remove(&ticket.npc.ticket);
        }
        if !ticket.vitals.is_empty() {
            self.world.release_vitals(token(ticket.npc.ticket));
        }
        self.npcs.skill_resets.remove(&ticket.npc.ticket);
        Ok(())
    }
}
