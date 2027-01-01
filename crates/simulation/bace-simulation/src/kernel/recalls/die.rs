//! ACE 47edade3 Player_Death.HandleActionDie / HandleSuicide. These are
//! simulation ticks. The normal death owner handles all durable consequences.
use super::*;
use crate::recalls::PendingDie;
const INTERVAL: u64 = 3 * 30;
const LINES: [&str; 5] = [
    "I feel faint...",
    "My sight is growing dim...",
    "My life is flashing before my eyes...",
    "I see a light...",
    "Oh cruel, cruel world!",
];

impl Kernel {
    pub(super) fn start_die(&mut self, context: ActionContext) {
        let actor = context.actor;
        if self
            .characters
            .authorize(context, self.world.body(actor).is_ok())
            .is_err()
            || self.recalls.dying.contains_key(&actor)
        {
            return;
        }
        let state = self.player_deaths.states.get(&actor);
        let epoch = self.world.actor_state(actor).ok().map(|(_, m)| m.epoch());
        if self.world.combatant(actor).is_none_or(|c| c.health() == 0)
            || self.player_death_pending(actor)
            || self.world.is_in_portal_transit(actor)
            || self.portals.reserved(actor)
            || self.recall_busy(actor)
            || state.is_none()
            || epoch.is_none()
            || self.player_deaths.random.is_none()
            || self.recalls.dying.len() >= self.recalls.capacity
        {
            self.recalls.events.push_back(RecallEvent::DeathCountdown {
                context,
                speech: None,
            });
            return;
        }
        self.recalls.dying.insert(
            actor,
            PendingDie {
                context,
                deaths: state.expect("checked metadata").num_deaths,
                epoch: epoch.expect("checked position"),
                due: self.tick.saturating_add(INTERVAL),
                next: 1,
                applied: false,
            },
        );
        self.recalls.events.push_back(RecallEvent::DeathCountdown {
            context,
            speech: Some(LINES[0]),
        });
    }
    pub(super) fn step_die(&mut self) {
        if self.recalls.dying.is_empty() {
            return;
        }
        self.recalls.scratch.clear();
        self.recalls
            .scratch
            .extend(self.recalls.dying.keys().copied());
        for i in 0..self.recalls.scratch.len() {
            let actor = self.recalls.scratch[i];
            let mut timer = self.recalls.dying[&actor];
            let context = timer.context;
            let binding = CharacterBinding {
                actor,
                session: context.session,
                account: context.account,
            };
            if !self.characters.binding_matches(binding)
                || self
                    .player_deaths
                    .states
                    .get(&actor)
                    .is_none_or(|s| s.num_deaths != timer.deaths)
                || self.player_death_pending(actor)
            {
                self.recalls.dying.remove(&actor);
                continue;
            }
            if timer.applied {
                self.finish_die(actor);
                continue;
            }
            let health = self.world.combatant(actor).map_or(0, |c| c.health());
            if health == 0
                || self.world.is_in_portal_transit(actor)
                || self
                    .world
                    .actor_state(actor)
                    .ok()
                    .is_none_or(|(_, m)| m.epoch() != timer.epoch)
            {
                self.recalls.dying.remove(&actor);
                continue;
            }
            if self.tick < timer.due {
                continue;
            }
            if let Some(&speech) = LINES.get(timer.next) {
                if self.recalls.events.len() >= self.recalls.capacity {
                    continue;
                }
                self.recalls.events.push_back(RecallEvent::DeathCountdown {
                    context,
                    speech: Some(speech),
                });
                timer.next += 1;
                timer.due = self.tick.saturating_add(INTERVAL);
                self.recalls.dying.insert(actor, timer);
                continue;
            }
            if self.characters.reserved(actor)
                || self.inventory.reserved(actor)
                || self.housing.reserved(actor)
                || self.npcs.reserved(actor)
                || self.portals.reserved(actor)
                || self.combat.physical_proc_pending(actor)
                || self.player_deaths.pending.len() >= self.player_deaths.capacity
                || self.player_deaths.events.len() >= self.player_deaths.capacity
            {
                continue;
            }
            // Preserve previous top damage ownership. The self blow is attributed
            // separately from the damage ledger as in Player_Death.HandleSuicide.
            if matches!(self.world.damage_unattributed(actor,health),Ok(applied) if applied==health)
            {
                timer.applied = true;
                self.recalls.dying.insert(actor, timer);
                self.finish_die(actor);
            }
        }
    }
    fn finish_die(&mut self, actor: EntityId) {
        if self.begin_player_death(actor, Some(actor)).is_ok() {
            self.recalls.dying.remove(&actor);
        }
    }
}
