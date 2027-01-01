//! Deliver same-tick monster cues through the existing native NPC owner.
use super::*;
use crate::npc::NativeInvocation;
use crate::pve::monster_emotes::MonsterEmoteSignal;
use bace_emotes::NativeError;

impl Kernel {
    pub(in crate::kernel) fn deliver_monster_emotes(&mut self, rejected: &mut Vec<String>) {
        let overflow = self
            .population
            .take_monster_emote_overflow()
            .saturating_add(self.magic.take_direct_spell_resist_overflow());
        if overflow != 0 {
            rejected.push(format!(
                "skipped {overflow} transient monster emotes after their queue reached capacity"
            ));
        }
        while let Some(signal) = self
            .magic
            .take_direct_spell_resist()
            .map(|resist| MonsterEmoteSignal::resist_spell(resist.defender, resist.caster))
            .or_else(|| self.population.take_monster_emote())
        {
            if !signal.still_live(&self.world) {
                continue;
            }
            for trigger in signal.cue.triggers().into_iter().flatten() {
                let result = self
                    .npcs
                    .autonomous_invocation(signal.source, signal.target.map(|(id, _)| id), trigger)
                    .and_then(|invocation| {
                        let Some(NativeInvocation {
                            actor,
                            target,
                            trigger,
                            event,
                            operation,
                            check_range,
                        }) = invocation
                        else {
                            return Ok(false);
                        };
                        self.start_npc_emote(actor, target, trigger, event, operation, check_range)
                    });
                // ACE ExecuteEmoteSet declines a non-nested invocation while
                // busy. A later successful category cannot overtake an already
                // accepted chain, and a missed chance leaves the next eligible.
                match result {
                    Ok(true) | Err(NativeError::Busy) => break,
                    Ok(false) => {}
                    Err(error) => {
                        rejected.push(format!("monster {} emote: {error:?}", signal.source.0));
                        break;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
