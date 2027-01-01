//! ACE 47edade3 ConfirmationManager.EnqueueSend permits one Yes_No per
//! player. Sending it does not hold the NPC's script or a player save open.
use super::*;
use bace_gameplay_api::{CharacterBinding, social::SocialEvent};

pub(crate) struct Prompt {
    pub binding: CharacterBinding,
    pub source: EntityId,
    pub incarnation: u64,
    pub key: String,
    pub token: u32,
    pub deadline: u64,
    text: Option<String>,
}

#[derive(Default)]
pub(crate) struct Prompts {
    by_actor: BTreeMap<EntityId, Prompt>,
    // Tokens increase in issue order. All requests have the same lifetime.
    order: BTreeMap<u32, EntityId>,
    unsent: std::collections::BTreeSet<u32>,
    next: u32,
}
impl Npcs {
    pub(crate) fn question_source_busy(&self, source: EntityId) -> bool {
        self.sources
            .get(&source)
            .is_some_and(|s| !s.recovery_ready || s.manager.busy() || self.reserved(source))
    }
}
impl Prompts {
    pub(crate) fn get(&self, actor: EntityId) -> Option<&Prompt> {
        self.by_actor.get(&actor)
    }
    pub(crate) fn remove(&mut self, actor: EntityId) -> Option<Prompt> {
        let prompt = self.by_actor.remove(&actor)?;
        self.order.remove(&prompt.token);
        self.unsent.remove(&prompt.token);
        Some(prompt)
    }
    pub(crate) fn next_event(&mut self, tick: u64) -> Option<SocialEvent> {
        if let Some((&token, &actor)) = self.order.first_key_value()
            && self.by_actor[&actor].deadline <= tick
        {
            let prompt = self.remove(actor)?;
            // An unsent prompt needs no dismissal.
            if prompt.text.is_none() {
                return Some(SocialEvent::NpcQuestion {
                    binding: prompt.binding,
                    token,
                    text: None,
                });
            }
            return None;
        }
        let token = self.unsent.pop_first()?;
        let prompt = self.by_actor.get_mut(self.order.get(&token)?)?;
        Some(SocialEvent::NpcQuestion {
            binding: prompt.binding,
            token,
            text: prompt.text.take(),
        })
    }
}
impl Prompt {
    pub(crate) fn sent(&self) -> bool {
        self.text.is_none()
    }
}
impl host::Host<'_> {
    pub(super) fn ask(
        &mut self,
        c: NpcContext,
        key: String,
        text: String,
    ) -> Result<NpcCompletion, NpcFailure> {
        let actor = c.target.ok_or(NpcFailure::MissingActor)?;
        let binding = self
            .characters
            .entered_binding(actor)
            .ok_or(NpcFailure::MissingActor)?;
        let incarnation = self
            .world
            .combatant(c.source)
            .ok_or(NpcFailure::MissingActor)?
            .incarnation();
        let prompts = &mut self.state.prompts;
        if prompts.get(actor).is_some() {
            return Ok(NpcCompletion::Branch { category: 23 });
        }
        if prompts.by_actor.len() >= self.state.capacity {
            return Err(NpcFailure::Capacity);
        }
        let token = prompts.next.checked_add(1).ok_or(NpcFailure::Capacity)?;
        prompts.next = token;
        prompts.by_actor.insert(
            actor,
            Prompt {
                binding,
                source: c.source,
                incarnation,
                key,
                token,
                deadline: self.tick.saturating_add(30 * 30),
                text: Some(text),
            },
        );
        prompts.order.insert(token, actor);
        prompts.unsent.insert(token);
        Ok(NpcCompletion::Applied { post_delay: 0. })
    }
}
