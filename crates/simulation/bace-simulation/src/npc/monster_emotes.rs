//! Explicit server identity for autonomous invocations of the native NPC VM.
use super::*;

const OPERATION_PREFIX: u64 = 0x454d_0000_0000_0000;
const SEQUENCE_MASK: u64 = 0x0000_ffff_ffff_ffff;

#[derive(Default)]
pub(super) struct MonsterEmoteIds {
    pub(super) epoch: u32,
    sequence: u64,
}

impl Npcs {
    pub(crate) fn monster_emote_invocation(
        &mut self,
        actor: EntityId,
        target: EntityId,
        trigger: NativeTrigger,
    ) -> Result<Option<NativeInvocation>, NativeError> {
        self.autonomous_invocation(actor, Some(target), trigger)
    }

    pub(crate) fn autonomous_invocation(
        &mut self,
        actor: EntityId,
        target: Option<EntityId>,
        trigger: NativeTrigger,
    ) -> Result<Option<NativeInvocation>, NativeError> {
        let Some(source) = self.sources.get(&actor) else {
            return Ok(None);
        };
        if !source.manager.has_category(trigger.category) || self.monster_emote_ids.epoch == 0 {
            return Ok(None);
        }
        // Local script signals can advance one source's operation ID within
        // this range. Avoid reusing an ID still active or retained by that VM.
        let current = source
            .invocations
            .keys()
            .copied()
            .chain(std::iter::once(source.active_operation))
            .filter(|id| id & !SEQUENCE_MASK == OPERATION_PREFIX)
            .map(|id| id & SEQUENCE_MASK)
            .max()
            .unwrap_or(0);
        let next = self.monster_emote_ids.sequence.max(current) + 1;
        if next > SEQUENCE_MASK {
            return Err(NativeError::Capacity);
        }
        self.monster_emote_ids.sequence = next;
        let operation = OPERATION_PREFIX | next;
        let mut event = [0; 16];
        event[..8].copy_from_slice(&operation.to_le_bytes());
        event[8..12].copy_from_slice(&self.monster_emote_ids.epoch.to_le_bytes());
        event[12..].copy_from_slice(&actor.0.to_le_bytes());
        Ok(Some(NativeInvocation {
            actor,
            target,
            trigger,
            event,
            operation,
            check_range: false,
        }))
    }

    /// Portal Use and the success callback must not overlap another invocation
    /// on the same source, including unfinished durable player effects.
    pub(crate) fn portal_categories(&self, actor: EntityId) -> Option<(bool, bool)> {
        let Some(source) = self.sources.get(&actor) else {
            return Some((false, false));
        };
        if !source.recovery_ready
            || source.manager.busy()
            || source.manager.has_detached()
            || self.reserved(actor)
        {
            return None;
        }
        Some((
            source.manager.has_category(7),
            source.manager.has_category(4),
        ))
    }
}
