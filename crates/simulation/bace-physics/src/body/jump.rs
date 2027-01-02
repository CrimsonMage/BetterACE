//! Approved jump state lives on the body until its next successful sweep.
use super::*;

impl Body {
    /// Call only after the character owner preflights its stamina debit. A raw
    /// movement intent cannot authorize a geometry-body jump.
    pub fn validate_jump_command(
        &self,
        epoch: u16,
        sequence: u32,
        height: f32,
    ) -> Result<(), PhysicsError> {
        if epoch != self.accepted.epoch {
            return Err(PhysicsError::StaleEpoch);
        }
        if self.last_sequence.is_some_and(|old| {
            let advance = sequence.wrapping_sub(old);
            advance == 0 || advance >= 0x80000000
        }) {
            return Err(PhysicsError::StaleSequence);
        }
        if self.geometry_shape.is_none()
            || !self.accepted.grounded
            || self.authorized_jump.is_some()
            || !height.is_finite()
            || !(0.0..=100.0).contains(&height)
        {
            return Err(PhysicsError::InvalidState);
        }
        Ok(())
    }
    pub fn authorize_jump_command(
        &mut self,
        epoch: u16,
        sequence: u32,
        height: f32,
    ) -> Result<(), PhysicsError> {
        self.authorize_jump_command_with_run_rate(
            epoch,
            sequence,
            height,
            self.locomotion_run_rate.unwrap_or(1.0),
        )
    }

    /// Cap the interpreted drive against the character's current run rate.
    /// Freeze the launch now, before any further motion or facing command.
    pub fn authorize_jump_command_with_run_rate(
        &mut self,
        epoch: u16,
        sequence: u32,
        height: f32,
        run_rate: f32,
    ) -> Result<(), PhysicsError> {
        self.validate_jump_command(epoch, sequence, height)?;
        self.prepare_jump(height, run_rate)?;
        self.pending_landing = height > 0.
            && self.locomotion_style == Some(0x8000_0049)
            && self
                .locomotion
                .is_some_and(|d| d.forward_motion == 0x4100_0003)
            && !self.has_locomotion_intent()
            && self.motion_root.is_none()
            && self.server_move.is_none()
            && self.server_turn.is_none()
            && self.authorized_jump.is_some_and(|v| v.x == 0. && v.y == 0.);
        self.last_sequence = Some(sequence);
        if let Some(control) = self.server_move() {
            self.finish_server_move(control);
        }
        if let Some(control) = self.server_turn() {
            self.finish_server_turn(control);
        }
        Ok(())
    }
    pub fn authorize_jump(&mut self, height: f32) -> Result<(), PhysicsError> {
        self.prepare_jump(height, self.locomotion_run_rate.unwrap_or(1.0))
    }

    fn prepare_jump(&mut self, height: f32, run_rate: f32) -> Result<(), PhysicsError> {
        if self.geometry_shape.is_none()
            || !self.accepted.grounded
            || self.authorized_jump.is_some()
            || !height.is_finite()
            || !(0.0..=100.0).contains(&height)
        {
            return Err(PhysicsError::InvalidState);
        }
        if !(0.0..=20.0).contains(&run_rate) {
            return Err(PhysicsError::InvalidState);
        }
        let mut launch = self.locomotion.map_or(Vec3::ZERO, |drive| {
            drive.jump_planar_velocity(run_rate, self.accepted.heading)
        });
        launch.z = (2.0 * GRAVITY * height).sqrt();
        self.cancel_manual_link();
        self.leave_rest();
        self.authorized_jump = Some(launch);
        Ok(())
    }

    /// Equipment replacement retains the previous stance until the next
    /// style change. Never carry an old landing across the equipment receipt.
    pub fn cancel_landing_link(&mut self) {
        self.pending_landing = false;
        if self.root_cursor.in_landing_link() {
            self.root_cursor = Default::default();
        }
    }

    /// Only a successful sweep can turn an authorized jump into a landing.
    /// An initial settle, ordinary fall or immediate blocked takeoff has no link.
    pub(super) fn commit_ground_link(&mut self, grounded: bool) {
        if grounded {
            if std::mem::take(&mut self.pending_landing)
                && !self.accepted.grounded
                && let Some(cursor) = self.animated.as_ref().and_then(|m| m.landing_cursor())
            {
                self.root_cursor = cursor;
            }
        } else if self.root_cursor.in_manual_link() {
            self.root_cursor = Default::default();
        }
    }
}
