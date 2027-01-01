//! Skill proposals reserve the character until the exact durable receipt arrives.
use super::*;
use bace_character::{
    DeviceChange, SkillProposal, SkillTransitionChange, SkillTransitionError, SkillWieldRequirement,
};
use bace_gameplay_api::TrainSkill;
#[derive(Clone, Debug)]
pub enum SkillIntent {
    Train(TrainSkill),
    Specialize(u32),
    Lower {
        skill: u32,
        wielded: Vec<SkillWieldRequirement>,
    },
    Reset(u32),
    Augment {
        skill: u32,
        experience_cost: u64,
    },
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkillTicket<T = SkillTransitionChange> {
    pub operation: u64,
    pub context: ActionContext,
    pub change: T,
    pub expected_revision: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkillActionError {
    Authority(ProgressionActionRejection),
    Domain(SkillTransitionError),
    Busy,
    Capacity,
    Receipt,
    Profile,
}
impl From<SkillTicket> for SkillTicket<DeviceChange> {
    fn from(t: SkillTicket) -> Self {
        Self {
            operation: t.operation,
            context: t.context,
            expected_revision: t.expected_revision,
            change: t.change.into(),
        }
    }
}
impl SkillTicket<DeviceChange> {
    pub fn as_skill(self) -> Option<SkillTicket> {
        let DeviceChange::Skill(change) = self.change else {
            return None;
        };
        Some(SkillTicket {
            operation: self.operation,
            context: self.context,
            expected_revision: self.expected_revision,
            change,
        })
    }
}
pub(super) struct PendingSkill {
    ticket: SkillTicket<DeviceChange>,
    proposal: SkillProposal<DeviceChange>,
}
impl Characters {
    pub(crate) fn pending_skill_operation(&self, actor: EntityId) -> Option<u64> {
        self.entries
            .get(&actor)?
            .skill
            .as_ref()
            .map(|s| s.ticket.operation)
    }
    pub(crate) fn propose_skill(
        &mut self,
        context: ActionContext,
        intent: SkillIntent,
        exists: bool,
    ) -> Result<SkillTicket, SkillActionError> {
        self.propose_device(context, exists, |state| {
            match intent {
                SkillIntent::Train(v) => state.propose_train_skill(v),
                SkillIntent::Specialize(v) => state.propose_specialize_skill(v),
                SkillIntent::Lower { skill, wielded } => state.propose_lower_skill(skill, &wielded),
                SkillIntent::Reset(v) => state.propose_reset_skill(v),
                SkillIntent::Augment {
                    skill,
                    experience_cost,
                } => state.propose_augment_skill(skill, experience_cost),
            }
            .map(SkillProposal::into_device)
        })?
        .as_skill()
        .ok_or(SkillActionError::Receipt)
    }
    pub(crate) fn propose_device(
        &mut self,
        context: ActionContext,
        exists: bool,
        prepare: impl FnOnce(
            &CharacterProgression,
        ) -> Result<SkillProposal<DeviceChange>, SkillTransitionError>,
    ) -> Result<SkillTicket<DeviceChange>, SkillActionError> {
        if self.reserved(context.actor) {
            return Err(SkillActionError::Busy);
        }
        self.authorize(context, exists)
            .map_err(SkillActionError::Authority)?;
        let operation = self
            .next_skill
            .checked_add(1)
            .ok_or(SkillActionError::Capacity)?;
        let entry = self
            .entries
            .get_mut(&context.actor)
            .ok_or(SkillActionError::Receipt)?;
        let proposal = prepare(&entry.progression).map_err(SkillActionError::Domain)?;
        let ticket = SkillTicket {
            operation,
            context,
            change: proposal.change(),
            expected_revision: proposal.expected_revision(),
        };
        entry.skill = Some(PendingSkill { ticket, proposal });
        self.next_skill = operation;
        Ok(ticket)
    }
    pub(crate) fn proposed_skill_state(
        &self,
        ticket: impl Into<SkillTicket<DeviceChange>>,
    ) -> Result<&CharacterProgression, SkillActionError> {
        let ticket = ticket.into();
        self.validate_skill_ticket(ticket)?;
        Ok(self.entries[&ticket.context.actor]
            .skill
            .as_ref()
            .ok_or(SkillActionError::Receipt)?
            .proposal
            .proposed_state())
    }
    pub(crate) fn validate_skill_ticket(
        &self,
        ticket: impl Into<SkillTicket<DeviceChange>>,
    ) -> Result<(), SkillActionError> {
        let ticket = ticket.into();
        let entry = self
            .entries
            .get(&ticket.context.actor)
            .ok_or(SkillActionError::Receipt)?;
        let pending = entry
            .skill
            .as_ref()
            .filter(|pending| pending.ticket == ticket)
            .ok_or(SkillActionError::Receipt)?;
        let before = pending.proposal.expected_state();
        if entry.progression.revision() != before.revision()
            || entry.progression.available_experience() != before.available_experience()
            || entry.progression.available_skill_credits() != before.available_skill_credits()
            || !entry.progression.traits().eq(before.traits())
            || !entry
                .progression
                .augmented_skills()
                .eq(before.augmented_skills())
        {
            return Err(SkillActionError::Receipt);
        }
        Ok(())
    }
    pub(crate) fn commit_skill<T: Copy>(
        &mut self,
        original: SkillTicket<T>,
    ) -> Result<T, SkillActionError>
    where
        SkillTicket<T>: Into<SkillTicket<DeviceChange>>,
    {
        let ticket = original.into();
        let entry = self
            .entries
            .get_mut(&ticket.context.actor)
            .ok_or(SkillActionError::Receipt)?;
        if entry.skill.as_ref().is_none_or(|p| p.ticket != ticket) {
            return Err(SkillActionError::Receipt);
        }
        let pending = entry.skill.take().ok_or(SkillActionError::Receipt)?;
        match entry.progression.adopt_skill_proposal(pending.proposal) {
            Ok(_) => Ok(original.change),
            Err(stale) => {
                entry.skill = Some(PendingSkill {
                    ticket,
                    proposal: stale.0,
                });
                Err(SkillActionError::Receipt)
            }
        }
    }
    pub(crate) fn reject_skill(
        &mut self,
        ticket: impl Into<SkillTicket<DeviceChange>>,
    ) -> Result<(), SkillActionError> {
        let ticket = ticket.into();
        let entry = self
            .entries
            .get_mut(&ticket.context.actor)
            .ok_or(SkillActionError::Receipt)?;
        if entry.skill.as_ref().is_none_or(|p| p.ticket != ticket) {
            return Err(SkillActionError::Receipt);
        }
        entry.skill = None;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SkillStage {
    Proposed(SkillTicket),
    Committed(SkillTicket),
    RolledBack(SkillTicket),
}
pub type SkillOutcome = bace_gameplay_api::ActionResult<SkillStage, SkillActionError>;
pub type UiOutcome = bace_gameplay_api::ActionResult<u64, bace_gameplay_api::UiError>;
