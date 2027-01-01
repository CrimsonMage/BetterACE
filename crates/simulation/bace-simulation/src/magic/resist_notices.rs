//! GDLE resistance text freezes accepted names and exact private recipients at
//! the effect decision, before later renames, retirement or session replacement.
use super::*;
use bace_types::ObjectGuid;

/// An accepted direct creature resistance. It records body lifetimes when
/// the roll and mana charge are finalized, independently of packet output.
pub(crate) struct DirectSpellResistance {
    pub(crate) caster: (EntityId, ObjectGuid),
    pub(crate) defender: (EntityId, ObjectGuid),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MagicResistNotice {
    pub source: Option<bace_gameplay_api::CharacterBinding>,
    pub target: Option<bace_gameplay_api::CharacterBinding>,
    pub source_name: Arc<str>,
    pub target_name: Arc<str>,
}
pub(super) fn capture(
    world: &World,
    source: EntityId,
    target: EntityId,
    observers: Option<(&crate::characters::Characters, u64)>,
) -> Result<Arc<MagicResistNotice>, CastRejection> {
    let name = |actor| match world
        .properties(actor)
        .and_then(|p| p.get(bace_entity::PropertyFamily::String, 1))
    {
        Some(bace_entity::PropertyValue::String(value)) if value.len() <= 1024 => {
            Ok(Arc::from(value.as_str()))
        }
        None => Ok(Arc::from("Unknown")),
        _ => Err(CastRejection::InvalidState),
    };
    Ok(Arc::new(MagicResistNotice {
        source: observers.and_then(|(characters, _)| characters.entered_binding(source)),
        target: observers.and_then(|(characters, _)| characters.entered_binding(target)),
        source_name: name(source)?,
        target_name: name(target)?,
    }))
}
impl Magic {
    pub(super) fn record_direct_spell_resist(
        &mut self,
        world: &World,
        origin: CastOrigin,
        defender: EntityId,
    ) {
        // ACE WorldObject_Magic.TryResistSpell calls the target creature's
        // OnResistSpell when the direct caster is itself a creature.
        if !matches!(
            origin,
            CastOrigin::Player(_) | CastOrigin::Monster { .. } | CastOrigin::Emote { .. }
        ) {
            return;
        }
        let caster = origin.actor();
        let Some((source, target)) = world.combatant(caster).zip(world.combatant(defender)) else {
            return;
        };
        if target.profile().player {
            return;
        }
        if self.direct_spell_resists.len() >= self.capacity {
            self.direct_spell_resist_overflow = self.direct_spell_resist_overflow.saturating_add(1);
            return;
        }
        self.direct_spell_resists.push_back(DirectSpellResistance {
            caster: (caster, source.body_guid()),
            defender: (defender, target.body_guid()),
        });
    }

    pub(crate) fn take_direct_spell_resist(&mut self) -> Option<DirectSpellResistance> {
        self.direct_spell_resists.pop_front()
    }

    pub(crate) fn take_direct_spell_resist_overflow(&mut self) -> usize {
        std::mem::take(&mut self.direct_spell_resist_overflow)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn target_rejected(
        &mut self,
        actor: EntityId,
        target: EntityId,
        spell: u32,
        reason: CastRejection,
        world: &World,
        observers: Option<(&crate::characters::Characters, u64)>,
    ) {
        let (reason, notice) = if reason == CastRejection::Resisted {
            match capture(world, actor, target, observers) {
                Ok(notice) => (reason, Some(notice)),
                Err(error) => (error, None),
            }
        } else {
            (reason, None)
        };
        self.events.push_back(MagicEvent::TargetRejected {
            actor,
            target,
            spell,
            reason,
            notice,
        });
    }
}
