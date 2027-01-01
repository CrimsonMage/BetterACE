//! ACE 47edade3 Healer.HandleActionUseOnTarget and Player_Move.CreateMoveToChain.
//! Keep the original patient session through the approach, motion and receipt.
use super::*;
use bace_gameplay_api::CharacterBinding;

impl Kernel {
    pub(super) fn validate_patient(
        &self,
        actor: EntityId,
        target: EntityId,
        patient: Option<CharacterBinding>,
        profile: &PreparedHealingKit,
    ) -> Result<(), E> {
        let Some(patient) = patient else {
            return if target == actor {
                Ok(())
            } else {
                Err(E::UnsupportedTarget)
            };
        };
        if profile.consumable.is_some()
            || actor == target
            || patient.actor != target
            || self.characters.entered_binding(target) != Some(patient)
            || self.world.is_in_portal_transit(target)
            || self.world.combatant(target).is_none_or(|c| c.health() == 0)
        {
            return Err(E::UnsupportedTarget);
        }
        if self.world.is_in_portal_transit(actor)
            || self.world.combatant(actor).is_none_or(|c| c.health() == 0)
            || self.characters.reserved(target)
            || self.inventory.reserved(target)
            || self.world.has_reserved_vitals(target)
            || self.player_death_pending(actor)
            || self.player_death_pending(target)
        {
            return Err(E::Busy);
        }
        let status = |id| {
            self.player_death_state(id)
                .map(|s| s.pk_status)
                .or_else(|| self.world.combatant(id)?.death_pk_status())
                .ok_or(E::UnsupportedTarget)
        };
        let target_pk = status(target)?;
        if target_pk != 2 && target_pk != status(actor)? {
            return Err(E::DifferentPk);
        }
        let source_cell = self.world.actor_state(actor).map_err(|_| E::Ownership)?.0;
        let dest_cell = self
            .world
            .actor_state(target)
            .map_err(|_| E::UnsupportedTarget)?
            .0;
        if source_cell != dest_cell
            && !self
                .world
                .cells_share_visibility(source_cell, dest_cell)
                .unwrap_or(false)
        {
            return Err(E::UnsupportedTarget);
        }
        Ok(())
    }

    // Player_Move.CreateMoveToChain subtracts 0.2 m in magic mode
    // so the crouch animation does not carry the healer out of reach.
    pub(super) fn healing_approach_radius(
        &self,
        actor: EntityId,
        target: EntityId,
    ) -> Result<Option<f32>, E> {
        let radius = if self.world.combatant(actor).ok_or(E::Ownership)?.mode() == 8 {
            0.4
        } else {
            0.6
        };
        let near = super::super::world_use::within_use_radius(&self.world, actor, target, radius)
            .map_err(|_| E::UnsupportedTarget)?;
        Ok((!near).then_some(radius))
    }

    pub(super) fn advance_healing_approach(&mut self, actor: EntityId) -> bool {
        let Some((mut movement, motion)) = self
            .healing_kits
            .animations
            .get_mut(&actor)
            .and_then(|a| a.approach.take())
        else {
            return false;
        };
        let mut a = self
            .healing_kits
            .animations
            .remove(&actor)
            .expect("approach owner");
        let approach = self
            .validate_patient(actor, a.target, a.patient, &a.profile)
            .and_then(|_| self.healing_approach_radius(actor, a.target));
        if let Ok(Some(radius)) = approach
            && self.tick.saturating_sub(movement.started_tick) < 450
            && movement
                .advance(&mut self.world, actor, a.target, radius)
                .is_ok()
        {
            a.approach = Some((movement, motion));
            self.healing_kits.animations.insert(actor, a);
            return true;
        }
        movement.stop(&mut self.world, actor);
        let result = (|| {
            if approach?.is_some() {
                return Err(E::MotionDisrupted);
            }
            let (cell, state) = self.world.actor_state(actor).map_err(|_| E::Ownership)?;
            if !state.grounded() {
                return Err(E::Airborne);
            }
            if self.characters.reserved(actor)
                || self.magic.busy(actor)
                || self.combat.active(actor)
            {
                return Err(E::Busy);
            }
            let kit = self.inventory.item(a.item).ok_or(E::Ownership)?;
            if !self.inventory.owned(actor, a.item) || kit.revision != a.item_revision {
                return Err(E::Stale);
            }
            let vital = self
                .world
                .vital(a.target, a.profile.vital.ok_or(E::Content)?)
                .map_err(|_| E::Content)?;
            if vital.current >= vital.maximum {
                return Err(E::FullVital);
            }
            a.missing_vital = Some(vital.maximum - vital.current);
            a.start_cell = cell;
            a.start_position = state.position();
            let style = motion.source_transition().ok_or(E::Content)?.before.style;
            let command = motion.motion;
            self.world
                .begin_motion(actor, a.token, motion)
                .map_err(|_| E::Busy)?;
            Ok(D::MotionStarted {
                actor,
                style,
                command,
            })
        })();
        let outcome = HealingKitOutcome {
            correlation: a.correlation,
            context: Some(a.context),
            result,
        };
        if outcome.result.is_ok() {
            self.healing_kits.animations.insert(actor, a);
        }
        self.healing_kits.outcomes.push_back(outcome);
        true
    }
}

#[cfg(test)]
mod tests;
