//! Preview the whole ordered item script against the player's live quest
//! registry. Only an exact placement commit permits adoption.
use super::Npcs;
use bace_emotes::{ItemQuestAction, ItemQuestProgram};
use bace_gameplay_api::InventoryRejection as E;
use bace_quests::{QuestChange, QuestMutation, quest_key};
use bace_types::EntityId;

impl Npcs {
    pub(crate) fn propose_item_quests(
        &self,
        actor: EntityId,
        script: &ItemQuestProgram,
        tick: u64,
    ) -> Result<Vec<QuestChange>, E> {
        let now = self.unix_seconds_at(tick).map_err(|_| E::InvalidState)?;
        let mut preview = self
            .quests
            .get(&actor)
            .ok_or(E::NotBound)?
            .preview_keys(script.actions().iter().map(ItemQuestAction::name))
            .map_err(|_| E::InvalidState)?;
        let mut changes = Vec::with_capacity(script.actions().len());
        for action in script.actions() {
            let key = quest_key(action.name()).map_err(|_| E::InvalidState)?;
            let mutation = match action {
                ItemQuestAction::Stamp(_) => QuestMutation::Stamp,
                ItemQuestAction::Erase(_) => QuestMutation::Erase,
            };
            let definition = self.definitions.get(&key);
            let change = preview
                .propose(&key, mutation, definition, now)
                .map_err(|_| E::InvalidState)?;
            preview.adopt(change.clone()).map_err(|_| E::InvalidState)?;
            changes.push(change);
        }
        Ok(changes)
    }
    pub(crate) fn validate_item_quests(
        &self,
        actor: EntityId,
        changes: &[QuestChange],
    ) -> Result<(), E> {
        let mut preview = self
            .quests
            .get(&actor)
            .ok_or(E::NotBound)?
            .preview_keys(changes.iter().map(|change| change.name.as_str()))
            .map_err(|_| E::InvalidState)?;
        for change in changes {
            preview.adopt(change.clone()).map_err(|_| E::InvalidState)?;
        }
        Ok(())
    }
    pub(crate) fn adopt_item_quests(&mut self, actor: EntityId, changes: Vec<QuestChange>) {
        let registry = self
            .quests
            .get_mut(&actor)
            .expect("checked inventory quest owner");
        for change in changes {
            registry
                .adopt(change)
                .expect("checked inventory quest revision");
        }
    }
}
