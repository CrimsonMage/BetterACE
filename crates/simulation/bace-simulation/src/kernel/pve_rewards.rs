//! Corpse and shared reward adoption share one externally confirmed transaction.
use super::Kernel;
use crate::{AllegianceTicket, PveError};
use bace_gameplay_api::social::{EarnedExperience, RewardSharing, RewardXpKind, SocialError};
use bace_types::EntityId;
impl Kernel {
    pub(super) fn stage_pve_shared_rewards(&mut self) -> Result<(), SocialError> {
        if self.allegiances.pending.is_some() {
            return Ok(());
        }
        let Some((operation, amounts, mut luminance, rare)) =
            self.population.waiting_shared_reward(|actor| {
                self.characters.get(actor).is_some() && self.world.combatant(actor).is_some()
            })
        else {
            return Ok(());
        };
        let mut rewards = Vec::with_capacity(amounts.len());
        for (source, amount) in amounts {
            rewards.push(EarnedExperience {
                source,
                amount: self.kill_amount(source, amount)? as u64,
                kind: RewardXpKind::Kill,
                sharing: RewardSharing {
                    fellowship: true,
                    allegiance: true,
                },
            });
        }
        // Capture both modifiers before reservation advances enchantment clocks.
        // Before-images, in contrast, must reflect the post-reservation revisions.
        for (source, amount) in &mut luminance {
            *amount = self.kill_amount(*source, *amount)?;
        }
        if rewards.is_empty() {
            if let Some(r) = &rare {
                rewards.push(EarnedExperience {
                    source: EntityId(r.character),
                    amount: 0,
                    kind: RewardXpKind::Kill,
                    sharing: RewardSharing {
                        fellowship: false,
                        allegiance: true,
                    },
                });
            } else {
                self.population
                    .clear_empty_shared_reward(operation)
                    .map_err(|_| SocialError::Stale)?;
                return Ok(());
            }
        }
        let ticket = match self.prepare_shared_experience_batch(&rewards, &luminance, rare) {
            Ok(ticket) => ticket,
            Err(
                SocialError::Busy
                | SocialError::Capacity
                | SocialError::Missing
                | SocialError::Stale,
            ) => {
                return Ok(());
            }
            Err(error) => return Err(error),
        };
        self.population
            .attach_shared_reward(operation, ticket)
            .map_err(|_| SocialError::Stale)?;
        self.allegiances.pve_operation = Some(operation);
        Ok(())
    }
    pub fn confirm_shared_death_committed(
        &mut self,
        operation: u64,
        corpse: EntityId,
        items: &[EntityId],
        credits: &[(EntityId, bace_character::ExperienceCredit)],
        ticket: &AllegianceTicket,
    ) -> Result<(), PveError> {
        if self.allegiances.pve_operation != Some(operation)
            || self.population.shared_death_ticket(operation) != Some(ticket)
        {
            return Err(PveError::InvalidReceipt);
        }
        self.validate_allegiance_commit(ticket)
            .map_err(|_| PveError::InvalidReceipt)?;
        self.population.committed(
            operation,
            corpse,
            items,
            credits,
            &mut self.world,
            self.tick,
        )?;
        self.adopt_allegiance_commit(ticket)
            .expect("prevalidated same-owner shared reward commit");
        self.allegiances.pve_operation = None;
        Ok(())
    }
}

impl Kernel {
    /// ACE Player_Xp.GetXPAndLuminanceModifier. The game's default rates
    /// are 1.0, with the Int234 bonus applied only to the original earner.
    fn kill_amount(&self, actor: EntityId, amount: i64) -> Result<i64, SocialError> {
        let bonus = match self
            .world
            .properties(actor)
            .and_then(|p| p.get(bace_entity::PropertyFamily::Int, 234))
        {
            Some(bace_entity::PropertyValue::Int(aug)) if *aug > 0 => *aug as f32 * 0.05,
            _ => 0.,
        };
        let modifier = match self.magic.registry(actor) {
            Some(registry) => super::npc_services::xp_luminance_modifier(registry)
                .map_err(|_| SocialError::Invalid)?,
            None => 1.,
        } + bonus;
        // In C#, long * float rounds at single precision before the
        // multiplication by the double server rate and Math.Round.
        let result = f64::from(amount as f32 * modifier).round_ties_even();
        if !(0.0..i64::MAX as f64).contains(&result) {
            return Err(SocialError::Overflow);
        }
        Ok(result as i64)
    }

    pub(super) fn kill_luminance(
        &self,
        awards: &[(EntityId, i64)],
    ) -> Result<std::collections::BTreeMap<EntityId, bace_character::LuminanceCredit>, SocialError>
    {
        let mut amounts = std::collections::BTreeMap::<EntityId, u64>::new();
        for &(source, award) in awards {
            let amount = u64::try_from(award).map_err(|_| SocialError::Invalid)?;
            for (actor, share) in self.share_kill_luminance(source, amount)? {
                let total = amounts.entry(actor).or_default();
                *total = total.checked_add(share).ok_or(SocialError::Overflow)?;
            }
        }
        let mut credits = std::collections::BTreeMap::new();
        for (actor, amount) in amounts {
            let character = self.characters.get(actor).ok_or(SocialError::Missing)?;
            if self.social_presence(actor).is_some_and(|p| p.olthoi)
                || character
                    .luminance()
                    .is_none_or(|v| v.available == v.maximum)
            {
                continue;
            }
            let credit = character
                .propose_luminance(
                    i64::try_from(amount).map_err(|_| SocialError::Overflow)?,
                    false,
                    bace_character::LuminanceModifiers {
                        is_quest: false,
                        ..Default::default()
                    },
                )
                .map_err(|_| SocialError::Invalid)?;
            credits.insert(actor, credit);
        }
        Ok(credits)
    }

    /// Fellowship.SplitLuminance and WithinRange with default fellow_kt_landblock=false.
    /// Use accepted cell visibility rather than trusting client radar reports.
    fn share_kill_luminance(
        &self,
        source: EntityId,
        amount: u64,
    ) -> Result<Vec<(EntityId, u64)>, SocialError> {
        let Some(group) = self.fellowships.membership(source) else {
            return Ok(vec![(source, amount)]);
        };
        let members = self.reward_members(source, group)?;
        if !group
            .sharing(&members, 50)
            .map_err(|_| SocialError::Invalid)?
            .share
        {
            return Ok(vec![(source, amount)]);
        }
        let (cell, _) = self
            .world
            .actor_state(source)
            .map_err(|_| SocialError::Missing)?;
        let radar = if cell.0 & 0xffff >= 0x100 { 25. } else { 75. };
        let mut visible = Vec::with_capacity(members.len());
        for member in members {
            // ACE Fellowship.WithinRange(includeSelf: true) includes the earner
            // even while portalling. For peers apply the server visibility
            // fences from Kernel::visibility_snapshot without a world scan.
            if member.actor == source {
                visible.push(source);
                continue;
            }
            if member.distance_2d > radar
                || !self.characters.entered(source)
                || !self.characters.entered(member.actor)
                || self.world.is_in_portal_transit(source)
                || self.world.is_in_portal_transit(member.actor)
                || self.world.actor_region_dormant(member.actor)
            {
                continue;
            }
            let (other, _) = self
                .world
                .actor_state(member.actor)
                .map_err(|_| SocialError::Missing)?;
            if self
                .world
                .cells_share_visibility(cell, other)
                .map_err(|_| SocialError::Missing)?
            {
                visible.push(member.actor);
            }
        }
        group
            .split_luminance(amount, source, false, &visible)
            .map_err(|_| SocialError::Invalid)
    }
}
