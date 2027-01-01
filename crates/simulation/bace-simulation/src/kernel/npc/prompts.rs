//! ACE 47edade3 Entity/Confirmation.cs Confirmation_YesNo. A reply selects
//! a fresh test branch on the original NPC. No client-provided quest or source.
use super::*;
use bace_gameplay_api::social::SocialError as E;
impl Kernel {
    pub(in crate::kernel) fn flush_npc_questions(&mut self) {
        for _ in 0..32 {
            if self.social.events.len() >= self.social.capacity {
                break;
            }
            let Some(event) = self.npcs.prompts.next_event(self.tick) else {
                break;
            };
            self.social.events.push_back(event);
        }
    }
    pub(in crate::kernel) fn npc_answer_waiting(&self, actor: EntityId, token: u32) -> bool {
        let Some(q) = self.npcs.prompts.get(actor) else {
            return false;
        };
        q.token == token
            && q.sent()
            && q.deadline > self.tick
            && self.characters.entered_binding(actor) == Some(q.binding)
            && (self.npcs.question_source_busy(q.source)
                || self.inventory.reserved(q.source)
                || self.portals.reserved(q.source)
                || self.housing.reserved(q.source))
    }
    pub(in crate::kernel) fn answer_npc_question(
        &mut self,
        actor: EntityId,
        token: u32,
        accepted: bool,
    ) -> Result<(), E> {
        let q = self.npcs.prompts.get(actor).ok_or(E::Stale)?;
        if q.token != token
            || !q.sent()
            || q.deadline <= self.tick
            || self.characters.entered_binding(actor) != Some(q.binding)
        {
            return Err(E::Stale);
        }
        let q = self.npcs.prompts.remove(actor).ok_or(E::Stale)?;
        let (source_cell, _) = self.world.actor_state(q.source).map_err(|_| E::Missing)?;
        let (player_cell, _) = self.world.actor_state(actor).map_err(|_| E::Missing)?;
        if !self.npcs.has_source(q.source)
            || self
                .world
                .combatant(q.source)
                .is_none_or(|c| c.incarnation() != q.incarnation || c.health() == 0)
            || self.world.is_in_portal_transit(actor)
            || (source_cell.0 >> 16 != player_cell.0 >> 16
                && self.world.cells_share_visibility(player_cell, source_cell) != Ok(true))
        {
            return Err(E::Stale);
        }
        let trigger = bace_emotes::NativeTrigger {
            category: if accepted { 22 } else { 23 },
            quest: Some(q.key),
            ..Default::default()
        };
        self.start_npc_branch(q.source, actor, trigger)
    }
    pub(in crate::kernel) fn start_npc_branch(
        &mut self,
        source: EntityId,
        actor: EntityId,
        trigger: bace_emotes::NativeTrigger,
    ) -> Result<(), E> {
        if let Some(invocation) = self
            .npcs
            .monster_emote_invocation(source, actor, trigger)
            .map_err(|_| E::Capacity)?
        {
            self.start_npc_emote(
                invocation.actor,
                invocation.target,
                invocation.trigger,
                invocation.event,
                invocation.operation,
                false,
            )
            .map_err(|e| match e {
                bace_emotes::NativeError::Busy => E::Busy,
                _ => E::Invalid,
            })?;
        }
        Ok(())
    }
}
