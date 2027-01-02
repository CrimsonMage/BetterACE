//! Reconcile the timing of a recent manual stop. Never steer towards a
//! reported position. Only an earlier or later tick of the same drive can win.
use super::*;
use crate::{GeometryError, GeometryMove, GeometryRegion, GeometryStep};
use bace_motion::{MotionDrive, RootCursor};
use std::collections::VecDeque;

const IDLE_TICKS: u16 = 3 * 30;
// Keep idle reconciliation below the smaller retail constraint distance.
// Indexed CPhysicsObj.cpp:361–403. Existing gross-error handling is separate.
const MAX_ERROR_SQUARED: f32 = 5. * 5.;
const MIN_ERROR_SQUARED: f32 = 0.5 * 0.5;
// One retail position report interval (CommandInterpreter.cpp:1302–1327).
const HISTORY: usize = 30;

struct Drive {
    cursor: RootCursor,
    motion: MotionDrive,
    heading: f32,
    style: u32,
    ticks: usize,
}

/// One bounded history per recently moving player. A new press retires
/// the previous stop. Repeated position messages cannot replenish history.
#[derive(Default)]
pub struct IdleStop {
    trail: VecDeque<Vec3>,
    drive: Option<Drive>,
    report: Option<Vec3>,
    quiet: u16,
    settled: Option<Vec3>,
    replay: Option<Replay>,
}
pub(super) struct StopStep {
    delta: Vec3,
    first_sweep: Option<Vec3>,
    start: Vec3,
    epoch: u16,
}
struct Replay {
    start: Vec3,
    offset: Vec3,
    steps: u16,
    index: u16,
}

fn valid_drift(error: Vec3) -> bool {
    (MIN_ERROR_SQUARED..MAX_ERROR_SQUARED).contains(&error.length_squared()) && error.z.abs() < 0.5
}

impl Replay {
    fn stage(&mut self, body: &mut Body) -> bool {
        let sample = |i| self.start + self.offset * (f32::from(i) / f32::from(self.steps));
        let pos = body.accepted.position;
        // A clipped sweep, knockback or any other displacement ends the replay.
        if (sample(self.index) - pos).length_squared() > 0.000001 {
            return false;
        }
        self.index += 1;
        let next = sample(self.index) - pos;
        body.idle_step = Some(StopStep {
            delta: Vec3::new(next.x, next.y, 0.),
            first_sweep: (self.index == 1 && self.steps > 1).then_some(self.offset),
            start: pos,
            epoch: body.accepted.epoch,
        });
        true
    }
}

impl IdleStop {
    pub fn observe(&mut self, report: Vec3) {
        if report.is_finite() {
            self.report = Some(report);
        }
    }

    pub fn replaying(&self) -> bool {
        self.replay.is_some()
    }

    /// Called once before the normal world sweep. False retires all evidence.
    pub fn advance(&mut self, body: &mut Body, busy: bool) -> bool {
        let state = body.accepted;
        let pos = state.position;
        if !state.grounded
            || body.jump_pending()
            || body.server_move.is_some()
            || body.server_turn.is_some()
            || body.manual_turning()
            || body.resting()
            || body.geometry_shape.is_none()
            || body.momentum != Vec3::ZERO
        {
            return false;
        }
        if let Some(replay) = &mut self.replay {
            if busy || !body.idle_on_ground() || replay.steps == replay.index {
                return false;
            }
            // A fresh matching report can retire a replay, never retarget it.
            if let Some(report) = self.report.take()
                && (!valid_drift(report - pos)
                    || (report - (replay.start + replay.offset)).length_squared()
                        >= MIN_ERROR_SQUARED)
            {
                return false;
            }
            return replay.stage(body);
        }
        if body.has_manual_translation() {
            if self.settled.is_some() || !body.locomotion_autonomous() {
                return false;
            }
            let Some((style, motion)) = body.locomotion_projection() else {
                return false;
            };
            if self.trail.len() == HISTORY {
                self.trail.pop_front();
            }
            self.trail.push_back(pos);
            // Count only steps from an actual drive, excluding the stop link.
            // A release can still contribute earlier candidate positions.
            if motion.forward_motion != 0x4100_0003 || motion.side_rate != 0. {
                self.drive = Some(Drive {
                    cursor: body.root_cursor,
                    motion,
                    heading: state.heading,
                    style,
                    ticks: self.trail.len(),
                });
            }
            return true;
        }
        if busy || !body.idle_on_ground() {
            // A gesture may still be releasing the slide. Do not resume a
            // previously running idle timer across a new action.
            return self.settled.is_none() && !self.trail.is_empty();
        }
        if *self.settled.get_or_insert(pos) != pos {
            return false;
        }
        self.quiet += 1;
        if self.quiet < IDLE_TICKS {
            return true;
        }
        let Some(report) = self.report.take() else {
            return false;
        };
        let error = report - pos;
        if !valid_drift(error) {
            return false;
        }
        let Some((offset, steps)) = self.choose_stop(body, error) else {
            return false;
        };
        let replay = self.replay.insert(Replay {
            start: pos,
            offset,
            steps,
            index: 0,
        });
        replay.stage(body)
    }

    fn choose_stop(&self, body: &Body, error: Vec3) -> Option<(Vec3, u16)> {
        // A stop is a discrete sample of an approved path. Neither the
        // direction, speed nor length of a step comes from the observation.
        let mut best = None;
        let mut residual = MIN_ERROR_SQUARED;
        let mut consider = |offset: Vec3, ticks: usize| {
            let delta = Vec3::new(offset.x, offset.y, 0.);
            let distance = (error - delta).length_squared();
            if distance < residual
                && (0.0..MAX_ERROR_SQUARED).contains(&delta.length_squared())
                && delta != Vec3::ZERO
            {
                best = Some((delta, ticks as u16));
                residual = distance;
            }
        };
        let here = body.accepted.position;
        for (i, point) in self.trail.iter().rev().enumerate() {
            consider(*point - here, i + 1);
        }
        // For a shortfall, sample the approved animation past the stop.
        // Never extrapolate farther in time than the actual manual press.
        if let Some(last) = &self.drive
            && let Some(profile) = &body.animated
            && last.style == profile.profile.style
            && last.motion.turn_rate == 0.
        {
            let mut cursor = last.cursor;
            let mut offset = Vec3::ZERO;
            let (s, c) = last.heading.sin_cos();
            let mut furthest = 0.;
            for point in &self.trail {
                furthest = f32::max(furthest, (*point - here).length_squared());
            }
            for i in 0..=last.ticks {
                let Ok(root) = profile.advance(&mut cursor, STEP_SECONDS, last.motion) else {
                    break;
                };
                // The last active tick was already swept.
                if i == 0 {
                    continue;
                }
                let v = root.translation;
                offset = offset + Vec3::new(v.x * c - v.y * s, v.x * s + v.y * c, 0.);
                if offset.length_squared() > furthest {
                    break;
                }
                consider(offset, i);
            }
        }
        best
    }
}

impl Body {
    pub(super) fn idle_on_ground(&self) -> bool {
        self.accepted.grounded
            && self.accepted.velocity == Vec3::ZERO
            && self.momentum == Vec3::ZERO
            && !self.jump_pending()
            && self.motion_root.is_none()
            && self.server_move.is_none()
            && self.server_turn.is_none()
            && !self.has_locomotion_intent()
            && !self.resting()
            && !self.pending_landing
    }

    pub(super) fn sweep_with_stop(
        &self,
        region: &GeometryRegion,
        step: GeometryStep<'_>,
        dynamics: DynamicColliders<'_>,
        idle_step: Option<StopStep>,
    ) -> Result<(GeometryMove, Option<f32>), GeometryError> {
        // A correction is an authored displacement, never a launch velocity.
        // Retain normal idle physics if a wall, actor, ledge or new cell
        // prevents the complete grounded step.
        let sweep = |delta: Vec3| {
            let (next, landing) = region
                .move_body_with_landing(
                    GeometryStep {
                        velocity: delta * (1. / STEP_SECONDS),
                        ..step
                    },
                    dynamics,
                    self.support_normal,
                )
                .ok()?;
            (landing.is_none()
                && next.grounded
                && next.cell == step.cell
                && next.contacted_object.is_none()
                && (next.position - (step.position + delta)).length_squared() < 0.000001)
                .then_some(next)
        };
        if let Some(stop) = idle_step
            && step.velocity == Vec3::ZERO
            && stop.start == step.position && stop.epoch == self.accepted.epoch
            // Reject an obstructed route before moving even the first step.
            // Then repeat the short sweep each tick against current obstacles.
            && stop.first_sweep.is_none_or(|path| sweep(path).is_some())
            && let Some(mut next) = sweep(stop.delta)
        {
            next.velocity = Vec3::ZERO;
            return Ok((next, None));
        }
        region.move_body_with_landing(step, dynamics, self.support_normal)
    }
}
