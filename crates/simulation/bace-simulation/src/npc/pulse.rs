//! ACE 47edade3 WorldObject_Tick.InitializeHeartbeats, WorldObject.GetCurrentMotionState
//! and EmoteManager.HeartBeat / OnGeneration. Use simulation ticks and one timer per
//! interested source. No separate actor scan, wall clock or catch-up burst.
use super::*;
use bace_entity::{PropertyFamily, PropertyValue};

#[derive(Default)]
pub(super) struct Pulse {
    pub(super) generation: bool,
    heartbeat: bool,
    due: Option<u64>,
}

impl Pulse {
    pub(super) fn new(manager: &NativeEmoteManager) -> Self {
        Self {
            heartbeat: manager.has_category(5),
            ..Default::default()
        }
    }
}

impl Npcs {
    // Only a fresh generator world root can arm this. Rollback removes the source.
    // Recovery of a previous checkpoint cancels this flag before releasing the hold.
    pub(crate) fn queue_generation(&mut self, actor: EntityId) {
        if let Some(source) = self.sources.get_mut(&actor) {
            source.pulse.generation = source.manager.has_category(9);
        }
    }

    pub(super) fn next_pulse(
        &mut self,
        actor: EntityId,
        tick: u64,
        world: &World,
        population: &crate::pve::Population,
    ) -> Result<Option<NativeInvocation>, NativeError> {
        let Some(source) = self.sources.get_mut(&actor) else {
            return Ok(None);
        };
        let pulse = &mut source.pulse;
        if (!pulse.generation && !pulse.heartbeat)
            || !source.recovery_ready
            || source.admission_hold.is_some()
            || source.journal_hold.is_some()
            || self.monster_emote_ids.epoch == 0
            || self.root.is_none()
        {
            return Ok(None);
        }
        if pulse.heartbeat && pulse.due.is_none() {
            // Spread initial checks over five seconds, independent of gameplay RNG.
            let phase = actor.0.wrapping_mul(0x9e37_79b9) % 150;
            pulse.due = tick.checked_add(u64::from(phase));
        }
        if !pulse.generation && pulse.due.is_none_or(|due| due > tick) {
            return Ok(None);
        }
        if world.body(actor).is_err()
            || world.actor_region_dormant(actor)
            || world.is_in_portal_transit(actor)
            || world
                .combatant(actor)
                .is_some_and(|c| c.profile().player || c.health() == 0)
        {
            return Ok(None);
        }
        let trigger = if pulse.generation {
            if source.manager.busy() || source.manager.has_detached() {
                return Ok(None);
            }
            pulse.generation = false;
            NativeTrigger {
                category: 9,
                ..Default::default()
            }
        } else {
            let interval = match world
                .properties(actor)
                .and_then(|p| p.get(PropertyFamily::Float, 1))
            {
                Some(PropertyValue::Float(value)) => *value,
                _ => 5.,
            };
            if !interval.is_finite() || interval <= 0. {
                pulse.heartbeat = false;
                return Ok(None);
            }
            pulse.due = tick.checked_add((interval * 30.).ceil().max(1.) as u64);
            if source.manager.busy()
                || source.manager.has_detached()
                || population.awake_or_returning(actor)
            {
                return Ok(None);
            }
            let motion = world.source_motion_state(actor);
            NativeTrigger {
                category: 5,
                style: Some(motion.map_or(0x8000_0000, |m| m.style)),
                motion: Some(motion.map_or(0x4100_0003, |m| m.substate)),
                ..Default::default()
            }
        };
        self.autonomous_invocation(actor, None, trigger)
    }
}
