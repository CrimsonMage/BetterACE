//! ACE 47edade3 WorldObject.cs, WorldObject_Tick.GetRemainingLifespan,
//! Network/Structure/AppraiseInfo.cs. Durations count real time, including
//! time offline. The caller supplies UTC at the boundary, never a player clock.
use bace_content::{Property, WeenieV1};

pub const CREATION_TIMESTAMP: u32 = 98;
pub const LIFESPAN: u32 = 267;
pub const REMAINING_LIFESPAN: u32 = 268;

/// Stamp an actual new item only. Restores, transfers and reindexing keep the
/// original timestamp. Int268 is a derived appraisal value, never a countdown.
pub fn stamp_new(item: &mut WeenieV1, unix_millis: u64) {
    let ints = &mut item.properties.ints;
    ints.retain(|p| p.id != REMAINING_LIFESPAN);
    let value = (unix_millis / 1_000).min(i32::MAX as u64) as i32;
    if let Some(stamp) = ints.iter_mut().find(|p| p.id == CREATION_TIMESTAMP) {
        stamp.value = value;
    } else {
        ints.push(Property {
            id: CREATION_TIMESTAMP,
            value,
        });
        ints.sort_by_key(|p| p.id);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lifespan {
    expires_millis: i64,
}

impl Lifespan {
    pub fn from_item(item: &WeenieV1) -> Option<Self> {
        let int = |id| {
            item.properties
                .ints
                .iter()
                .find(|p| p.id == id)
                .map(|p| i64::from(p.value))
        };
        let seconds = int(LIFESPAN)?;
        let created = int(CREATION_TIMESTAMP).unwrap_or(0);
        Some(Self {
            expires_millis: (created + seconds) * 1_000,
        })
    }

    /// ACE casts TotalSeconds to a signed int before checking <= 0. For all
    /// positive remainders below one second the item is already spent.
    pub fn remaining(self, unix_millis: u64) -> i32 {
        let elapsed = i128::from(self.expires_millis) - i128::from(unix_millis);
        (elapsed / 1_000).clamp(i128::from(i32::MIN), i128::from(i32::MAX)) as i32
    }

    /// First UTC millisecond for which GetRemainingLifespan returns <= 0.
    pub fn due_millis(self) -> u64 {
        (self.expires_millis - 999).max(0) as u64
    }

    pub fn spent(self, unix_millis: u64) -> bool {
        unix_millis >= self.due_millis()
    }
}

/// Pure reference policy for a dynamic, non-corpse item lying on a landblock.
/// WorldObject_Decay.cs treats Float44 as remaining seconds. A world owner
/// must persist and fence removal separately; this policy never deletes items.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GroundRot {
    Disabled,
    Remaining(f64),
    AwaitingClose,
    Due,
}

impl GroundRot {
    pub fn heartbeat(
        object_id: u32,
        item: &WeenieV1,
        generator_or_linked: bool,
        open: bool,
        elapsed: std::time::Duration,
    ) -> Self {
        if !(0x8000_0000..=0xffff_fffe).contains(&object_id)
            || generator_or_linked
            || Lifespan::from_item(item).is_some()
        {
            return Self::Disabled;
        }
        let Some(timer) = item.properties.floats.iter().find(|p| p.id == 44) else {
            // ACE initializes the default on the first call without consuming
            // that call's elapsed interval.
            return Self::Remaining(300.);
        };
        if !timer.value.is_finite() || timer.value == -1. {
            return Self::Disabled;
        }
        let seconds = timer.value - elapsed.as_secs_f64();
        if seconds > 0. {
            Self::Remaining(seconds)
        } else if open {
            Self::AwaitingClose
        } else {
            Self::Due
        }
    }
}
