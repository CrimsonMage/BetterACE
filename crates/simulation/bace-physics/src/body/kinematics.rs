//! ACE 47edade3 Physics/PhysicsObj.cs:1832–1860,2120–2140 and Vitaeum
//! a8b6e6cf2 transition_kinematics.rs:63–126, sphere_path_kinematics.rs:34–44.
//! Keep physical velocity separate from the authored position offset. Sweep
//! their sum once. A rejected sweep cannot commit a velocity or spend momentum.
use super::{Body, GRAVITY, STEP_SECONDS};
use bace_geometry::Vec3;

const MAX_SPEED: f32 = 50.0;
const STOP_SPEED: f32 = 0.25;

pub(super) struct MotionFrame {
    pub(super) sweep: Vec3,
    retained: Vec3,
    airborne: bool,
}

impl Body {
    pub(super) fn integrate_motion(&self, requested: Vec3, jumping: bool) -> MotionFrame {
        let airborne = jumping || !self.accepted.grounded;
        let authored = if airborne { Vec3::ZERO } else { requested };
        let mut velocity = if !airborne {
            self.momentum
        } else if jumping || self.accepted.velocity == Vec3::ZERO {
            requested
        } else {
            // Once in flight the last accepted velocity wins over new controls.
            self.accepted.velocity
        };

        let speed_squared = velocity.length_squared();
        if speed_squared > MAX_SPEED * MAX_SPEED {
            velocity = velocity * (1.0 / speed_squared.sqrt()) * MAX_SPEED;
        }
        // The stop cutoff uses speed before friction. Authored translation
        // does not participate in energy loss, including when the player
        // presses or releases movement just after touchdown.
        if speed_squared - STOP_SPEED * STOP_SPEED < 0.0002 {
            velocity = Vec3::ZERO;
        } else if !airborne {
            let normal = self.support_normal.unwrap_or(Vec3::new(0., 0., 1.));
            let perpendicular = velocity.dot(normal);
            if perpendicular < STOP_SPEED {
                let tangent = velocity - normal * perpendicular;
                velocity = tangent * (1.0 - self.friction).powf(STEP_SECONDS);
            }
        }

        let mut sweep = authored + velocity;
        if airborne {
            // At zero initial speed the first quantum updates velocity
            // only. The geometry solver may still find support underfoot.
            if speed_squared > 0.0 {
                sweep.z -= GRAVITY * 0.5 * STEP_SECONDS;
            }
            velocity.z -= GRAVITY * STEP_SECONDS;
        }
        MotionFrame {
            sweep,
            retained: velocity,
            airborne,
        }
    }

    // Vitaeum a8b6e6cf2 live_movement/jump.rs:98–137. Walking over a
    // ledge uses interpreted motion, independent of this animation frame.
    fn leave_ground_velocity(&self, retained: Vec3, resolved: Vec3) -> Vec3 {
        if self.server_move.is_some() {
            return resolved;
        }
        if self.motion_root.is_none() {
            if let Some((drive, rate)) = self.locomotion.zip(self.locomotion_run_rate) {
                let launch = drive.jump_planar_velocity(rate, self.accepted.heading);
                if launch != Vec3::ZERO {
                    return launch;
                }
            } else if self.has_manual_translation() {
                return resolved;
            }
        }
        retained
    }
}

impl MotionFrame {
    pub(super) fn finish(self, body: &mut Body, resolved: Vec3, grounded: bool) -> Vec3 {
        if self.airborne {
            if grounded {
                // Contact has already removed the inward velocity. A body
                // placed directly on the floor has no preexisting momentum.
                body.momentum = if body.accepted.grounded || body.accepted.velocity != Vec3::ZERO {
                    resolved
                } else {
                    Vec3::ZERO
                };
                return resolved;
            }
            body.momentum = Vec3::ZERO;
            // Use the complete acceleration only along a free vertical path.
            // A collision at the ceiling has already arrested the ascent.
            return Vec3::new(
                resolved.x,
                resolved.y,
                if resolved.z == self.sweep.z {
                    self.retained.z
                } else {
                    resolved.z
                },
            );
        }
        if grounded {
            body.momentum = self.clip_to_sweep(self.retained, resolved);
            return resolved;
        }
        let leave = body.leave_ground_velocity(self.retained, resolved);
        body.momentum = Vec3::ZERO;
        self.clip_to_sweep(leave, resolved)
    }

    // Remove only inward momentum when a wall clipped the combined sweep.
    // Subtracting authored velocity after the collision could turn a blocked
    // walk into backwards momentum as soon as the movement key was released.
    fn clip_to_sweep(&self, velocity: Vec3, resolved: Vec3) -> Vec3 {
        let removed = self.sweep - resolved;
        let squared = removed.length_squared();
        let inward = velocity.dot(removed);
        if squared > 0.0 && inward > 0.0 {
            velocity - removed * (inward / squared)
        } else {
            velocity
        }
    }
}
