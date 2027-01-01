//! ACE 47edade3 EmoteManager.InqQuest branches to StampQuest once for
//! FaciltyHubFound_1111. EnchantmentManager.StartCooldown uses the gem as
//! caster. BetterACE publishes both only with the portal's durable receipt.
use super::*;
use bace_magic::{EnchantmentEntry, EnchantmentRegistry};
use bace_quests::{QuestChange, QuestDefinition, QuestEligibility, QuestMutation, QuestRegistry};

const QUEST: &str = "FaciltyHubFound_1111";
const GROUP: u16 = 221;
const SECONDS: f64 = 30.;

#[derive(Clone, Debug, PartialEq)]
pub struct PortalGemReceipt {
    quest: QuestChange,
    registry_revision: u64,
    cooldown: EnchantmentEntry,
}

impl PortalGemReceipt {
    /// Preview the authored item against the current character owners. On
    /// repeat uses keep the old completion time and count as a read fence.
    pub fn prepare(
        item: EntityId,
        registry: &EnchantmentRegistry,
        quests: &QuestRegistry,
        definition: &QuestDefinition,
        now: u32,
    ) -> Result<Self, PortalError> {
        if item.0 == 0 || definition.minimum_delta_seconds != 0 || definition.maximum_solves != 1 {
            return Err(PortalError::Invalid);
        }
        let before = quests.get(QUEST);
        let quest = if bace_quests::next_solve(Some(definition), before.as_ref(), now, 1.)
            .map_err(|_| PortalError::Quest)?
            == QuestEligibility::Ready
        {
            quests
                .propose(QUEST, QuestMutation::Stamp, Some(definition), now)
                .map_err(|_| PortalError::Quest)?
        } else {
            QuestChange {
                name: bace_quests::quest_key(QUEST).map_err(|_| PortalError::Quest)?,
                before,
                after: before,
                before_revision: quests.revision(),
                after_revision: quests.revision(),
            }
        };
        Self::check_group(registry)?;
        let proposal = registry
            .propose_cooldown(GROUP, item.0, SECONDS)
            .map_err(|_| PortalError::Capacity)?;
        let cooldown = registry
            .preview(&proposal)
            .map_err(|_| PortalError::Conflict)?
            .pop()
            .ok_or(PortalError::Conflict)?;
        Ok(Self {
            quest,
            registry_revision: registry.revision(),
            cooldown,
        })
    }
    fn check_group(registry: &EnchantmentRegistry) -> Result<(), PortalError> {
        if registry
            .entries()
            .iter()
            .any(|e| e.spell == u32::from(0x8000 | GROUP))
        {
            Err(PortalError::RecentTeleport)
        } else {
            Ok(())
        }
    }
    pub fn quest(&self) -> &QuestChange {
        &self.quest
    }
    pub fn cooldown(&self) -> &EnchantmentEntry {
        &self.cooldown
    }
    pub fn registry_revision(&self) -> u64 {
        self.registry_revision
    }
}

impl Kernel {
    pub(in crate::kernel) fn check_portal_gem_cooldown(
        &self,
        actor: EntityId,
    ) -> Result<(), PortalError> {
        PortalGemReceipt::check_group(self.magic.registry(actor).ok_or(PortalError::Conflict)?)
    }
    pub(super) fn prepare_portal_gem_receipt(
        &self,
        actor: EntityId,
        item: EntityId,
    ) -> Result<PortalGemReceipt, PortalError> {
        if !self.magic.registry_reserved(actor) || self.magic.registry_failure(actor).is_some() {
            return Err(PortalError::Conflict);
        }
        let (quests, definition) = self
            .npcs
            .portal_gem_quest(actor, QUEST)
            .ok_or(PortalError::MissingAssets)?;
        PortalGemReceipt::prepare(
            item,
            self.magic.registry(actor).ok_or(PortalError::Conflict)?,
            quests,
            definition,
            self.npcs
                .unix_seconds_at(self.tick)
                .map_err(|_| PortalError::Conflict)?,
        )
    }

    pub(super) fn can_adopt_portal_gem_receipt(
        &self,
        actor: EntityId,
        receipt: &PortalGemReceipt,
    ) -> bool {
        self.magic.can_accept()
            && self.magic.registry_reserved(actor)
            && self.magic.registry(actor).is_some_and(|r| {
                r.revision() == receipt.registry_revision
                    && r.propose_cooldown(GROUP, receipt.cooldown.caster, SECONDS)
                        .is_ok()
            })
            && self
                .npcs
                .validate_item_quests(actor, std::slice::from_ref(&receipt.quest))
                .is_ok()
    }

    pub(super) fn adopt_portal_gem_receipt(&mut self, actor: EntityId, receipt: PortalGemReceipt) {
        let registry = self.magic.registry(actor).expect("reserved gem owner");
        let cooldown = registry
            .propose_cooldown(GROUP, receipt.cooldown.caster, SECONDS)
            .expect("preflighted portal cooldown");
        if receipt.quest.before != receipt.quest.after {
            self.npcs.adopt_item_quests(actor, vec![receipt.quest]);
        }
        self.magic.adopt_skill_device_cooldown(actor, cooldown);
        // The committed portal checkpoint already owns the registry change.
        self.registry_revisions
            .insert(actor, receipt.registry_revision + 1);
    }
}

#[cfg(test)]
mod tests;
