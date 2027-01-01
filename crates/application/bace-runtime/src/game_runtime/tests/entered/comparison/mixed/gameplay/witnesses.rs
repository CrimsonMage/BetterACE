//! Track movement reported to other clients over the retail wire.
use super::object_header::CreatedObject;
use bace_wire::{PositionUpdate, Reader, WirePosition, opcode::GameMessageOpcode as Op};
use std::collections::BTreeMap;

#[derive(Default)]
struct Track {
    pose: Option<WirePosition>,
    motion_stamp: Option<(u16, u16)>,
    position_stamp: Option<(u16, u16)>,
    motion_updates: usize,
    position_updates: usize,
}

#[derive(Default)]
pub(crate) struct MovementWitnesses {
    movers: BTreeMap<u32, Track>,
}

#[derive(Default)]
pub(crate) struct WitnessSummary {
    pub(crate) motion_actors: usize,
    pub(crate) motion_updates: usize,
    pub(crate) position_actors: usize,
    pub(crate) position_updates: usize,
}

impl MovementWitnesses {
    pub(crate) fn new(mover_ids: impl IntoIterator<Item = u32>) -> Self {
        Self {
            movers: mover_ids
                .into_iter()
                .map(|id| (id, Track::default()))
                .collect(),
        }
    }

    pub(crate) fn reset_counts(&mut self) {
        for track in self.movers.values_mut() {
            track.motion_updates = 0;
            track.position_updates = 0;
        }
    }

    pub(crate) fn seed_position(&mut self, actor: u32, pose: WirePosition) {
        if let Some(track) = self.movers.get_mut(&actor)
            && track.pose.is_none()
        {
            track.pose = Some(pose);
        }
    }

    pub(in crate::game_runtime::tests::entered::comparison::mixed) fn observe_created(
        &mut self,
        recipient: u32,
        object: &CreatedObject,
    ) {
        if object.id != recipient
            && let Some(pose) = object.pose
        {
            self.seed_position(object.id, pose);
        }
    }

    pub(crate) fn observe(&mut self, recipient: u32, bytes: &[u8]) {
        let mut input = Reader::new(bytes);
        let (Ok(opcode), Ok(actor)) = (input.u32().map(Op), input.u32()) else {
            return;
        };
        if actor == recipient {
            return;
        }
        let Some(track) = self.movers.get_mut(&actor) else {
            return;
        };
        match opcode {
            Op::Motion => {
                if let Some(stamp) = autonomous_walk_stamp(input)
                    && advance_stamp(&mut track.motion_stamp, stamp)
                {
                    track.motion_updates += 1;
                }
            }
            Op::UpdatePosition => {
                if let Ok(update) = PositionUpdate::decode(bytes) {
                    let stamp = (update.pack.instance_sequence, update.pack.position_sequence);
                    if advance_stamp(&mut track.position_stamp, stamp) {
                        let pose = update.pack.position;
                        match track.pose {
                            None => track.pose = Some(pose),
                            Some(previous) if previous.cell >> 16 != pose.cell >> 16 => {
                                track.pose = Some(pose);
                            }
                            Some(previous)
                                if horizontal_distance_squared(previous, pose) >= 0.12 * 0.12 =>
                            {
                                track.pose = Some(pose);
                                track.position_updates += 1;
                            }
                            Some(_) => {}
                        }
                    }
                }
            }
            _ => {}
        }
    }

    pub(crate) fn summary(&self) -> WitnessSummary {
        let mut summary = WitnessSummary::default();
        for mover in self.movers.values() {
            summary.motion_actors += usize::from(mover.motion_updates != 0);
            summary.motion_updates += mover.motion_updates;
            summary.position_actors += usize::from(mover.position_updates != 0);
            summary.position_updates += mover.position_updates;
        }
        summary
    }
}

fn autonomous_walk_stamp(mut input: Reader<'_>) -> Option<(u16, u16)> {
    let instance = input.u16().ok()?;
    let sequence = input.u16().ok()?;
    input.u16().ok()?; // Server control sequence.
    (input.take(1).ok()?[0] == 1).then_some(())?;
    input.take(1).ok()?; // Alignment.
    (input.take(2).ok()?[0] == 0).then_some(())?; // Interpreted motion state.
    input.u16().ok()?; // Movement style.
    let flags = input.u32().ok()?;
    if flags & 1 != 0 {
        input.u16().ok()?; // Optional state style.
    }
    if flags & 2 == 0 {
        return None;
    }
    matches!(input.u16().ok()?, 5 | 6).then_some((instance, sequence))
}

fn advance_stamp(previous: &mut Option<(u16, u16)>, current: (u16, u16)) -> bool {
    let newer = previous.is_none_or(|old| {
        let delta = if current.0 == old.0 {
            current.1.wrapping_sub(old.1)
        } else {
            current.0.wrapping_sub(old.0)
        };
        delta != 0 && delta < 0x8000
    });
    if newer {
        *previous = Some(current);
    }
    newer
}

pub(super) fn horizontal_distance_squared(left: WirePosition, right: WirePosition) -> f32 {
    let x = left.origin[0] - right.origin[0];
    let y = left.origin[1] - right.origin[1];
    x * x + y * y
}
