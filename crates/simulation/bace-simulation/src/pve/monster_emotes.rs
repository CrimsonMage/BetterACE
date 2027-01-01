//! Accepted monster awareness, damage and resistance feed native ACE emotes.
use super::*;
use bace_emotes::NativeTrigger;
use bace_types::ObjectGuid;

#[derive(Clone, Copy)]
pub(crate) enum MonsterEmoteCue {
    Wake,
    NewEnemy,
    Homesick,
    Attack,
    KillPlayer,
    Death,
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
            Self::Attack => [trigger(14, None), None],
            Self::KillPlayer => [trigger(16, None), None],
            Self::Death => [trigger(3, None), None],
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
    pub(crate) target: Option<(EntityId, ObjectGuid)>,
    pub(crate) cue: MonsterEmoteCue,
    source_body: ObjectGuid,
}

impl MonsterEmoteSignal {
    pub(crate) fn resist_spell(
        (defender, defender_body): (EntityId, ObjectGuid),
        (caster, caster_body): (EntityId, ObjectGuid),
    ) -> Self {
        Self {
            source: defender,
            target: Some((caster, caster_body)),
            cue: MonsterEmoteCue::ResistSpell,
            source_body: defender_body,
        }
    }

    pub(crate) fn still_live(&self, world: &World) -> bool {
        // A death cue can only refer to the dead source. KillTaunt is the
        // inverse. In particular neither can follow a respawn or a new body.
        let matches = |actor, body, dead| {
            !world.is_in_portal_transit(actor)
                && world.combatant(actor).is_some_and(|combatant| {
                    combatant.body_guid() == body && (combatant.health() == 0) == dead
                })
        };
        matches(
            self.source,
            self.source_body,
            matches!(self.cue, MonsterEmoteCue::Death),
        ) && self.target.is_none_or(|(actor, body)| {
            matches(actor, body, matches!(self.cue, MonsterEmoteCue::KillPlayer))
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
        self.push(MonsterEmoteSignal {
            source,
            target: Some((target, target_state.body_guid())),
            cue,
            source_body: source_state.body_guid(),
        });
    }

    fn push(&mut self, signal: MonsterEmoteSignal) {
        if self.queue.len() == self.capacity {
            self.overflow = self.overflow.saturating_add(1);
            return;
        }
        self.queue.push_back(signal);
    }
}

impl Population {
    pub(crate) fn record_attack(&mut self, world: &World, actor: EntityId, target: EntityId) {
        self.monster_emotes
            .record(world, actor, target, MonsterEmoteCue::Attack);
    }

    pub(crate) fn record_kill_player(&mut self, world: &World, actor: EntityId, target: EntityId) {
        if self.npcs.contains_key(&actor) {
            self.monster_emotes
                .record(world, actor, target, MonsterEmoteCue::KillPlayer);
        }
    }

    pub(crate) fn record_monster_death(
        &mut self,
        world: &World,
        victim: EntityId,
        incarnation: u64,
        last: Option<EntityId>,
    ) {
        let Some(body) = world.combatant(victim) else {
            return;
        };
        if !self.npcs.contains_key(&victim)
            || body.incarnation() != incarnation
            || body.health() != 0
        {
            return;
        }
        let target = last.filter(|id| *id != victim).and_then(|id| {
            world
                .combatant(id)
                .filter(|c| c.health() > 0)
                .map(|c| (id, c.body_guid()))
        });
        self.monster_emotes.push(MonsterEmoteSignal {
            source: victim,
            source_body: body.body_guid(),
            cue: MonsterEmoteCue::Death,
            target,
        });
    }

    pub(crate) fn take_monster_emote(&mut self) -> Option<MonsterEmoteSignal> {
        self.monster_emotes.queue.pop_front()
    }

    pub(crate) fn take_monster_emote_overflow(&mut self) -> usize {
        std::mem::take(&mut self.monster_emotes.overflow)
    }
}
