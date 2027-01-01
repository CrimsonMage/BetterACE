//! Per-incarnation NPC activation state. Talk belongs to the invoking player,
//! even when the activated object also supplies a delayed Use chain.
use super::*;
use bace_gameplay_api::NpcTextKind;

impl Npcs {
    pub(crate) fn activation_category(
        &self,
        actor: EntityId,
        flags: i32,
        tick: u64,
    ) -> Result<Option<u32>, NpcFailure> {
        let Some(source) = self.sources.get(&actor) else {
            return Ok(None);
        };
        if !source.recovery_ready
            || source.journal_hold.is_some()
            || source.admission_hold.is_some()
            || source.manager.busy()
            || self.handins.values().any(|h| h.0.request.source == actor)
        {
            return Err(NpcFailure::DurabilityPending);
        }
        if tick < source.activation_ready_at {
            return Err(NpcFailure::Conflict);
        }
        Ok(if flags & 0x800 != 0 && source.manager.has_category(8) {
            Some(8)
        } else if flags & 2 != 0 && source.manager.has_category(7) {
            Some(7)
        } else {
            None
        })
    }

    pub(crate) fn preview_activation_talk(
        &self,
        text: &str,
        context: NpcContext,
    ) -> Result<NpcNotification, NpcFailure> {
        if text.is_empty() || text.len() > 4096 || text.contains('\0') {
            return Err(NpcFailure::InvalidInput);
        }
        if self.notifications.len() >= self.capacity {
            return Err(NpcFailure::Capacity);
        }
        Ok(NpcNotification {
            context,
            audience: None,
            operation: NpcOperation::Text {
                kind: NpcTextKind::Direct,
                text: text.to_owned(),
                extent: 1.,
            },
        })
    }

    pub(crate) fn finish_activation(
        &mut self,
        target: EntityId,
        ready_at: u64,
        talk: Option<NpcNotification>,
    ) {
        if let Some(source) = self.sources.get_mut(&target) {
            source.activation_ready_at = ready_at;
        }
        if let Some(talk) = talk {
            self.notifications.push_back(talk);
        }
    }
}
