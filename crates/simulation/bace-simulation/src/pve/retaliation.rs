//! GDLE `MonsterAIManager::HandleAggro` and `UpdateMeleeModeAttack`, pinned at
//! 353cbab52ef7da2b7063bc3e3f008461d8531693. Only accepted hostile outcomes can
//! wake the population owner. The exact attacker can be chased beyond visual
//! range for ten seconds, subject to the existing chase and home bounds.
use super::*;

pub(super) const NO_ATTACK: u32 = 1;
pub(super) const LOCK_ATTACKER: u32 = 32 | 64;
pub(super) const MONSTERS_ONLY: u32 = 128;
const AGGRO_TICKS: u64 = 10 * 30;

impl Population {
    pub(super) fn ingest_retaliation(&mut self, event: CombatEvent, world: &World, tick: u64) {
        self.ingest_provocation(event, world, tick, false);
    }
    pub(crate) fn ingest_provocation(
        &mut self,
        event: CombatEvent,
        world: &World,
        tick: u64,
        combat_pet: bool,
    ) {
        // The physical owner records an accepted evade as a zero-damage
        // outcome, matching GDLE CMonsterWeenie::OnEvadeAttack.
        let CombatEvent::Damage {
            attacker: Some(attacker),
            target,
            target_incarnation,
            amount,
            current,
            maximum,
            death_blow,
            killed: false,
            ..
        } = event
        else {
            return;
        };
        let Some(npc) = self.npcs.get_mut(&target) else {
            return;
        };
        if !npc.combat_ai
            || world.is_in_portal_transit(attacker)
            || world.combatant(target).is_none_or(|state| {
                state.health() == 0 || state.incarnation() != target_incarnation
            })
            || world
                .combatant(attacker)
                .is_none_or(|state| !(state.profile().player || combat_pet) || state.health() == 0)
        {
            return;
        }
        // Preserve an existing fight. Idle and returning monsters adopt the
        // provoker and interrupt their next scheduled scan.
        if npc.tolerance & (NO_ATTACK | MONSTERS_ONLY) == 0
            && (npc.target.is_none() || npc.returning_since.is_some())
        {
            let cue = if npc.awake {
                MonsterEmoteCue::NewEnemy
            } else {
                MonsterEmoteCue::Wake
            };
            npc.target = Some(attacker);
            npc.awake = true;
            npc.returning_since = None;
            npc.provoked_until = Some(tick.saturating_add(AGGRO_TICKS));
            npc.next_think = tick;
            self.monster_emotes.record(world, target, attacker, cue);
        }
        // ACE Player_Combat and SpellProjectile invoke OnDamage on positive
        // survived damage. An accepted evade may wake the monster without a
        // wound emote, and the critical cue needs the accepted impact flag.
        if amount != 0 && current != 0 && current <= maximum {
            self.monster_emotes.record(
                world,
                target,
                attacker,
                MonsterEmoteCue::Wounded {
                    health: current as f32 / maximum as f32,
                    critical: death_blow.is_some_and(|blow| blow.critical),
                },
            );
        }
    }
}

#[cfg(test)]
mod tests;
