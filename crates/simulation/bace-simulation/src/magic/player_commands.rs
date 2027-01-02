//! Self-service casting commands. Timing comes exclusively from the simulation.
use super::*;

pub(super) struct Timing {
    started: f64,
    pub(super) gesture: Option<(f64, f64)>,
}

impl Timing {
    pub(super) fn new(started: f64) -> Self {
        Self {
            started,
            gesture: None,
        }
    }
}

impl Magic {
    pub(crate) fn set_cast_meter(&mut self, actor: EntityId, requested: Option<bool>) -> bool {
        let enabled = requested.unwrap_or_else(|| !self.metered.contains(&actor));
        if enabled {
            self.metered.insert(actor);
        } else {
            self.metered.remove(&actor);
        }
        enabled
    }

    // ACE Player_Magic.DoCastSpell_Inner measures the last gesture, not a
    // complete windup or the wall time spent waiting for a durability receipt.
    pub(super) fn report_cast_efficiency(&mut self, attempt: &mut Attempt, now: f64) -> bool {
        let CastOrigin::Player(context) = attempt.origin else {
            return true;
        };
        let Some((start, duration)) = attempt.timing.gesture else {
            return true;
        };
        if !self.metered.contains(&context.actor) || duration <= 0. || !duration.is_finite() {
            attempt.timing.gesture = None;
            return true;
        }
        if self.events.len() >= self.capacity {
            return false;
        }
        let percent = (1.0 - (now - start) as f32 / duration as f32) * 100.;
        attempt.timing.gesture = None;
        if percent.is_finite() {
            self.events
                .push_back(MagicEvent::CastEfficiency { context, percent });
        }
        self.can_accept()
    }

    pub(crate) fn cast_diagnostics(&self, actor: EntityId, now: f64, world: &World) -> Vec<String> {
        let attempt = self.attempts.get(&actor);
        let moving = world
            .body(actor)
            .is_ok_and(|b| b.accepted().velocity() != Vec3::ZERO);
        let animating = world.source_motion_token(actor).is_some();
        let detail = match attempt {
            Some(a) => format!(
                "IsCasting: True\nCast: {}\nStage: {:?}\nElapsed: {:.3}s\nIsTurning: {}\nCastGesture: {:08X}",
                a.cast,
                a.driver.stage(),
                now - a.timing.started,
                a.turn_control.is_some(),
                a.motion.as_ref().map_or(0, |m| m.motion)
            ),
            None => "IsCasting: False".into(),
        };
        vec![
            detail,
            format!(
                "IsMovingOrAnimating: {}",
                if moving || animating { "True" } else { "False" }
            ),
        ]
    }

    /// The cancellation belongs to the original player request. No other
    /// caster, committed payment or pending effect may be cancelled here.
    pub(crate) fn fix_cast(
        &mut self,
        context: ActionContext,
        world: &mut World,
        now: f64,
    ) -> Result<bool, CastRejection> {
        let actor = context.actor;
        let Some(a) = self.attempts.get(&actor) else {
            return Ok(false);
        };
        if !matches!(a.origin, CastOrigin::Player(owner) if owner.session == context.session && owner.account == context.account)
            || now - a.timing.started <= 5.0
            || a.component_request_sent
            || a.portal_request_sent
            || a.resources.is_some()
            || a.driver.stage() == bace_magic::CastStage::Release
            || self.mode_change_reserved(actor)
        {
            return Ok(false);
        }
        if !self.can_accept() {
            return Err(CastRejection::Capacity);
        }
        let mut attempt = self.attempts.remove(&actor).expect("checked active caster");
        if let Err(error) = self.retain_recovery(&attempt, None, now) {
            self.attempts.insert(actor, attempt);
            return Err(error);
        }
        attempt.driver.cancel();
        attempt.terminal = Some(super::termination::TerminalCast::cancelled(attempt.cast));
        self.flush_terminal(&mut attempt, world);
        if attempt.terminal.is_some() {
            self.attempts.insert(actor, attempt);
        }
        Ok(true)
    }
}
