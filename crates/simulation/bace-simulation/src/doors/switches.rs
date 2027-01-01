//! Authenticated GDLE switch activation on the same owner as linked doors.
use super::*;
use bace_interactions::SwitchAuthority;
use bace_types::CellId;

pub const MAX_DOOR_SWITCH_CHAIN: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PreparedDoorSwitch {
    pub entity: EntityId,
    pub target: EntityId,
    pub cell: CellId,
    pub use_radius: f32,
    pub reset_ticks: u64,
    pub animation: Option<PreparedSwitchAnimation>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreparedSwitchAnimation {
    pub style: u16,
    pub forward: u16,
    pub command: u16,
    pub duration_ticks: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SwitchMotion {
    pub forward: u16,
    pub command: u16,
    pub sequence: u16,
}

pub(super) struct Switch {
    pub(super) prepared: PreparedDoorSwitch,
    authority: SwitchAuthority,
}

impl Doors {
    pub(crate) fn preflight_switches(
        &self,
        switches: &[PreparedDoorSwitch],
        doors: &std::collections::BTreeSet<EntityId>,
    ) -> bool {
        if switches.len() > 4096 || self.switches.len() + switches.len() > 65536 {
            return false;
        }
        let index: BTreeMap<_, _> = switches
            .iter()
            .map(|row| (row.entity, row.target))
            .collect();
        index.len() == switches.len()
            && switches.iter().all(|row| {
                row.entity.0 != 0
                    && row.target.0 != 0
                    && row.cell.0 != 0
                    && (0.0..=192.0).contains(&row.use_radius)
                    && row.reset_ticks <= 108_000
                    && row.animation.is_none_or(|motion| {
                        motion.style != 0
                            && motion.forward != 0
                            && motion.command != 0
                            && (1..=108_000).contains(&motion.duration_ticks)
                    })
                    && !self.switches.contains_key(&row.entity)
                    && !doors.contains(&row.entity)
                    && reaches_door(row.target, &index, doors)
            })
    }

    pub(crate) fn register_switch(&mut self, prepared: PreparedDoorSwitch) {
        self.switches.insert(
            prepared.entity,
            Switch {
                prepared,
                authority: SwitchAuthority::default(),
            },
        );
    }

    pub(super) fn use_radius(&self, target: EntityId) -> Option<f32> {
        self.entries
            .get(&target)
            .map(|entry| entry.prepared.use_radius)
            .or_else(|| {
                self.switches
                    .get(&target)
                    .map(|entry| entry.prepared.use_radius)
            })
    }

    pub(super) fn in_use_range(
        &self,
        actor: EntityId,
        target: EntityId,
        world: &World,
        use_radius: f32,
    ) -> Result<bool, DoorRejection> {
        if self.switches.contains_key(&target) {
            switch_in_use_range(world, actor, target, use_radius)
        } else {
            world
                .door_use_geometry(actor, target, use_radius)
                .map(|(range, _)| range)
                .map_err(|_| DoorRejection::MissingGeometry)
        }
    }

    pub(super) fn apply_use(
        &mut self,
        actor: EntityId,
        target: EntityId,
        world: &World,
        tick: u64,
    ) -> Result<DoorChange, DoorRejection> {
        if !self.switches.contains_key(&target) {
            return self.apply(actor, target, world, tick);
        }
        if world
            .combatant(actor)
            .is_some_and(|combatant| combatant.health() == 0)
        {
            return Err(DoorRejection::InvalidState);
        }

        // GDLE calls Activate on the target before playing the driving
        // switch's motion. Each intermediate switch still has its own timer.
        let mut stages = [None; MAX_DOOR_SWITCH_CHAIN];
        let mut next = target;
        let mut motion_count = 0;
        for stage in &mut stages {
            let Some(entry) = self.switches.get(&next) else {
                break;
            };
            let motion_ticks = entry
                .prepared
                .animation
                .map_or(0, |motion| motion.duration_ticks);
            let Some(authority) =
                entry
                    .authority
                    .activated(tick, entry.prepared.reset_ticks, motion_ticks)
            else {
                break;
            };
            *stage = Some((entry.prepared, authority));
            motion_count += usize::from(motion_ticks != 0);
            next = entry.prepared.target;
        }
        let required = motion_count + usize::from(self.entries.contains_key(&next));
        if required > self.capacity.saturating_sub(self.events.len()) {
            return Err(DoorRejection::Capacity);
        }
        let result = if let Some(entry) = self.entries.get_mut(&next) {
            // The player is in range of the initiating switch. GDLE applies
            // the linked destination's normal lock and animation state with
            // no second use-distance check against the remote door.
            Self::activate(entry, &mut self.events, next, tick, true, true)?
        } else {
            DoorChange::Unchanged
        };
        for (prepared, authority) in stages.into_iter().rev().flatten() {
            self.switches
                .get_mut(&prepared.entity)
                .expect("preflighted switch")
                .authority = authority;
            if let Some(motion) = prepared.animation {
                self.events.push_back(DoorEvent {
                    activated: false,
                    door: prepared.entity,
                    style: motion.style,
                    motion: None,
                    switch_motion: Some(SwitchMotion {
                        forward: motion.forward,
                        command: motion.command,
                        sequence: authority.animation_sequence(),
                    }),
                    physics: None,
                    locked: None,
                });
            }
        }
        Ok(result)
    }
}

fn switch_in_use_range(
    world: &World,
    actor: EntityId,
    target: EntityId,
    use_radius: f32,
) -> Result<bool, DoorRejection> {
    let state = |id| {
        world
            .actor_state(id)
            .map_err(|_| DoorRejection::MissingGeometry)
    };
    let (from, user) = state(actor)?;
    let (to, switch) = state(target)?;
    let offset = if from == to {
        bace_geometry::Vec3::ZERO
    } else {
        world
            .geometry()
            .ok_or(DoorRejection::MissingGeometry)?
            .frame_offset(from.0, to.0)
            .map_err(|_| DoorRejection::MissingGeometry)?
    };
    let radius = |id| {
        world
            .body(id)
            .map(|body| {
                body.collision_shape()
                    .and_then(|shape| shape.nominal_radius())
                    .unwrap_or_else(|| body.collision_radius())
            })
            .map_err(|_| DoorRejection::MissingGeometry)
    };
    // GDLE UseManager::InUseRange compares Float54 plus F_EPSILON against
    // center distance after subtracting both CPartArray::GetRadius values.
    let distance = (switch.position() + offset - user.position())
        .length_squared()
        .sqrt();
    Ok(distance - (radius(actor)? + radius(target)?) <= use_radius + 0.0002)
}

fn reaches_door(
    mut target: EntityId,
    switches: &BTreeMap<EntityId, EntityId>,
    doors: &std::collections::BTreeSet<EntityId>,
) -> bool {
    for _ in 0..MAX_DOOR_SWITCH_CHAIN {
        if doors.contains(&target) {
            return true;
        }
        let Some(&next) = switches.get(&target) else {
            return false;
        };
        target = next;
    }
    false
}

#[cfg(test)]
mod tests;
