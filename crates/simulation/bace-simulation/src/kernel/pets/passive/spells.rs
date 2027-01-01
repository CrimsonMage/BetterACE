//! ACE 47edade3 EmoteManager.HeartBeat, InqMyQuest, PetCastSpellOnOwner
//! and StampMyQuest. Passive pets live only for the current summons. The
//! source's timer therefore belongs to its active body, never the player.
use super::*;
use crate::pets::{PassiveSpell, PassiveTrigger, PreparedPassivePetSpell};
use bace_magic::{EnchantmentEntry, SpellEffect};
use bace_quests::{QuestEligibility, QuestProgress, next_solve};

fn valid_cast(cast: &bace_content::EmoteAction, spell: &crate::PreparedMagicDefinition) -> bool {
    cast.r#type == 73
        && cast.delay == 0.
        && cast.spell_id.and_then(|id| u32::try_from(id).ok()) == Some(spell.spell.spell.id)
        && spell.spell.spell.id != 0
        && spell.metadata.is_some()
        && matches!(&spell.spell.spell.effect, SpellEffect::Enchantment(s)
            if s.beneficial && s.duration > 0. && s.duration.is_finite() && s.set_id.is_none())
}

impl PreparedPassivePetSpell {
    /// Only Mouf's immediate Give -> DirectBroadcast -> PetCastSpellOnOwner
    /// shape is supported. Conflicting choices or additional gates fail closed.
    pub fn prepare_give(
        template: u32,
        creature_type: Option<i32>,
        emotes: &[bace_content::Emote],
        radius: f32,
        spell: Arc<crate::PreparedMagicDefinition>,
    ) -> Result<Self, PetError> {
        let invalid = PetError::InvalidProfile;
        let mut sets = emotes.iter().filter(|set| set.category == 6);
        let set = sets.next().ok_or(invalid)?;
        let [announce, cast] = set.actions.as_slice() else {
            return Err(invalid);
        };
        let item = set.weenie_class_id.filter(|id| *id != 0).ok_or(invalid)?;
        let message = announce
            .message
            .as_deref()
            .filter(|m| !m.is_empty() && m.len() <= 1024 && !m.contains('\0'))
            .ok_or(invalid)?;
        if template == 0
            || !radius.is_finite()
            || radius < 0.
            || sets.next().is_some()
            || set.probability != 1.
            || set.quest.is_some()
            || set.style.is_some()
            || set.substyle.is_some()
            || set.min_health.is_some()
            || set.max_health.is_some()
            || set.vendor_type.is_some()
            || announce.r#type != 18
            || announce.delay != 0.
            || !valid_cast(cast, &spell)
        {
            return Err(invalid);
        }
        Ok(Self {
            template,
            spell,
            trigger: PassiveTrigger::Give {
                creature_type,
                item,
                message: message.to_owned(),
                radius,
            },
        })
    }
    pub fn give_message(&self) -> Option<&str> {
        match &self.trigger {
            PassiveTrigger::Give { message, .. } => Some(message),
            PassiveTrigger::Ready { .. } => None,
        }
    }

    /// Recognize the complete deterministic Ready -> MyQuest failure -> cast
    /// and stamp chain. Do not turn a conditional or delayed row into a free cast.
    pub fn prepare(
        template: u32,
        emotes: &[bace_content::Emote],
        interval: f64,
        spell: Arc<crate::PreparedMagicDefinition>,
    ) -> Result<Self, PetError> {
        let invalid = PetError::InvalidProfile;
        let mut sets = emotes
            .iter()
            .filter(|set| set.category == 13 && set.actions.iter().any(|a| a.r#type == 73));
        let branch = sets.next().ok_or(invalid)?;
        let [cast, stamp] = branch.actions.as_slice() else {
            return Err(invalid);
        };
        let quest = branch.quest.as_deref().ok_or(invalid)?;
        if template == 0
            || sets.next().is_some()
            || branch.probability != 1.
            || !valid_cast(cast, &spell)
            || stamp.r#type != 81
            || stamp.delay != 0.
            || stamp.message.as_deref() != Some(quest)
            || !interval.is_finite()
            || interval <= 0.
            || interval > 86400.
        {
            return Err(invalid);
        }
        let mut ready = emotes.iter().filter(|set| {
            set.category == 5 && set.style == Some(0x8000_003d) && set.substyle == Some(0x4100_0003)
        });
        let pulse = ready.next().ok_or(invalid)?;
        if pulse.probability != 1.
            || ready.next().is_some()
            || !matches!(pulse.actions.as_slice(), [ask] if ask.r#type == 80 && ask.delay == 0. && ask.message.as_deref() == Some(quest))
        {
            return Err(invalid);
        }
        Ok(Self {
            template,
            spell,
            trigger: PassiveTrigger::Ready {
                quest: bace_quests::quest_key(quest).map_err(|_| invalid)?,
                heartbeat: (interval * 30.).ceil().max(1.) as u64,
            },
        })
    }
    pub fn spell_id(&self) -> u32 {
        self.spell.spell.spell.id
    }
}

impl Kernel {
    pub(super) fn prepare_passive_spell(
        &self,
        owner: EntityId,
        profile: &PreparedPassivePet,
    ) -> Result<Option<PassiveSpell>, PetError> {
        let Some(prepared) = &profile.owner_spell else {
            return Ok(None);
        };
        if prepared.template != profile.template {
            return Err(PetError::InvalidProfile);
        }
        let timer = match &prepared.trigger {
            PassiveTrigger::Ready { quest, .. } => {
                Some(self.npcs.pet_quest(quest).ok_or(PetError::InvalidProfile)?)
            }
            PassiveTrigger::Give { .. } => None,
        };
        Ok(Some(PassiveSpell {
            owner: self
                .characters
                .entered_binding(owner)
                .ok_or(PetError::MissingOwner)?,
            prepared: prepared.clone(),
            timer,
            stamp: None,
            due: 0,
        }))
    }

    pub(super) fn pulse_passive_spell(&mut self, id: EntityId) {
        let Some(active) = self.pets.active_passive.get_mut(&id) else {
            return;
        };
        let Some(spell) = active.owner_spell.as_mut() else {
            return;
        };
        if self.tick < spell.due {
            return;
        }
        let owner = active.owner;
        let prepared = &spell.prepared;
        let PassiveTrigger::Ready { heartbeat, .. } = prepared.trigger else {
            return;
        };
        spell.due = self.tick.saturating_add(heartbeat);
        let Ok(now) = u32::try_from(self.tick / 30) else {
            return;
        };
        if next_solve(spell.timer.as_ref(), spell.stamp.as_ref(), now, 1.)
            != Ok(QuestEligibility::Ready)
            || self.pets.provenance.get(&id) != Some(&owner)
            || self.characters.entered_binding(owner) != Some(spell.owner)
            || self.characters.reserved(owner)
            || self.world.actor_region_dormant(id)
            || self.world.is_in_portal_transit(owner)
            || self.world.is_in_portal_transit(id)
            || self.world.motion_busy(id)
            || self.world.body(id).is_ok_and(|b| b.has_locomotion_intent())
            || self
                .world
                .source_motion_state(id)
                .is_some_and(|m| m.style != 0x8000_003d || m.substate != 0x4100_0003)
            || !self.inventory.owned(owner, active.device)
            || self
                .inventory
                .item(active.device)
                .is_none_or(|item| !item.active_pet)
        {
            return;
        }
        let definition = &prepared.spell;
        let SpellEffect::Enchantment(spec) = &definition.spell.spell.effect else {
            return;
        };
        let Some(metadata) = definition.metadata else {
            return;
        };
        let entry = EnchantmentEntry {
            spell: prepared.spell_id(),
            caster: id.0,
            school: definition.spell.spell.school,
            spec: spec.clone(),
            start_time: 0.,
            is_set_spell: false,
            is_level8_aura: false,
            metadata,
        };
        match self
            .magic
            .apply_pet_enchantment(owner, entry, self.tick as f64 / 30.)
        {
            Ok(()) => {
                spell.stamp = Some(QuestProgress {
                    last_completed_seconds: now,
                    completions: spell.stamp.map_or(1, |s| s.completions.saturating_add(1)),
                });
            }
            // The magic owner advances after pets. If both five-second timers
            // fall on the same tick, let expiry run before the next attempt.
            Err(bace_gameplay_api::CastRejection::Busy) => spell.due = self.tick.saturating_add(1),
            Err(_) => {}
        }
    }
}
