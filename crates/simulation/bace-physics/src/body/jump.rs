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
}
