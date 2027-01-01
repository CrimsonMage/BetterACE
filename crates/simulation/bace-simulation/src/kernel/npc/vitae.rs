//! ACE 47edade3 EmoteManager lines 429–432 and 1104–1109.
//! Player_Death.InflictVitaePenalty receives the row amount but delegates the
//! decrement to EnchantmentManager.UpdateVitae (the configured death policy).
//! These rewards never kill the player, purge other spells or count a death.
use super::Kernel;
use crate::{NpcEffect, NpcProposal, NpcVitaeTicket};
use bace_gameplay_api::{NpcCompletion, NpcFailure as E, NpcOperation, NpcRewardKind};
use std::sync::Arc;

impl Kernel {
    pub fn prepare_npc_vitae(&mut self, expected: &NpcProposal) -> Result<Arc<NpcVitaeTicket>, E> {
        self.npcs.validate_service(expected)?;
        let NpcEffect::Service(NpcOperation::Reward { kind, .. }) = expected.effect else {
            return Err(E::Unsupported);
        };
        let actor = expected.context.target.ok_or(E::MissingActor)?;
        if self.npcs.vitae_services.contains_key(&expected.ticket) {
            return Err(E::Conflict);
        }
        if self.characters.reserved(actor)
            || self.inventory.reserved(actor)
            || self.housing.reserved(actor)
            || self.npcs.reserved_except(actor, expected.ticket)
            || self.magic.registry_reserved(actor)
            || self.player_deaths.reserved(actor)
        {
            return Err(E::DurabilityPending);
        }
        self.prepare_inventory_time()
            .map_err(|_| E::DurabilityPending)?;
        let registry = self.magic.registry(actor).ok_or(E::MissingActor)?;
        let death = self
            .player_deaths
            .states
            .get(&actor)
            .ok_or(E::MissingActor)?;
        let (penalty_level, value) = match kind {
            NpcRewardKind::Vitae => {
                let level = self
                    .characters
                    .native_services(actor)
                    .ok_or(E::MissingActor)?
                    .level;
                let previous = registry
                    .entries()
                    .iter()
                    .find(|entry| entry.spell == 666)
                    .map(|entry| entry.spec.value);
                let next = self
                    .death_policy
                    .next_vitae(level, previous)
                    .map_err(|_| E::InvalidInput)?;
                (Some(level), Some(next))
            }
            NpcRewardKind::RemoveVitae => (None, None),
            _ => return Err(E::Unsupported),
        };
        let patch = self
            .magic
            .prepare_vitae(actor, value, None)
            .map_err(|_| E::MissingContent)?;
        let before_revision = self
            .characters
            .get(actor)
            .ok_or(E::MissingActor)?
            .revision();
        let after_revision = before_revision
            .checked_add(u64::from(patch.before_revision() != patch.after_revision()))
            .ok_or(E::Conflict)?;
        let ticket = Arc::new(NpcVitaeTicket {
            npc: expected.clone(),
            actor,
            before_revision,
            after_revision,
            penalty_level,
            previous_level: death.death_level,
            previous_pool: death.vitae_pool,
            before_enchantments: registry.entries().to_vec(),
            registry: patch,
        });
        self.magic
            .reserve_registry(actor, true, self.tick as f64 / 30.)
            .map_err(|_| E::DurabilityPending)?;
        self.npcs
            .vitae_services
            .insert(expected.ticket, ticket.clone());
        Ok(ticket)
    }

    pub fn confirm_npc_vitae_committed(&mut self, ticket: &NpcVitaeTicket) -> Result<(), E> {
        self.npcs.validate_service(&ticket.npc)?;
        let actor = ticket.actor;
        if self
            .npcs
            .vitae_services
            .get(&ticket.npc.ticket)
            .map(Arc::as_ref)
            != Some(ticket)
            || self
                .characters
                .get(actor)
                .is_none_or(|p| p.revision() != ticket.before_revision)
            || self.player_deaths.states.get(&actor).is_none_or(|d| {
                (d.death_level, d.vitae_pool) != (ticket.previous_level, ticket.previous_pool)
            })
            || self.characters.reserved(actor)
            || self.magic.registry_failure(actor).is_some()
        {
            return Err(E::Conflict);
        }
        self.magic
            .validate_death_registry_silent(actor, ticket.registry.before_revision())
            .map_err(|_| E::Conflict)?;
        let after = bace_magic::EnchantmentRegistry::restore(
            self.magic.registry(actor).ok_or(E::Conflict)?.capacity(),
            ticket.registry.after_revision(),
            ticket.registry.entries().to_vec(),
        )
        .map_err(|_| E::Conflict)?;
        // The committed NPC result owns the ordered property and spell output.
        // Cancel any scheduled XP removal without touching PK/protection timers.
        if ticket.before_revision != ticket.after_revision
            && !self
                .characters
                .touch_auxiliary(actor)
                .map_err(|_| E::Conflict)?
        {
            return Err(E::Conflict);
        }
        self.magic
            .adopt_death_registry_silent(actor, ticket.registry.before_revision(), after)
            .map_err(|_| E::Conflict)?;
        if let Some(level) = ticket.penalty_level {
            let death = self
                .player_deaths
                .states
                .get_mut(&actor)
                .ok_or(E::Conflict)?;
            death.death_level = level;
            death.vitae_pool = 0;
        }
        self.registry_revisions
            .insert(actor, ticket.registry.after_revision());
        if self.combat.physical_refresh_source(actor).is_some() {
            self.physical_refresh_dirty.insert(actor);
        }
        self.release_npc_vitae(ticket)?;
        self.npcs
            .mark_service_adopted(&ticket.npc, NpcCompletion::Applied { post_delay: 0. })?;
        self.confirm_npc_committed(&ticket.npc)
    }

    pub fn reject_npc_vitae(&mut self, ticket: &NpcVitaeTicket) -> Result<(), E> {
        if self
            .npcs
            .vitae_services
            .get(&ticket.npc.ticket)
            .map(Arc::as_ref)
            != Some(ticket)
        {
            return Err(E::Conflict);
        }
        self.release_npc_vitae(ticket)
    }

    fn release_npc_vitae(&mut self, ticket: &NpcVitaeTicket) -> Result<(), E> {
        self.magic
            .reserve_registry(ticket.actor, false, self.tick as f64 / 30.)
            .map_err(|_| E::DurabilityPending)?;
        self.npcs.vitae_services.remove(&ticket.npc.ticket);
        Ok(())
    }
}
