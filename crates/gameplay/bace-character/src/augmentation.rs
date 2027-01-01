//! ACE 47edade3 AugmentationDevice.VerifyRequirements, MaxAugs, AugProps,
//! DoAugmentation, and AugTypeHelper. The five specialization devices retain
//! the dedicated DAT rank conversion in skill_transitions.
use crate::{
    CharacterProgression, SkillProposal, SkillTransitionChange, SkillTransitionError as E,
};
use bace_gameplay_api::{AttributeId, ProgressionProjection, ProgressionTarget, TraitDetails};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DeviceChange {
    Skill(SkillTransitionChange),
    Augmentation(AugmentationChange),
}
impl From<SkillTransitionChange> for DeviceChange {
    fn from(value: SkillTransitionChange) -> Self {
        Self::Skill(value)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AugmentationRule {
    pub stat: u32,
    pub limit: i32,
    pub extra: Option<u32>,
    pub attribute: Option<AttributeId>,
}
impl AugmentationRule {
    pub fn for_kind(kind: u32) -> Option<Self> {
        let stat = match kind {
            1..=6 | 12..=21 => 217 + kind,
            22..=28 => 218 + kind,
            29..=37 => 265 + kind,
            38 | 39 => 271 + kind,
            40 => 326,
            42 => 328,
            _ => return None,
        };
        let limit = match kind {
            1..=6 => 10,
            13 | 21 => 5,
            14 => 3,
            18 => 4,
            20 | 22..=28 => 2,
            _ => 1,
        };
        let extra = match kind {
            1..=6 => Some(217),
            12 => Some(7),
            22..=28 => Some(239),
            _ => None,
        };
        // PropertyAttribute swaps Quickness and Coordination relative to AugmentationType.
        let attribute = match kind {
            3 => Some(AttributeId::Coordination),
            4 => Some(AttributeId::Quickness),
            1 | 2 | 5 | 6 => AttributeId::try_from(kind).ok(),
            _ => None,
        };
        Some(Self {
            stat,
            limit,
            extra,
            attribute,
        })
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AugmentationChange {
    pub kind: u32,
    pub cost: u64,
    pub available_experience: u64,
    pub revision: u64,
    /// New values. Both properties increase by exactly one.
    pub rank: i32,
    pub extra: Option<i32>,
    pub attribute: Option<ProgressionProjection>,
    pub capacity: Option<i32>,
}
impl CharacterProgression {
    pub fn propose_augmentation(
        &self,
        kind: u32,
        cost: u64,
        strength: u32,
        integer: impl Fn(u32) -> i32,
    ) -> Result<SkillProposal<DeviceChange>, E> {
        let rule = AugmentationRule::for_kind(kind).ok_or(E::InvalidAugmentation)?;
        let available_experience = self
            .available_experience
            .checked_sub(cost)
            .ok_or(E::InsufficientExperience)?;
        let rank = integer(rule.stat);
        let extra = rule.extra.map(&integer);
        if rank < 0 || extra.is_some_and(|v| v < 0) {
            return Err(E::InvalidAugmentation);
        }
        if matches!(rule.extra, Some(217 | 239)) && extra.is_some_and(|v| v >= rule.limit) {
            return Err(E::FamilyLimit);
        }
        if rank >= rule.limit {
            return Err(E::AlreadyAugmented);
        }
        if rule.extra == Some(7) && extra.is_some_and(|v| v >= 1024) {
            return Err(E::InvalidAugmentation);
        }
        let rank = rank + 1;
        let capacity = if rule.stat == 230 {
            Some(
                i32::try_from(u64::from(strength) * (150 + 30 * rank as u64))
                    .map_err(|_| E::InvalidAugmentation)?,
            )
        } else {
            None
        };
        self.propose(|after| {
            let attribute = if let Some(id) = rule.attribute {
                let target = ProgressionTarget::Attribute(id);
                let row = after
                    .traits
                    .get_mut(&target)
                    .ok_or(E::InvalidAugmentation)?;
                let Some(TraitDetails::Attribute { starting_value }) = &mut row.details else {
                    return Err(E::InvalidAugmentation);
                };
                // ACE's default attribute_augmentation_safety_cap is enabled.
                if *starting_value >= 96 {
                    return Err(E::InnateLimit(id));
                }
                *starting_value += 5;
                after.projection(target)
            } else {
                None
            };
            after.available_experience = available_experience;
            after.revision = after.revision.checked_add(1).ok_or(E::ExperienceOverflow)?;
            Ok(DeviceChange::Augmentation(AugmentationChange {
                kind,
                cost,
                available_experience,
                revision: after.revision,
                rank,
                extra: extra.map(|v| v + 1),
                attribute,
                capacity,
            }))
        })
    }
}
