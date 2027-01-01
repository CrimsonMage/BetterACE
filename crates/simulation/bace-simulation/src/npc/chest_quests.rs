//! ACE 47edade3 Chest.CheckUseRequirements and EmoteManager.OnQuest.
//! Opening a chest changes the player's timer. The player snapshot carries
//! it into routine, logout and valuable item placement saves.
use super::*;
use bace_gameplay_api::{DoorChange, DoorRejection};
use bace_quests::{QuestEligibility, QuestMutation, QuestProgress};

impl Npcs {
    pub(crate) fn chest_quest(
        &self,
        actor: EntityId,
        name: &str,
        tick: u64,
    ) -> Result<Result<QuestChange, DoorChange>, DoorRejection> {
        let invalid = DoorRejection::InvalidState;
        let key = bace_quests::quest_key(name).map_err(|_| invalid)?;
        if key.len() > 255 || key.contains('\0') || self.pending_participant(actor) {
            return Err(invalid);
        }
        let quests = self.quests.get(&actor).ok_or(invalid)?;
        let definition = self.definitions.get(&key).ok_or(invalid)?;
        let now = self.unix_seconds_at(tick).map_err(|_| invalid)?;
        let prior = quests.get(&key);
        match bace_quests::next_solve(Some(definition), prior.as_ref(), now, 1.)
            .map_err(|_| invalid)?
        {
            QuestEligibility::Wait { seconds } => {
                return Ok(Err(DoorChange::ChestQuestWait { seconds }));
            }
            QuestEligibility::MaximumSolves => return Ok(Err(DoorChange::ChestQuestLimit)),
            QuestEligibility::MissingDefinition => return Err(invalid),
            QuestEligibility::Ready => {}
        }
        if self
            .chest_keys
            .get(&actor)
            .is_some_and(|keys| keys.len() >= 4096 && !keys.contains(key.as_str()))
        {
            return Err(DoorRejection::Capacity);
        }
        let mutation = if prior.is_some() {
            QuestMutation::Stamp
        } else {
            QuestMutation::Update
        };
        quests
            .propose(&key, mutation, Some(definition), now)
            .map(Ok)
            .map_err(|_| invalid)
    }

    pub(crate) fn apply_chest_quest(&mut self, actor: EntityId, change: QuestChange) {
        // Keep only the names touched during this session. Future captures
        // read the quest owner, including any later NPC update or erasure.
        self.chest_keys
            .entry(actor)
            .or_default()
            .insert(Arc::from(change.name.as_str()));
        self.quests
            .get_mut(&actor)
            .expect("preflighted chest visitor")
            .adopt(change)
            .expect("preflighted chest quest");
    }

    pub(crate) fn chest_quest_rows(&self, actor: EntityId) -> Vec<(Arc<str>, QuestProgress)> {
        self.chest_keys
            .get(&actor)
            .into_iter()
            .flatten()
            .filter_map(|key| self.quest(actor, key).map(|v| (key.clone(), v)))
            .collect()
    }
}
