//! Authenticated axes and stationary forward substates share a single drive,
//! cursor, and input sequence. An interruption never restores a previous walk.
use super::*;

impl Body {
    /// Includes an accepted jump before the next physics step consumes it.
    pub fn jump_pending(&self) -> bool {
        self.authorized_jump.is_some() || self.jump_pending
    }

    pub fn has_locomotion_intent(&self) -> bool {
        self.root_cursor.in_manual_link()
            || self.intent.velocity(self.capabilities).length_squared() > 0.0
            || self
                .locomotion_controls
                .is_some_and(|c| c.forward != 0.0 || c.sidestep != 0.0 || c.turn != 0.0)
            || self.manual_turning()
    }

    /// Excludes server action roots, knockback and server-owned approaches.
    /// A released key can still have a physical Run→Ready link to finish.
    pub fn has_manual_translation(&self) -> bool {
        self.root_cursor.in_manual_link()
            || self.translates(self.intent)
            || self
                .locomotion_controls
                .is_some_and(|axes| axes.forward != 0. || axes.sidestep != 0.)
    }

    pub(super) fn reset_root_cursor(&mut self) {
        self.root_cursor = Default::default();
        self.pending_landing = false;
    }

    /// An approved action or charge takes ownership immediately. Do not
    /// resume a partly played launch or stop when the action completes.
    pub fn cancel_manual_link(&mut self) {
        self.pending_landing = false;
        if self.root_cursor.in_manual_link() {
            self.root_cursor = Default::default();
        }
    }

    pub fn translates(&self, intent: MotionIntent) -> bool {
        intent.velocity(self.capabilities).length_squared() > 0.0
    }

    pub fn resting(&self) -> bool {
        self.locomotion_controls
            .is_some_and(|axes| axes.rest.is_some())
    }
    pub fn leave_rest(&mut self) {
        if self.resting()
            && let Some(profile) = self.animated.clone()
        {
            self.adopt_animated_style(profile, true)
                .expect("admitted stationary controls");
        }
    }

    /// Server-owned stationary pose. Preserve the last authenticated
    /// movement sequence so the next genuine player input can interrupt it.
    pub fn set_stationary_rest(&mut self, rest: Option<u32>) -> Result<(), PhysicsError> {
        let profile = self.animated.as_ref().ok_or(PhysicsError::InvalidState)?;
        if !self.accepted.grounded
            || self.jump_pending()
            || self.has_locomotion_intent()
            || self.server_move.is_some()
            || self.server_turn.is_some()
            || self.motion_root.is_some()
            || rest.is_some_and(|command| !profile.rest.contains_key(&command))
        {
            return Err(PhysicsError::InvalidState);
        }
        let rate = self.locomotion_run_rate.ok_or(PhysicsError::InvalidState)?;
        let controls = bace_motion::LocomotionAxes {
            rest,
            ..Default::default()
        };
        let drive = profile.profile.interpret_axes(controls, rate)?;
        self.locomotion_controls = Some(controls);
        self.locomotion = Some(drive);
        self.locomotion_autonomous = false;
        self.reset_root_cursor();
        Ok(())
    }

    pub fn validate_animated_axes(
        &self,
        epoch: u16,
        sequence: u32,
        profile: &bace_motion::AnimatedLocomotion,
        controls: bace_motion::LocomotionAxes,
        run_rate: f32,
        manual_heading: Option<f32>,
    ) -> Result<bace_motion::MotionDrive, PhysicsError> {
        if let Some(rest) = controls.rest
            && (!profile.rest.contains_key(&rest)
                || !self.accepted.grounded
                || self.authorized_jump.is_some()
                || self.server_move.is_some()
                || self.server_turn.is_some())
        {
            return Err(PhysicsError::InvalidState);
        }
        if controls.rest.is_some() {
            // Every interrupt has an already validated, stationary Ready exit.
            profile
                .profile
                .interpret_axes(Default::default(), run_rate)?;
        }
        if manual_heading.is_some_and(|heading| !heading.is_finite()) {
            return Err(PhysicsError::InvalidState);
        }
        self.validate_movement_sequence(epoch, sequence)?;
        Ok(profile.profile.interpret_axes(controls, run_rate)?)
    }

    pub fn submit_animated_axes(
        &mut self,
        epoch: u16,
        sequence: u32,
        profile: std::sync::Arc<bace_motion::AnimatedLocomotion>,
        controls: bace_motion::LocomotionAxes,
        run_rate: f32,
        manual_heading: Option<f32>,
    ) -> Result<bace_motion::MotionDrive, PhysicsError> {
        let drive = self.validate_animated_axes(
            epoch,
            sequence,
            &profile,
            controls,
            run_rate,
            manual_heading,
        )?;
        // The initial avatar and selectable style can be separate Arcs of
        // the same stance. Select the edge, never reuse a foreign frame.
        let cursor = self
            .animated
            .as_ref()
            .zip(self.locomotion)
            .filter(|(old, _)| old.profile.style == profile.profile.style)
            .map(|(old, previous)| {
                let cursor = if std::sync::Arc::ptr_eq(old, &profile) {
                    self.root_cursor
                } else {
                    Default::default()
                };
                profile.manual_cursor(cursor, previous, drive)
            })
            .unwrap_or_default();
        // Only queue the verified full-key transitions. A fractional axis
        // must not stretch a released link over an unbounded duration.
        let full_key = |axes: bace_motion::LocomotionAxes| axes.forward == 0. || axes.forward == 1.;
        let allow_link = self.accepted.grounded
            && !self.jump_pending()
            && full_key(controls)
            && self.locomotion_controls.is_some_and(full_key)
            && self.motion_root.is_none()
            && self.server_move.is_none()
            && self.server_turn.is_none();
        // A repeated neutral state is not a new landing. Only the same
        // prepared stance can retain a jump that is still in flight.
        let retain_landing = self.pending_landing
            && self
                .animated
                .as_ref()
                .is_some_and(|old| std::sync::Arc::ptr_eq(old, &profile))
            && drive.forward_motion == 0x4100_0003
            && drive.side_rate == 0.
            && drive.turn_rate == 0.;
        self.submit_intent(epoch, sequence, MotionIntent::new(Vec3::ZERO, false)?)?;
        self.pending_landing = retain_landing;
        if let Some(heading) = manual_heading {
            self.adopt_client_heading(heading);
        }
        self.turn = 0.0;
        self.locomotion = Some(drive);
        self.locomotion_style = Some(profile.profile.style);
        self.locomotion_run_rate = Some(run_rate);
        self.locomotion_controls = Some(controls);
        self.animated = Some(profile);
        self.locomotion_autonomous = true;
        if allow_link || !cursor.in_manual_link() {
            self.root_cursor = cursor;
        }
        Ok(drive)
    }
}
