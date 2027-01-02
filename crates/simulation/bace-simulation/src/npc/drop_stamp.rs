//! Preview the whole ordered item script against the player's live quest
//! registry. Only an exact placement commit permits adoption.
use super::Npcs;
use bace_emotes::{ItemQuestAction, ItemQuestProgram};
use bace_gameplay_api::InventoryRejection as E;
use bace_quests::{QuestChange, QuestMutation, quest_key};
use bace_types::EntityId;

impl Npcs {
    pub(crate) fn propose_item_quests<'a>(
        &self,
        actor: EntityId,
        scripts: impl IntoIterator<Item = &'a ItemQuestProgram>,
        tick: u64,
    ) -> Result<Vec<QuestChange>, E> {
        let actions = scripts
            .into_iter()
            .flat_map(ItemQuestProgram::actions)
            .take(33)
            .collect::<Vec<_>>();
        if actions.is_empty() || actions.len() > 32 {
            return Err(E::Capacity);
        }
        let now = self.unix_seconds_at(tick).map_err(|_| E::InvalidState)?;
        let mut preview = self
            .quests
            .get(&actor)
            .ok_or(E::NotBound)?
            .preview_keys(actions.iter().map(|action| action.name()))
            .map_err(|_| E::InvalidState)?;
        let mut changes = Vec::with_capacity(actions.len());
        for action in actions {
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

impl Npcs {
    pub(crate) fn propose_contract_stamp(
        &self,
        actor: EntityId,
        contract: u32,
        quest: Option<&str>,
        tick: u64,
    ) -> Result<Option<QuestChange>, E> {
        if !self.contract_catalog_loaded || !self.contract_definitions.contains_key(&contract) {
            return Err(E::InvalidState);
        }
        // Gem.UseGem needs a valid DAT definition but never stamps a quest.
        let Some(quest) = quest else {
            return Ok(None);
        };
        let key = quest_key(quest).map_err(|_| E::InvalidState)?;
        let now = self.unix_seconds_at(tick).map_err(|_| E::InvalidState)?;
        self.quests
            .get(&actor)
            .ok_or(E::NotBound)?
            .propose(&key, QuestMutation::Stamp, self.definitions.get(&key), now)
            .map(Some)
            .map_err(|_| E::InvalidState)
    }
}
