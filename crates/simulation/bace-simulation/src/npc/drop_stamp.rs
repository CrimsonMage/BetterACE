//! Drop StampQuest uses the same player registry, imported definition and
//! simulation clock as the NPC host. No change is adopted during preparation.
use super::Npcs;
use bace_gameplay_api::InventoryRejection as E;
use bace_quests::{QuestChange, QuestMutation, quest_key};
use bace_types::EntityId;

impl Npcs {
    pub(crate) fn propose_drop_stamp(
        &self,
        actor: EntityId,
        name: &str,
        tick: u64,
    ) -> Result<QuestChange, E> {
        let now = self.unix_seconds_at(tick).map_err(|_| E::InvalidState)?;
        let key = quest_key(name).map_err(|_| E::InvalidState)?;
        let definition = self.definitions.get(&key).ok_or(E::InvalidState)?;
        self.quests
            .get(&actor)
            .ok_or(E::NotBound)?
            .propose(name, QuestMutation::Stamp, Some(definition), now)
            .map_err(|_| E::InvalidState)
    }
    pub(crate) fn validate_drop_stamp(
        &self,
        actor: EntityId,
        change: &QuestChange,
    ) -> Result<(), E> {
        let quests = self.quests.get(&actor).ok_or(E::NotBound)?;
        if quests.revision() != change.before_revision || quests.get(&change.name) != change.before
        {
            return Err(E::InvalidState);
        }
        Ok(())
    }
    pub(crate) fn adopt_drop_stamp(&mut self, actor: EntityId, change: QuestChange) {
        self.quests
            .get_mut(&actor)
            .expect("checked Drop quest owner")
            .adopt(change)
            .expect("checked Drop quest revision");
    }
}
