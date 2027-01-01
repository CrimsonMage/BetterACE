//! Distinct reservation domain prevents numerically equal PvE/social operation IDs aliasing.
use super::*;
use bace_character::{CharacterLevelTable, EarnedExperienceChange};
impl Characters {
    pub(crate) fn social_reward_operation(&self, actor: EntityId) -> Option<u64> {
        self.entries.get(&actor)?.social_reward
    }

    pub(crate) fn reserve_social_rewards(
        &mut self,
        operation: u64,
        changes: &[(EntityId, EarnedExperienceChange)],
        table: &CharacterLevelTable,
    ) -> Result<(), ()> {
        let mut ids = std::collections::BTreeSet::new();
        for (actor, change) in changes {
            if !ids.insert(*actor)
                || self.reserved(*actor)
                || self.earned_experience(*actor, table, change.credited)? != *change
            {
                return Err(());
            }
        }
        for (actor, _) in changes {
            self.entries.get_mut(actor).ok_or(())?.social_reward = Some(operation);
        }
        Ok(())
    }
    pub(crate) fn validate_social_rewards(
        &self,
        ticket: &crate::AllegianceTicket,
        table: &CharacterLevelTable,
    ) -> Result<(), ()> {
        let mut matched = 0;
        for (actor, change) in &ticket.player_changes {
            let entry = self.entries.get(actor).ok_or(())?;
            if entry.social_reward != Some(ticket.operation)
                || self.earned_experience(*actor, table, change.credited)? != *change
            {
                return Err(());
            }
            if let Some(credit) = ticket.luminance.get(actor) {
                let expected = entry
                    .progression
                    .propose_luminance(
                        credit.requested,
                        false,
                        bace_character::LuminanceModifiers {
                            is_quest: false,
                            ..Default::default()
                        },
                    )
                    .map_err(|_| ())?;
                if expected != *credit {
                    return Err(());
                }
                matched += 1;
            }
        }
        (matched == ticket.luminance.len()).then_some(()).ok_or(())
    }
    pub(crate) fn adopt_social_rewards(
        &mut self,
        ticket: &crate::AllegianceTicket,
        table: &CharacterLevelTable,
    ) -> Result<(), ()> {
        self.validate_social_rewards(ticket, table)?;
        for (actor, change) in &ticket.player_changes {
            let entry = self.entries.get_mut(actor).expect("validated actor");
            let services = entry.native_services.as_mut().expect("validated services");
            if let Some(credit) = ticket.luminance.get(actor) {
                entry
                    .progression
                    .adopt_kill_rewards(services, change.clone(), *credit)
                    .expect("validated same-owner XP and luminance");
            } else {
                entry
                    .progression
                    .adopt_earned_experience(services, change.clone())
                    .expect("validated same-owner earned XP");
            }
            entry.social_reward = None;
        }
        Ok(())
    }
    pub(crate) fn reject_social_rewards(
        &mut self,
        operation: u64,
        changes: &[(EntityId, EarnedExperienceChange)],
    ) -> Result<(), ()> {
        if changes.iter().any(|(actor, _)| {
            self.entries
                .get(actor)
                .is_none_or(|e| e.social_reward != Some(operation))
        }) {
            return Err(());
        }
        for (actor, _) in changes {
            self.entries
                .get_mut(actor)
                .expect("validated actor")
                .social_reward = None;
        }
        Ok(())
    }
}
impl Characters {
    pub(crate) fn validate_social_rare(
        &self,
        rare: &bace_gameplay_api::RareDecision,
    ) -> Result<(), ()> {
        let entry = self.entries.get(&EntityId(rare.character)).ok_or(())?;
        if entry.rare != Some(rare.previous) || entry.rare_pending.is_some() {
            return Err(());
        }
        Ok(())
    }
    pub(crate) fn adopt_social_rare(
        &mut self,
        rare: &bace_gameplay_api::RareDecision,
        _experience: &bace_character::ExperienceCredit,
    ) -> Result<(), ()> {
        self.validate_social_rare(rare)?;
        let entry = self.entries.get_mut(&EntityId(rare.character)).ok_or(())?;
        entry.rare = Some(rare.next);
        Ok(())
    }
}

impl Characters {
    pub(crate) fn adopt_social_revision(
        &mut self,
        actor: EntityId,
        revision: u64,
    ) -> Result<(), ()> {
        let e = self.entries.get_mut(&actor).ok_or(())?;
        if e.progression.revision() == revision {
            return Ok(());
        }
        if e.progression.revision().checked_add(1) != Some(revision) {
            return Err(());
        }
        e.progression.touch_revision().map_err(|_| ())?;
        Ok(())
    }
}

impl Characters {
    pub(crate) fn luminance_property(
        &self,
        actor: EntityId,
        stat: u32,
        after: Option<bace_entity::PropertyValue>,
    ) -> Result<Option<bace_entity::PropertyChange>, ()> {
        let player = self.get(actor).ok_or(())?;
        let next = player
            .propose_luminance_property(stat, luminance_value(&after)?)
            .map_err(|_| ())?;
        if next == player.luminance() {
            return Ok(None);
        }
        Ok(Some(bace_entity::PropertyChange {
            family: bace_entity::PropertyFamily::Int64,
            stat,
            before: player.luminance().map(|v| {
                bace_entity::PropertyValue::Int64(if stat == 6 { v.available } else { v.maximum })
            }),
            after,
            before_revision: player.revision(),
            after_revision: player.revision().checked_add(1).ok_or(())?,
        }))
    }

    pub(crate) fn adopt_luminance_property(
        &mut self,
        actor: EntityId,
        change: &bace_entity::PropertyChange,
    ) -> Result<(), ()> {
        if self
            .luminance_property(actor, change.stat, change.after.clone())?
            .as_ref()
            != Some(change)
        {
            return Err(());
        }
        self.entries
            .get_mut(&actor)
            .ok_or(())?
            .progression
            .adopt_luminance_property(
                change.before_revision,
                change.stat,
                luminance_value(&change.after)?,
            )
            .map_err(|_| ())
    }
}

fn luminance_value(value: &Option<bace_entity::PropertyValue>) -> Result<Option<i64>, ()> {
    match value {
        None => Ok(None),
        Some(bace_entity::PropertyValue::Int64(amount)) => Ok(Some(*amount)),
        _ => Err(()),
    }
}
