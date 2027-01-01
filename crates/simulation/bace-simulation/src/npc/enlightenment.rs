//! Ceremony state held alongside the NPC joint inventory receipt.
use super::Npcs;
use bace_character::{CharacterServiceState, EnlightenmentProgression, ProgressionSnapshot};
use bace_quests::{QuestMutation, QuestProgress, QuestRegistry, QuestRegistryError};
use bace_types::EntityId;
use std::sync::Arc;

impl Npcs {
    pub(crate) fn ceremony_quests(&self, actor: EntityId) -> Option<&QuestRegistry> {
        self.quests.get(&actor)
    }

    pub(crate) fn replace_ceremony_quests(
        &mut self,
        actor: EntityId,
        quests: QuestRegistry,
    ) -> bool {
        let Some(current) = self.quests.get_mut(&actor) else {
            return false;
        };
        *current = quests;
        true
    }
}

const CLEARED_QUESTS: &[&str] = &[
    "SocietyMember",
    "CelestialHandMember",
    "EnlightenedCelestialHandMaster",
    "EldrytchWebMember",
    "EnlightenedEldrytchWebMaster",
    "RadiantBloodMember",
    "EnlightenedRadiantBloodMaster",
    "EFULNorthManaFieldUsed",
    "EFULSouthManaFieldUsed",
    "EFULEastManaFieldUsed",
    "EFULWestManaFieldUsed",
    "EFULCenterManaFieldUsed",
    "EFMLNorthManaFieldUsed",
    "EFMLSouthManaFieldUsed",
    "EFMLEastManaFieldUsed",
    "EFMLWestManaFieldUsed",
    "EFMLCenterManaFieldUsed",
    "EFLLNorthManaFieldUsed",
    "EFLLSouthManaFieldUsed",
    "EFLLEastManaFieldUsed",
    "EFLLWestManaFieldUsed",
    "EFLLCenterManaFieldUsed",
    "OracleLuminanceRewardsAccess_1110",
    "LoyalToShadeOfLadyAdja",
    "LoyalToKahiri",
    "LoyalToLiamOfGelid",
    "LoyalToLordTyragar",
];
const SOCIETY_MASTER_STAMPS: [&str; 3] = [
    "EnlightenedCelestialHandMaster",
    "EnlightenedEldrytchWebMaster",
    "EnlightenedRadiantBloodMaster",
];

#[derive(Clone, Debug)]
pub struct NpcEnlightenmentSnapshot {
    pub progression: Arc<ProgressionSnapshot>,
    pub services: CharacterServiceState,
    pub quests: Arc<[(String, QuestProgress)]>,
    pub title: Option<u32>,
}
impl PartialEq for NpcEnlightenmentSnapshot {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.progression, &other.progression)
            && self.services == other.services
            && self.quests == other.quests
            && self.title == other.title
    }
}

pub(crate) struct NpcEnlightenmentHold {
    pub progression: EnlightenmentProgression,
    pub quests: QuestRegistry,
    pub expected_properties: u64,
    pub properties: bace_entity::EntityProperties,
    pub physical: Arc<bace_combat::preparation::PreparedPhysicalRefreshSource>,
    pub magic: bace_magic::MagicDamageProfile,
}

impl NpcEnlightenmentHold {
    pub(crate) fn prepare_quests(
        current: &QuestRegistry,
        mastery: [bool; 3],
        now: u32,
    ) -> Result<QuestRegistry, QuestRegistryError> {
        let mut after = QuestRegistry::restore_snapshot(
            current.revision(),
            current
                .iter()
                .map(|(name, row)| (name.into(), row))
                .collect(),
        )?;
        for name in CLEARED_QUESTS {
            after.adopt(after.propose(name, QuestMutation::Erase, None, now)?)?;
        }
        for (name, has_mastery) in SOCIETY_MASTER_STAMPS.into_iter().zip(mastery) {
            if has_mastery {
                after.adopt(after.propose(name, QuestMutation::Stamp, None, now)?)?;
            }
        }
        Ok(after)
    }

    pub(crate) fn snapshot(&self) -> NpcEnlightenmentSnapshot {
        NpcEnlightenmentSnapshot {
            progression: Arc::new(self.progression.progression().read_snapshot()),
            services: self.progression.services.clone(),
            quests: self
                .quests
                .iter()
                .map(|(name, progress)| (name.into(), progress))
                .collect(),
            title: self.progression.title,
        }
    }
}
