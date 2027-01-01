//! A kit attempt holds the same character revision as its durable item charge.
use super::*;
impl Characters {
    pub(crate) fn healing_kit_operation(&self, actor: EntityId) -> Option<u64> {
        self.entries.get(&actor)?.healing_kit
    }
    pub(crate) fn reserve_healing_kit(
        &mut self,
        actor: EntityId,
        operation: u64,
    ) -> Result<u64, ()> {
        if operation == 0 || self.reserved(actor) {
            return Err(());
        }
        let entry = self.entries.get_mut(&actor).ok_or(())?;
        let before = entry.progression.revision();
        before.checked_add(1).ok_or(())?;
        entry.healing_kit = Some(operation);
        Ok(before)
    }
    pub(crate) fn validate_healing_kit(
        &self,
        actor: EntityId,
        operation: u64,
        revision: u64,
    ) -> Result<(), ()> {
        let entry = self.entries.get(&actor).ok_or(())?;
        if entry.healing_kit != Some(operation) || entry.progression.revision() != revision {
            return Err(());
        }
        Ok(())
    }
    pub(crate) fn commit_healing_kit(
        &mut self,
        actor: EntityId,
        operation: u64,
        revision: u64,
    ) -> Result<(), ()> {
        self.validate_healing_kit(actor, operation, revision)?;
        let entry = self.entries.get_mut(&actor).ok_or(())?;
        entry.progression.touch_revision().map_err(|_| ())?;
        entry.healing_kit = None;
        Ok(())
    }
    pub(crate) fn commit_healing_proficiency(
        &mut self,
        ticket: &crate::HealingKitTicket,
        levels: &bace_character::CharacterLevelTable,
    ) -> Result<(), ()> {
        let actor = ticket.context.actor;
        self.validate_healing_kit(actor, ticket.operation, ticket.actor_revision)?;
        let entry = self.entries.get_mut(&actor).ok_or(())?;
        let skill = ticket.proficiency.as_ref().ok_or(())?;
        entry
            .progression
            .adopt_proficiency(
                entry.native_services.as_mut().ok_or(())?,
                levels,
                &skill.change,
            )
            .map_err(|_| ())?;
        entry.healing_kit = None;
        Ok(())
    }
    pub(crate) fn reject_healing_kit(
        &mut self,
        actor: EntityId,
        operation: u64,
        revision: u64,
    ) -> Result<(), ()> {
        self.validate_healing_kit(actor, operation, revision)?;
        self.entries.get_mut(&actor).ok_or(())?.healing_kit = None;
        Ok(())
    }
}

impl Characters {
    /// The contract, quest, item and cooldown share a single actor revision.
    pub(crate) fn commit_item_contract(
        &mut self,
        ticket: &crate::HealingKitTicket,
        change: &bace_quests::ContractChange,
    ) -> Result<(), ()> {
        let actor = ticket.context.actor;
        let mut after = self.contracts(actor).ok_or(())?.clone();
        after.adopt(change.clone()).map_err(|_| ())?;
        self.commit_healing_kit(actor, ticket.operation, ticket.actor_revision)?;
        self.entries
            .get_mut(&actor)
            .expect("validated contract owner")
            .contracts = Some(after);
        Ok(())
    }
}
