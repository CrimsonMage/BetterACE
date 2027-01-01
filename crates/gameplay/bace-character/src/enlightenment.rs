//! Character-owned ceremony rules from pinned ACE Entity/Enlightenment.cs.
use crate::{CharacterProgression, CharacterServiceState, is_locked_skill};
use bace_gameplay_api::{ProgressionTarget, SkillAdvancement, TraitDetails};

pub const ENLIGHTENMENT_AURAS: [u32; 11] = [333, 334, 335, 336, 338, 339, 340, 342, 343, 344, 365];
pub const ENLIGHTENMENT_SOCIETIES: [u32; 3] = [287, 288, 289];
pub const ENLIGHTENMENT_CERTIFICATE: u32 = 46421;
pub const ENLIGHTENMENT_TITLES: [u32; 5] = [889, 890, 891, 892, 893];
pub const ENLIGHTENMENT_CLEARED_INTS: [u32; 17] = [
    281, 287, 288, 289, 322, 333, 334, 335, 336, 338, 339, 340, 341, 342, 343, 344, 365,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnlightenmentError {
    Level,
    Auras,
    Society,
    Space,
    Maximum,
    IncompleteCharacter,
    Stale,
}

impl EnlightenmentError {
    pub fn message(self) -> &'static str {
        match self {
            Self::Level => "You must be level 275 for enlightenment.",
            Self::Auras => "You must have all luminance auras for enlightenment.",
            Self::Society => {
                "You must be a Master of one of the Societies of Dereth for enlightenment."
            }
            Self::Space => {
                "You must have at least 25 free inventory slots in your main pack for enlightenment."
            }
            Self::Maximum => "You have already reached the maximum enlightenment level!",
            Self::IncompleteCharacter | Self::Stale => {
                "Your character is unable to begin enlightenment right now."
            }
        }
    }
}

pub fn check_enlightenment(
    character: &CharacterServiceState,
    integer: impl Fn(u32) -> i32,
    free_main_slots: u32,
) -> Result<(), EnlightenmentError> {
    if character.level < 275 {
        return Err(EnlightenmentError::Level);
    }
    if ENLIGHTENMENT_AURAS
        .into_iter()
        .map(|id| i64::from(integer(id)))
        .sum::<i64>()
        != 65
    {
        return Err(EnlightenmentError::Auras);
    }
    if !ENLIGHTENMENT_SOCIETIES
        .into_iter()
        .any(|id| integer(id) == 1001)
    {
        return Err(EnlightenmentError::Society);
    }
    if free_main_slots < 25 {
        return Err(EnlightenmentError::Space);
    }
    if character.enlightenment >= ENLIGHTENMENT_TITLES.len() as u32 {
        return Err(EnlightenmentError::Maximum);
    }
    Ok(())
}

pub struct EnlightenmentProgression {
    expected_revision: u64,
    progression: CharacterProgression,
    pub services: CharacterServiceState,
    pub title: Option<u32>,
}

impl EnlightenmentProgression {
    pub fn progression(&self) -> &CharacterProgression {
        &self.progression
    }
    pub fn set_vital_currents(&mut self, currents: [u32; 3]) {
        use bace_gameplay_api::VitalId;
        for (vital, current) in [VitalId::MaxHealth, VitalId::MaxStamina, VitalId::MaxMana]
            .into_iter()
            .zip(currents)
        {
            if let Some(entry) = self
                .progression
                .traits
                .get_mut(&ProgressionTarget::Vital(vital))
                && let Some(TraitDetails::Vital { current: old, .. }) = &mut entry.details
            {
                *old = current;
            }
        }
    }
}

impl CharacterProgression {
    /// Stage a full reset from already validated eligibility and starting-credit inputs.
    pub fn prepare_enlightenment(
        &self,
        services: &CharacterServiceState,
        starting_skill_credits: u32,
    ) -> Result<EnlightenmentProgression, EnlightenmentError> {
        let mut after = self.pending_copy();
        let training = after
            .training
            .as_mut()
            .ok_or(EnlightenmentError::IncompleteCharacter)?;
        if starting_skill_credits > i32::MAX as u32 {
            return Err(EnlightenmentError::IncompleteCharacter);
        }
        let title = *ENLIGHTENMENT_TITLES
            .get(services.enlightenment as usize)
            .ok_or(EnlightenmentError::Maximum)?;
        for (trait_id, entry) in &mut after.traits {
            if let ProgressionTarget::Skill(skill) = *trait_id {
                if (entry.progress.advancement as u32) < SkillAdvancement::Trained as u32 {
                    continue;
                }
                let Some(TraitDetails::Skill {
                    initial_level,
                    resistance_at_last_check,
                    last_used_time,
                }) = entry.details
                else {
                    return Err(EnlightenmentError::IncompleteCharacter);
                };
                if !is_locked_skill(skill) {
                    entry.progress.advancement = SkillAdvancement::Untrained;
                } else if entry.progress.advancement == SkillAdvancement::Specialized
                    && !training.augmentation_skills.contains(&skill)
                {
                    entry.progress.advancement = SkillAdvancement::Trained;
                }
                let initial_level = if entry.progress.advancement == SkillAdvancement::Untrained
                    || entry.progress.advancement != self.traits[trait_id].progress.advancement
                {
                    0
                } else {
                    initial_level
                };
                entry.details = Some(TraitDetails::Skill {
                    initial_level,
                    resistance_at_last_check,
                    last_used_time,
                });
            }
            entry.progress.experience_spent = 0;
        }
        training.credits = starting_skill_credits;
        after.available_experience = 0;
        after.luminance = None;
        after
            .touch_revision()
            .map_err(|_| EnlightenmentError::IncompleteCharacter)?;
        let granted = !services.titles.contains(&title);
        let mut services = services
            .propose_title(self.revision, title)
            .map_err(|_| EnlightenmentError::IncompleteCharacter)?
            .after;
        services.level = 1;
        services.total_experience = 0;
        services.enlightenment += 1;
        services
            .validate()
            .map_err(|_| EnlightenmentError::IncompleteCharacter)?;
        Ok(EnlightenmentProgression {
            expected_revision: self.revision,
            progression: after,
            services,
            title: granted.then_some(title),
        })
    }

    pub fn adopt_enlightenment(
        &mut self,
        ceremony: EnlightenmentProgression,
    ) -> Result<CharacterServiceState, Box<EnlightenmentProgression>> {
        if self.revision != ceremony.expected_revision {
            return Err(Box::new(ceremony));
        }
        *self = ceremony.progression;
        Ok(ceremony.services)
    }
}
