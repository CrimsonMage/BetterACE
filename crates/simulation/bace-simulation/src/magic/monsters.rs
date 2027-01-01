use super::*;
pub(super) fn restore_monster_mode(attempt: &Attempt, world: &mut World) {
    if let Some(mode) = attempt.previous_mode
        && let Some(state) = world.combatant_mut(attempt.origin.actor())
    {
        state.set_mode(mode);
    }
}
#[derive(Clone, Debug)]
pub(super) struct MonsterBook {
    ai: bace_ai::MonsterSpellcasting,
    sequence: u64,
    pending: Option<(u64, u32)>,
    unsupported: BTreeSet<u32>,
    motions: Vec<Arc<bace_motion::PreparedMotionChain>>,
}
impl Magic {
    pub(super) fn adopt_monster_book(
        &mut self,
        actor: EntityId,
        input: &crate::PreparedNpcCombatAssets,
    ) -> Result<(), CastRejection> {
        let Some(ai) = input
            .monster_spellbook()
            .map_err(|_| CastRejection::InvalidState)?
        else {
            self.monster_ai.remove(&actor);
            return Ok(());
        };
        self.replace_monster_book(
            actor,
            ai,
            input.monster_cast_motions.clone(),
            input.unsupported_monster_spells.keys().copied().collect(),
        );
        Ok(())
    }
    pub(super) fn replace_monster_book(
        &mut self,
        actor: EntityId,
        ai: bace_ai::MonsterSpellcasting,
        motions: Vec<Arc<bace_motion::PreparedMotionChain>>,
        unsupported: BTreeSet<u32>,
    ) {
        if let Some(book) = self.monster_ai.get_mut(&actor) {
            // Refreshing equipment does not grant an extra roll during cooldown.
            book.ai.refresh(ai);
            book.motions = motions;
            book.unsupported = unsupported;
        } else {
            self.monster_ai.insert(
                actor,
                MonsterBook {
                    ai,
                    sequence: 0,
                    pending: None,
                    unsupported,
                    motions,
                },
            );
        }
    }
    pub(crate) fn finish_monster_request(&mut self, actor: EntityId, event: u64) -> bool {
        if let Some(book) = self.monster_ai.get_mut(&actor)
            && book.pending.is_some_and(|(current, _)| current == event)
        {
            book.pending = None;
            return true;
        }
        false
    }
    pub(super) fn monster_program(
        &self,
        actor: EntityId,
        event: u64,
        spell: u32,
        world: &World,
    ) -> Result<Option<Arc<PreparedMagicSpell>>, CastRejection> {
        let Some(book) = self
            .monster_ai
            .get(&actor)
            .filter(|b| b.pending == Some((event, spell)) && !b.motions.is_empty())
        else {
            return Ok(None);
        };
        if book.unsupported.contains(&spell) {
            return Err(CastRejection::MissingAssets);
        }
        let current = world
            .source_motion_state(actor)
            .ok_or(CastRejection::MissingAssets)?;
        let chain = book
            .motions
            .iter()
            .find(|chain| {
                chain
                    .source_transition()
                    .is_some_and(|transition| transition.before == current)
            })
            .ok_or(CastRejection::MissingAssets)?;
        let effect = self
            .spells
            .get(&spell)
            .ok_or(CastRejection::MissingAssets)?;
        Ok(Some(Arc::new(PreparedMagicSpell {
            spell: effect.spell.clone(),
            gestures: vec![PreparedCastGesture {
                gesture: CastGesture {
                    motion: 0x400000d3,
                    minimum_seconds: 2.,
                },
                duration_seconds: 0.,
                motion_chain: Some(chain.clone()),
            }],
            components: Vec::new(),
            component_modifiers: Vec::new(),
            component_loss: 0.,
            fast_resistable_pk_spell: false,
        })))
    }

    pub(crate) fn register_monster_spellbook(
        &mut self,
        actor: EntityId,
        entries: Vec<bace_ai::MonsterSpell>,
        delay: f64,
    ) -> Result<(), CastRejection> {
        if self.busy(actor) {
            return Err(CastRejection::Busy);
        }
        if self.casters.get(&actor).is_none_or(|c| c.player) {
            return Err(CastRejection::InvalidState);
        }
        if entries.iter().any(|s| !self.spells.contains_key(&s.spell)) {
            return Err(CastRejection::MissingAssets);
        }
        let ai = bace_ai::MonsterSpellcasting::new(entries, delay)
            .map_err(|_| CastRejection::InvalidState)?;
        self.replace_monster_book(actor, ai, Vec::new(), BTreeSet::new());
        Ok(())
    }
    pub(crate) fn monster_cast_request(
        &mut self,
        actor: EntityId,
        now: f64,
    ) -> Result<Option<(u64, u32)>, CastRejection> {
        if self.busy(actor) || !self.can_accept() {
            return Ok(None);
        }
        let Some(book) = self.monster_ai.get_mut(&actor) else {
            return Ok(None);
        };
        let ai = &mut book.ai;
        if !ai.ready(now) {
            return Ok(None);
        }
        let (kind, _) = CastOrigin::Monster { actor, event: 1 }
            .server_event()
            .expect("monster server event");
        let sequence = book.sequence.max(
            self.server_sequences
                .get(&(actor, kind))
                .copied()
                .unwrap_or(0),
        );
        let next = sequence.checked_add(1).ok_or(CastRejection::InvalidState)?;
        let mut identity = [0; 16];
        identity[..4].copy_from_slice(&actor.0.to_le_bytes());
        identity[4..12].copy_from_slice(&next.to_le_bytes());
        identity[15] = 0x41;
        let mut stream = self
            .random
            .as_ref()
            .ok_or(CastRejection::MissingAssets)?
            .event_stream(identity, Domain::Magic)
            .and_then(|stream| stream.fork(b"execution_epoch", self.execution_epoch))
            .map_err(|_| CastRejection::InvalidState)?;
        let mut draws = [0.; 256];
        let draws = &mut draws[..ai.entries().len()];
        for draw in draws.iter_mut() {
            *draw = unit(&mut stream)?;
        }
        let selected = ai
            .select(now, draws)
            .map_err(|_| CastRejection::InvalidState)?;
        book.sequence = next;
        book.pending = selected.map(|spell| (next, spell));
        Ok(book.pending)
    }
}
