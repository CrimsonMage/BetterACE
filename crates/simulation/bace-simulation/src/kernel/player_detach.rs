//! Transfer only an exact saved aggregate and its complete owned item closure.
use super::*;
impl Kernel {
    pub fn take_player_detach_outcome(&mut self) -> Option<crate::PlayerDetachOutcome> {
        self.player_detach_outcomes.pop_front()
    }
    pub fn restore_player_detach_outcome(
        &mut self,
        outcome: crate::PlayerDetachOutcome,
    ) -> Result<(), Box<crate::PlayerDetachOutcome>> {
        if self.player_detach_outcomes.len()
            >= self.outcome_capacity.min(crate::PLAYER_ADMISSION_BATCH)
        {
            return Err(Box::new(outcome));
        }
        self.player_detach_outcomes.push_front(outcome);
        Ok(())
    }
    pub fn has_player_detach_work(&self) -> bool {
        !self.player_detach_outcomes.is_empty()
            || self
                .commands
                .iter()
                .any(|c| matches!(c, Command::DetachPlayer(_)))
    }
    pub(super) fn handle_player_detach(&mut self, request: crate::PlayerDetachRequest) {
        let mut reason = "request validation";
        let result = self.detach_player_checked(&request, &mut reason);
        let pending_reason =
            matches!(&result, Err(CharacterRegistrationError::DurabilityPending)).then_some(reason);
        self.player_detach_outcomes
            .push_back(crate::PlayerDetachOutcome {
                correlation: request.correlation,
                binding: request.binding,
                result,
                pending_reason,
            });
    }
    pub fn detach_player(
        &mut self,
        request: &crate::PlayerDetachRequest,
    ) -> Result<crate::DetachedPlayer, CharacterRegistrationError> {
        let mut reason = "request validation";
        self.detach_player_checked(request, &mut reason)
    }
    fn detach_player_checked(
        &mut self,
        request: &crate::PlayerDetachRequest,
        reason: &mut &'static str,
    ) -> Result<crate::DetachedPlayer, CharacterRegistrationError> {
        use CharacterRegistrationError as E;
        if request.correlation == 0 || request.expected_items.len() > 1023 {
            return Err(E::Capacity);
        }
        if self.pk_timer_active(request.binding.actor) {
            *reason = "player killer timer";
            return Err(E::DurabilityPending);
        }
        if !self.leave_chess(request.binding) {
            *reason = "chess settlement";
            return Err(E::DurabilityPending);
        }
        // Synchronize registry timers, age and accepted physics before comparing
        // the durable receipt fences. A late mutation requires another save.
        let actor = request.binding.actor;
        let snapshot = self
            .read_player_snapshot(request.binding)
            .inspect_err(|_| {
                *reason = self
                    .detach_state_blocker(actor)
                    .unwrap_or("player snapshot");
            })?;
        if if request.capture_final {
            snapshot.character().progression().revision() < request.expected_revision
        } else {
            snapshot.character().progression().revision() != request.expected_revision
        } {
            *reason = "character revision fence";
            return Err(E::DurabilityPending);
        }
        let mut expected = request.expected_items.clone();
        expected.sort_unstable();
        if expected.windows(2).any(|p| p[0].0 == p[1].0) {
            return Err(E::OwnershipMismatch);
        }
        let actual: Vec<_> = snapshot
            .items()
            .iter()
            .map(|i| (i.id, i.revision))
            .collect();
        if if request.capture_final {
            expected.len() != actual.len()
                || expected
                    .iter()
                    .zip(&actual)
                    .any(|(e, a)| e.0 != a.0 || e.1 > a.1)
        } else {
            expected != actual
        } {
            *reason = "item revision fence";
            return Err(E::DurabilityPending);
        }
        // An accepted logout starts the same durable device release as pet
        // expiry. Keep player ownership until that exact inventory receipt
        // retires the live pet; repeated detach requests reuse its operation.
        *reason = "pet release";
        if self
            .request_pet_stow(request.binding.actor)
            .map_err(|_| E::DurabilityPending)?
            .is_some()
        {
            return Err(E::DurabilityPending);
        }
        *reason = "inventory ownership transfer";
        self.inventory
            .preflight_player_detach(request.binding.actor)
            .map_err(|_| E::DurabilityPending)?;
        if request.capture_final
            && self.combat.active(request.binding.actor)
            && self
                .world
                .combatant(request.binding.actor)
                .is_some_and(|state| state.health() != 0)
        {
            // A disconnected actor cannot send CancelAttack. Stop its automatic
            // repeats through the ordinary physical owner after validating the
            // final detach. Accepted procs and pending missile commits retain
            // their existing busy fence and finish before the next retry.
            *reason = "physical attack cancellation";
            self.combat
                .cancel_player_attack(&mut self.world, request.binding.actor)
                .map_err(|_| E::DurabilityPending)?;
        }
        // take_player_state preflights every remaining domain and performs no
        // fallible mutation after that preflight, on this same owner turn.
        let state = self.take_player_state(request.binding).inspect_err(|_| {
            *reason = self
                .detach_state_blocker(actor)
                .unwrap_or("player ownership transfer");
        })?;
        // Quest writes were committed with the player aggregate before the
        // simulation adopted them. The next session restores that baseline.
        self.npcs.remove_player_quests(request.binding.actor);
        self.player_deaths
            .consent_grants
            .remove(&request.binding.actor);
        let (items, containers) = self.inventory.detach_player(request.binding.actor);
        self.pets.owners.remove(&request.binding.actor);
        self.combat.retire_actor(request.binding.actor);
        if let Some(approach) = self.npc_player_uses.remove(&request.binding.actor) {
            self.finish_player_npc_approach(&approach);
        }
        if let Some(approach) = self
            .recalls
            .binding_approaches
            .remove(&request.binding.actor)
        {
            approach
                .movement
                .stop(&mut self.world, request.binding.actor);
        }
        let actor = self
            .world
            .remove(request.binding.actor)
            .expect("accepted snapshot and unreserved world owner");
        Ok(crate::DetachedPlayer {
            snapshot: std::sync::Arc::new(snapshot),
            state,
            actor,
            items,
            containers,
        })
    }
    fn detach_state_blocker(&self, actor: EntityId) -> Option<&'static str> {
        [
            self.npcs
                .pending_participant(actor)
                .then_some("NPC workflow"),
            self.portals.reserved(actor).then_some("portal operation"),
            self.inventory
                .reserved(actor)
                .then_some("inventory operation"),
            self.characters.reservation_kind(actor),
            self.world
                .has_reserved_vitals(actor)
                .then_some("vital operation"),
            self.world.motion_busy(actor).then_some("motion playback"),
            self.magic.busy(actor).then_some("spell operation"),
        ]
        .into_iter()
        .flatten()
        .next()
        .or_else(|| {
            use bace_motion::{MotionDomain as Domain, MotionExecutionEvent as Event};
            let motion = self.world.pending_actor_motion_event(actor)?;
            Some(match (motion.token.domain, motion.event) {
                (Domain::Inventory, Event::Completed) => "inventory motion completion",
                (Domain::Inventory, Event::Cancelled) => "inventory motion cancellation",
                (Domain::Inventory, _) => "inventory motion hook",
                (Domain::Physical, _) => "physical motion event",
                (Domain::Casting, _) => "casting motion event",
                (Domain::Crafting, _) => "crafting motion event",
                (Domain::Interaction, _) => "interaction motion event",
                (Domain::Recall, _) => "recall motion event",
                (Domain::Death, _) => "death motion event",
            })
        })
    }
}
