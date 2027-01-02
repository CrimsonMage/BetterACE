//! Bounded upright root-animation playback. Frame stepping follows pinned ACE
//! Sequence.update_internal/advance_to_next_animation; no clock or asset access.
use crate::{LocomotionProfile, MotionDrive, TimelineError};
use bace_geometry::Vec3;
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RootFrame {
    pub translation: Vec3,
    pub heading: f32,
}
impl RootFrame {
    pub(crate) fn combine(&mut self, other: Self) {
        self.translation = self.translation + rotate(other.translation, self.heading);
        self.heading += other.heading;
    }
    pub(crate) fn subtract(&mut self, other: Self) {
        self.translation = self.translation - rotate(other.translation, other.heading);
        self.heading -= other.heading;
    }
}
fn rotate(v: Vec3, angle: f32) -> Vec3 {
    let (s, c) = angle.sin_cos();
    Vec3::new(v.x * c - v.y * s, v.x * s + v.y * c, v.z)
}
#[derive(Clone, Debug)]
pub struct RootSegment {
    pub low: i32,
    pub high: i32,
    pub frame_count: u32,
    pub framerate: f32,
    pub frames: Vec<RootFrame>,
}
#[derive(Clone, Debug)]
pub struct RootCycle {
    segments: Vec<RootSegment>,
    // The optional landing and key transitions are alternative prefixes.
    // Each goes straight to the same repeating tail.
    manual_start: usize,
    cycle_start: usize,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct RootCursor {
    segment: usize,
    frame: f32,
    initialized: bool,
    negative: bool,
    sidestep: bool,
    entering: bool,
    landing: bool,
    release_rate: Option<f32>,
}
impl RootCursor {
    /// A start, stop or landing link still owns translation even after key-up.
    pub fn in_manual_link(&self) -> bool {
        self.entering
    }

    pub fn in_landing_link(&self) -> bool {
        self.landing
    }

    pub fn phase(&self) -> (usize, f32) {
        (self.segment, self.frame)
    }
}
impl RootCycle {
    pub fn prepare(mut segments: Vec<RootSegment>) -> Result<Self, TimelineError> {
        if segments.is_empty() || segments.len() > 255 {
            return Err(TimelineError::Capacity);
        }
        let mut count = 0usize;
        for segment in &mut segments {
            if segment.frame_count == 0
                || segment.frame_count > 65536
                || segment.low < 0
                || !segment.framerate.is_finite()
                || segment.framerate.abs() > 10000.0
            {
                return Err(TimelineError::InvalidRange);
            }
            if !segment.frames.is_empty() && segment.frames.len() != segment.frame_count as usize {
                return Err(TimelineError::InvalidRange);
            }
            if segment
                .frames
                .iter()
                .any(|f| !f.translation.is_finite() || !f.heading.is_finite())
            {
                return Err(TimelineError::InvalidRange);
            }
            count = count
                .checked_add(segment.frames.len())
                .ok_or(TimelineError::Capacity)?;
            if count > 65536 {
                return Err(TimelineError::Capacity);
            }
            segment.low = segment.low.min(segment.frame_count as i32 - 1);
            segment.high = if segment.high < 0 {
                segment.frame_count as i32 - 1
            } else {
                segment.high.min(segment.frame_count as i32 - 1)
            };
            segment.high = segment.high.max(segment.low);
        }
        Ok(Self {
            segments,
            manual_start: 0,
            cycle_start: 0,
        })
    }

    /// Install a one-shot transition before the usual repeating clips. Only
    /// a matching manual input edge selects it. All other users start directly
    /// in the original cycle, including server-owned movement.
    pub fn with_manual_entry(self, link: Self) -> Result<Self, TimelineError> {
        if self.cycle_start != 0 {
            return Err(TimelineError::InvalidRange);
        }
        self.prepend(link)
    }

    /// Install Falling→Ready after preparing the optional Run→Ready link.
    /// A normal Ready request must never select this entry.
    pub fn with_landing_entry(mut self, link: Self) -> Result<Self, TimelineError> {
        if self.manual_start != 0 {
            return Err(TimelineError::InvalidRange);
        }
        self.manual_start = link.segments.len();
        self.prepend(link)
    }

    fn prepend(mut self, mut link: Self) -> Result<Self, TimelineError> {
        if link.cycle_start != 0 || link.segments.iter().any(|s| s.framerate.abs() <= 0.0002) {
            return Err(TimelineError::InvalidRange);
        }
        if self.segments.len() + link.segments.len() > 255
            || self
                .segments
                .iter()
                .chain(&link.segments)
                .map(|s| s.frames.len())
                .sum::<usize>()
                > 65536
        {
            return Err(TimelineError::Capacity);
        }
        self.cycle_start += link.segments.len();
        link.segments.append(&mut self.segments);
        self.segments = link.segments;
        Ok(self)
    }

    fn repeating_horizontal_speed(&self) -> f32 {
        let segment = self.segments.last().expect("validated cyclic segment");
        let mut root = RootFrame::default();
        if segment.framerate >= 0.0 {
            for frame in segment.low..=segment.high {
                root.combine(position(segment, frame));
            }
        } else {
            for frame in (segment.low..=segment.high).rev() {
                root.subtract(position(segment, frame));
            }
        }
        let frames = (segment.high - segment.low + 1) as f32;
        root.translation.x.hypot(root.translation.y) * segment.framerate.abs() / frames
    }
    /// Atomic cursor advancement. Unlike a guessed average velocity, the actual
    /// authored position frame contributes only when the source frame advances.
    pub fn advance(
        &self,
        cursor: &mut RootCursor,
        seconds: f32,
        speed: f32,
        drive: MotionDrive,
    ) -> Result<RootFrame, TimelineError> {
        self.advance_sequence(cursor, seconds, speed, drive, None)
    }

    fn advance_sequence<'a>(
        &'a self,
        cursor: &mut RootCursor,
        seconds: f32,
        mut speed: f32,
        drive: MotionDrive,
        stop: Option<&'a RootCycle>,
    ) -> Result<RootFrame, TimelineError> {
        if !seconds.is_finite()
            || !(0.0..=0.1).contains(&seconds)
            || !speed.is_finite()
            || speed.abs() > 20.0
        {
            return Err(TimelineError::InvalidRate);
        }
        if cursor.initialized
            && (cursor.segment >= self.segments.len() || !cursor.frame.is_finite())
        {
            return Err(TimelineError::InvalidRange);
        }
        let mut active = self;
        let mut next = *cursor;
        let mut result = RootFrame::default();
        let mut remaining = seconds;
        let mut budget = 1024usize;
        if !next.initialized || next.negative != (speed < 0.0) {
            let entering =
                !next.initialized && next.entering && self.manual_start < self.cycle_start;
            let segment = if entering {
                self.manual_start
            } else {
                self.cycle_start
            };
            next = RootCursor {
                segment,
                frame: starting(&self.segments[segment], speed),
                initialized: true,
                negative: speed < 0.0,
                entering,
                ..RootCursor::default()
            };
        }
        loop {
            budget = budget.checked_sub(1).ok_or(TimelineError::Capacity)?;
            let segment = &active.segments[next.segment];
            let rate = segment.framerate * speed;
            let elapsed = rate * remaining;
            let mut last = next.frame.floor() as i32;
            next.frame += elapsed;
            let mut extra = 0.0;
            let mut done = false;
            if elapsed > 0.0 {
                if (segment.high as f32) < next.frame.floor() {
                    extra = ((next.frame - segment.high as f32 - 1.0).max(0.0)) / rate;
                    next.frame = segment.high as f32;
                    done = true;
                }
                while next.frame.floor() > last as f32 {
                    budget = budget.checked_sub(1).ok_or(TimelineError::Capacity)?;
                    result.combine(position(segment, last));
                    apply_physics(&mut result, drive, 1.0 / rate, remaining);
                    last += 1;
                }
            } else if elapsed < 0.0 {
                if (segment.low as f32) > next.frame.floor() {
                    extra = ((next.frame - segment.low as f32).min(0.0)) / rate;
                    next.frame = segment.low as f32;
                    done = true;
                }
                while next.frame.floor() < last as f32 {
                    budget = budget.checked_sub(1).ok_or(TimelineError::Capacity)?;
                    result.subtract(position(segment, last));
                    apply_physics(&mut result, drive, 1.0 / rate, remaining);
                    last -= 1;
                }
            } else {
                apply_physics(&mut result, drive, remaining, remaining);
            }
            if !done {
                break;
            }
            // Forward simulation time advances to the next cyclic segment even
            // for reverse-playing source animations (Sequence's source order).
            if rate < 0.0 {
                result.subtract(position(segment, next.frame as i32));
                apply_physics(&mut result, drive, 1.0 / rate, remaining);
            }
            // append_animation makes the last node FirstCyclic. Earlier nodes
            // are a one-time warmup, not a repeating multi-clip cycle.
            next.segment = (next.segment + 1).min(active.segments.len() - 1);
            if next.landing && next.segment == active.manual_start {
                next.landing = false;
                next.segment = active.cycle_start;
            }
            if next.entering && next.segment == active.cycle_start {
                // A short tap can release before Ready→Run finishes. Retail
                // keeps the in-flight link and replaces just the cyclic tail.
                if next.release_rate.take().is_some() {
                    active = stop.ok_or(TimelineError::InvalidRange)?;
                    speed = 1.;
                    next.segment = active.manual_start;
                }
                next.entering = next.segment < active.cycle_start;
            }
            let segment = &active.segments[next.segment];
            next.frame = starting(segment, speed);
            let rate = segment.framerate * speed;
            if rate > 0.0 {
                result.combine(position(segment, next.frame as i32));
                apply_physics(&mut result, drive, 1.0 / rate, remaining);
            }
            remaining = extra;
        }
        if !result.translation.is_finite() || !result.heading.is_finite() {
            return Err(TimelineError::InvalidRange);
        }
        *cursor = next;
        Ok(result)
    }
}
fn starting(segment: &RootSegment, speed: f32) -> f32 {
    if segment.framerate * speed >= 0.0 {
        segment.low as f32
    } else {
        segment.high as f32 + 1.0 - 0.0002
    }
}
fn position(segment: &RootSegment, frame: i32) -> RootFrame {
    segment
        .frames
        .get(frame as usize)
        .copied()
        .unwrap_or_default()
}
fn apply_physics(frame: &mut RootFrame, drive: MotionDrive, quantum: f32, sign: f32) {
    let quantum = if sign >= 0.0 {
        quantum.abs()
    } else {
        -quantum.abs()
    };
    frame.translation = frame.translation + drive.local_velocity * quantum;
    frame.heading += drive.angular_velocity * quantum;
}
#[derive(Clone, Debug)]
pub struct AnimatedLocomotion {
    pub profile: LocomotionProfile,
    pub ready: RootCycle,
    /// A Ready-only sidestep whose displacement comes from position frames.
    pub sidestep: Option<RootCycle>,
    /// Optional, stationary NonCombat cycles, keyed by retained forward command.
    pub rest: std::collections::BTreeMap<u32, RootCycle>,
    pub walk: RootCycle,
    pub run: RootCycle,
}
impl AnimatedLocomotion {
    /// Indexed retail CPhysicsObj::OnWalkable and CMotionInterp::HitGround.
    /// Select once on a confirmed landing, never on spawn or a Ready packet.
    pub fn landing_cursor(&self) -> Option<RootCursor> {
        (self.ready.manual_start != 0).then(|| RootCursor {
            frame: starting(&self.ready.segments[0], 1.),
            initialized: true,
            entering: true,
            landing: true,
            ..Default::default()
        })
    }

    /// Indexed CMotionTable.cpp:407–479, 568–575. Restrict links to
    /// unmodified Ready and positive Run. Do not queue input history.
    pub fn manual_cursor(
        &self,
        cursor: RootCursor,
        old: MotionDrive,
        new: MotionDrive,
    ) -> RootCursor {
        const READY: u32 = 0x4100_0003;
        const RUN: u32 = 0x4400_0007;
        let plain = |d: MotionDrive| d.forward_rate > 0. && d.side_rate == 0. && d.turn_rate == 0.;
        if old.forward_motion == new.forward_motion {
            return if cursor.entering && !plain(new) {
                RootCursor::default()
            } else {
                cursor
            };
        }
        let mut next = RootCursor::default();
        if plain(old) && plain(new) {
            match (old.forward_motion, new.forward_motion) {
                (READY, RUN) => next.entering = self.run.manual_start < self.run.cycle_start,
                (RUN, READY)
                    if cursor.initialized && self.ready.manual_start < self.ready.cycle_start =>
                {
                    next.entering = true;
                    if cursor.entering {
                        next = cursor;
                        next.release_rate = Some(old.forward_rate);
                    }
                }
                _ => {}
            }
        }
        next
    }

    /// Indexed retail CMotionTable.cpp:202–223,407–470 and Vitaeum a8b6e6cf2
    /// motion_table_manager.rs:438–512 select an allowed cycle before the
    /// modifier. Retain the interpreted drive for replication and takeoff.
    pub fn advance(
        &self,
        cursor: &mut RootCursor,
        seconds: f32,
        mut drive: MotionDrive,
    ) -> Result<RootFrame, TimelineError> {
        if let Some(rate) = cursor.release_rate {
            return self
                .run
                .advance_sequence(cursor, seconds, rate, drive, Some(&self.ready));
        }
        let side = self.sidestep.as_ref().filter(|_| {
            drive.forward_motion == 0x4100_0003 && drive.side_rate != 0. && drive.turn_rate == 0.
        });
        // Ready and sidestep share a forward command but not a frame cursor.
        let mut next = if cursor.sidestep == side.is_some() {
            *cursor
        } else {
            RootCursor::default()
        };
        let (cycle, speed) = if let Some(cycle) = side {
            drive.local_velocity = Vec3::ZERO;
            drive.angular_velocity = 0.;
            (cycle, drive.side_rate)
        } else {
            (self.cycle(drive.forward_motion), drive.forward_rate)
        };
        let frame = cycle.advance(&mut next, seconds, speed, drive)?;
        next.sidestep = side.is_some();
        *cursor = next;
        Ok(frame)
    }

    /// Server-owned move-to uses a scalar speed along its swept goal direction.
    /// Some retail cycles author their entire displacement in position frames.
    /// Compute this during asset preparation rather than stepping a second body.
    pub fn server_run_speed(&self) -> f32 {
        let velocity = self.profile.run.velocity;
        let speed = velocity.x.hypot(velocity.y);
        if speed == 0.0 {
            self.run.repeating_horizontal_speed()
        } else {
            speed
        }
    }

    /// Walk-only approaches use the repeating walk cycle, excluding any
    /// one-time entry or release translation.
    pub fn server_walk_speed(&self) -> f32 {
        let velocity = self.profile.walk.velocity;
        let speed = velocity.x.hypot(velocity.y);
        if speed == 0.0 {
            self.walk.repeating_horizontal_speed()
        } else {
            speed
        }
    }

    pub fn cycle(&self, motion: u32) -> &RootCycle {
        match motion {
            0x44000007 => &self.run,
            0x45000005 => &self.walk,
            0x41000003 => &self.ready,
            _ => self.rest.get(&motion).unwrap_or(&self.ready),
        }
    }
}
