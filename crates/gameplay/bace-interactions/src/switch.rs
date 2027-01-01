//! GDLE Switch.cpp: an active motion or authored reset interval prevents re-use.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SwitchAuthority {
    motion_until: u64,
    reset_at: u64,
    animation_sequence: u16,
}

impl SwitchAuthority {
    /// Prepare the next state before committing a linked world effect.
    pub fn activated(self, tick: u64, reset_ticks: u64, motion_ticks: u64) -> Option<Self> {
        if tick < self.motion_until || tick < self.reset_at {
            return None;
        }
        Some(Self {
            motion_until: tick.checked_add(motion_ticks)?,
            reset_at: tick.checked_add(reset_ticks)?,
            animation_sequence: self
                .animation_sequence
                .wrapping_add(u16::from(motion_ticks > 0)),
        })
    }

    pub fn animation_sequence(self) -> u16 {
        self.animation_sequence
    }
}

#[cfg(test)]
mod tests;
