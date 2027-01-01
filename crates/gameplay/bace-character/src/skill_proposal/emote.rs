//! ACE 47edade3 Player_Skills.AwardSkillXP, AwardSkillPoints and
//! GrantLevelProportionalSkillXP. Credit and invest in one actor revision.
use super::*;
use crate::{
    CharacterLevelTable, CharacterServiceState, EarnedExperienceChange, progression::table_for,
};
use bace_gameplay_api::{NpcOperation, NpcRewardKind as Kind, ProgressionTarget, RaiseProgression};

impl CharacterProgression {
    pub fn propose_emote_skill(
        &self,
        services: &CharacterServiceState,
        levels: &CharacterLevelTable,
        reward: &NpcOperation,
    ) -> Result<(SkillProposal, EarnedExperienceChange), SkillTransitionError> {
        let NpcOperation::Reward {
            kind,
            amount,
            stat: Some(skill),
            percent,
            maximum,
            minimum,
        } = *reward
        else {
            return Err(SkillTrainingRejection::Unavailable.into());
        };
        if !matches!(
            kind,
            Kind::SkillExperience | Kind::SkillPoints | Kind::LevelSkillExperience
        ) {
            return Err(SkillTrainingRejection::Unavailable.into());
        }
        let target = ProgressionTarget::Skill(skill);
        let before = self
            .projection(target)
            .ok_or(SkillTrainingRejection::Unavailable)?;
        let earned_amount =
            if let Some(table) = table_for(&self.tables, &self.traits[&target].progress)
                && before.ranks < table.maximum_rank()
            {
                let next = table
                    .threshold(before.ranks + 1)
                    .ok_or(SkillTrainingRejection::Unavailable)?;
                let current = table
                    .threshold(before.ranks)
                    .ok_or(SkillTrainingRejection::Unavailable)?;
                let left = table
                    .maximum_experience()
                    .saturating_sub(before.experience_spent);
                let value = match kind {
                    Kind::SkillExperience => u32::try_from(amount)
                        .map_err(|_| SkillTransitionError::ExperienceOverflow)?,
                    Kind::SkillPoints => {
                        // ACE queues the raises. Each iteration sees the same pre-award
                        // next rank. Use a bounded product and cap the combined award.
                        let count = u32::try_from(amount)
                            .map_err(|_| SkillTransitionError::ExperienceOverflow)?;
                        (next - before.experience_spent).saturating_mul(count)
                    }
                    Kind::LevelSkillExperience => {
                        let rounded = (f64::from(next - current) * percent).round_ties_even();
                        if !rounded.is_finite()
                            || percent < 0.
                            || rounded > f64::from(u32::MAX)
                            || minimum > i64::from(u32::MAX)
                        {
                            return Err(SkillTransitionError::ExperienceOverflow);
                        }
                        let mut value = rounded as u32;
                        if let Ok(limit) = u32::try_from(maximum)
                            && limit > 0
                        {
                            value = value.min(limit);
                        }
                        value.max(minimum.max(0) as u32)
                    }
                    _ => return Err(SkillTrainingRejection::Unavailable.into()),
                };
                value.min(left)
            } else {
                0
            };
        let earned = self
            .propose_earned_experience(services, levels, u64::from(earned_amount))
            .map_err(|_| SkillTransitionError::ExperienceOverflow)?;
        let proposal = self.propose(|next| {
            next.adopt_earned_experience(&mut services.clone(), earned.clone())
                .map_err(|_| SkillTransitionError::ExperienceOverflow)?;
            // GrantXP caps total character XP. Never debit a player's old available
            // balance when the award was clipped or the character was already capped.
            if earned.credited != 0 {
                next.revision = self.revision;
                next.raise(RaiseProgression {
                    target,
                    amount: earned.credited as u32,
                })
                .map_err(|_| SkillTransitionError::ExperienceOverflow)?;
            }
            Ok(SkillTransitionChange {
                before,
                after: next
                    .projection(target)
                    .ok_or(SkillTrainingRejection::Unavailable)?,
                revision: next.revision,
                available_experience: next.available_experience,
                available_skill_credits: next
                    .available_skill_credits()
                    .ok_or(SkillTrainingRejection::Unavailable)?,
                augmentation_added: false,
            })
        })?;
        Ok((proposal, earned))
    }
}
