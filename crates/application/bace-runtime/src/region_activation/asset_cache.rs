//! Record retention is bounded independently of per-region DAT read budgets.
use bace_dat::{Animation, AnimationFrame, AnimationHook, ModelFrame};
use std::mem::size_of;

const MAX_CACHE_BYTES: usize = 32 * 1024 * 1024;
const MAX_CACHE_RECORDS: usize = 2048;

pub(super) fn charge(used: &mut usize, records: usize, bytes: usize) -> bool {
    let Some(next) = used.checked_add(bytes) else {
        return false;
    };
    if next > MAX_CACHE_BYTES || records >= MAX_CACHE_RECORDS {
        return false;
    }
    *used = next;
    true
}

pub(super) fn animation_weight(animation: &Animation, encoded_bytes: usize) -> usize {
    // Capacities reflect retained allocations, including unused vector slots.
    // Hook payloads are inline. Arc and map housekeeping have a separate
    // record-count bound.
    let position_frames = animation.position_frames.capacity() * size_of::<ModelFrame>();
    let frames = animation.frames.capacity() * size_of::<AnimationFrame>();
    let decoded = animation.frames.iter().fold(
        size_of::<Animation>() + position_frames + frames,
        |bytes, frame| {
            bytes
                .saturating_add(frame.parts.capacity() * size_of::<ModelFrame>())
                .saturating_add(frame.hooks.capacity() * size_of::<AnimationHook>())
        },
    );
    decoded.max(encoded_bytes)
}

#[cfg(test)]
mod tests;
