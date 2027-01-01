//! ACE Portal.CheckUseRequirements treats an existing, still active stamp as
//! access. A missing world definition prevents another solve in ACE.
use super::*;

impl Npcs {
    pub(crate) fn portal_quest_allowed(
        &self,
        actor: EntityId,
        name: &str,
        tick: u64,
    ) -> Result<bool, NpcFailure> {
        let key = bace_quests::quest_key(name).map_err(|_| NpcFailure::InvalidInput)?;
        let Some(progress) = self.quests.get(&actor).and_then(|quests| quests.get(&key)) else {
            return Ok(false);
        };
        let now = self
            .epoch
            .ok_or(NpcFailure::MissingContent)?
            .checked_add(u32::try_from(tick / 30).map_err(|_| NpcFailure::InvalidInput)?)
            .ok_or(NpcFailure::InvalidInput)?;
        let eligibility =
            bace_quests::next_solve(self.definitions.get(&key), Some(&progress), now, 1.0)
                .map_err(|_| NpcFailure::InvalidInput)?;
        Ok(eligibility != bace_quests::QuestEligibility::Ready)
    }

    pub(crate) fn portal_gem_quest(
        &self,
        actor: EntityId,
        name: &str,
    ) -> Option<(&bace_quests::QuestRegistry, &bace_quests::QuestDefinition)> {
        let key = bace_quests::quest_key(name).ok()?;
        Some((self.quests.get(&actor)?, self.definitions.get(&key)?))
    }
}
