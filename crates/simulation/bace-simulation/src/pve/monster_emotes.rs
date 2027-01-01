//! Accepted monster awareness, damage and resistance feed native ACE emotes.
use super::*;
use bace_emotes::NativeTrigger;
use bace_types::ObjectGuid;

#[derive(Clone, Copy)]
pub(crate) enum MonsterEmoteCue {
    Wake,
    NewEnemy,
    Homesick,
    Wounded { health: f32, critical: bool },
    ResistSpell,
}

impl MonsterEmoteCue {
    pub(crate) fn triggers(self) -> [Option<NativeTrigger>; 2] {
        let trigger = |category, health_fraction| {
            Some(NativeTrigger {
                category,
                health_fraction,
                ..Default::default()
            })
        };
        // Pinned ACE Monster_Awareness::WakeUp runs Scream before NewEnemy.
        // Player_Combat sends WoundedTaunt before the optional ReceiveCritical.
        match self {
            Self::Wake => [trigger(18, None), trigger(17, None)],
            Self::Homesick => [trigger(19, None), None],
            Self::NewEnemy => [trigger(17, None), None],
            Self::Wounded { health, critical } => [
                trigger(15, Some(health)),
                if critical { trigger(20, None) } else { None },
            ],
            Self::ResistSpell => [trigger(21, None), None],
        }
    }
}

pub(crate) struct MonsterEmoteSignal {
    pub(crate) source: EntityId,
    pub(crate) target: EntityId,
    pub(crate) cue: MonsterEmoteCue,
    source_body: ObjectGuid,
    target_body: ObjectGuid,
}

impl MonsterEmoteSignal {
    pub(crate) fn resist_spell(
        (defender, defender_body): (EntityId, ObjectGuid),
        (caster, caster_body): (EntityId, ObjectGuid),
    ) -> Self {
        Self {
            source: defender,
            target: caster,
            cue: MonsterEmoteCue::ResistSpell,
            source_body: defender_body,
            target_body: caster_body,
        }
    }

    pub(crate) fn still_live(&self, world: &World) -> bool {
        [
            (self.source, self.source_body),
            (self.target, self.target_body),
        ]
        .into_iter()
        .all(|(actor, body)| {
            !world.is_in_portal_transit(actor)
                && world.combatant(actor).is_some_and(|combatant| {
                    combatant.body_guid() == body && combatant.health() > 0
                })
        })
    }
}

pub(super) struct MonsterEmoteSignals {
    queue: VecDeque<MonsterEmoteSignal>,
    capacity: usize,
    overflow: usize,
}

impl MonsterEmoteSignals {
    pub(super) fn room(&self) -> bool {
        self.queue.len() < self.capacity
    }

    pub(super) fn new(capacity: usize) -> Self {
        Self {
            queue: VecDeque::new(),
            capacity,
            overflow: 0,
        }
    }

    pub(super) fn record(
        &mut self,
        world: &World,
        source: EntityId,
        target: EntityId,
        cue: MonsterEmoteCue,
    ) {
        let Some((source_state, target_state)) =
            world.combatant(source).zip(world.combatant(target))
        else {
            return;
        };
        if self.queue.len() == self.capacity {
            self.overflow = self.overflow.saturating_add(1);
            return;
        }
        self.queue.push_back(MonsterEmoteSignal {
            source,
            target,
            cue,
            source_body: source_state.body_guid(),
            target_body: target_state.body_guid(),
        });
    }
}

impl Population {
    pub(crate) fn take_monster_emote(&mut self) -> Option<MonsterEmoteSignal> {
        self.monster_emotes.queue.pop_front()
    }

    pub(crate) fn take_monster_emote_overflow(&mut self) -> usize {
        std::mem::take(&mut self.monster_emotes.overflow)
    }
}
