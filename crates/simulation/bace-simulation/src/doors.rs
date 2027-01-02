//! GDLE-led door authority joined to the same world's synthetic dynamic collider.
//! Prepared animations are immutable inputs, not durations/flags from clients.
mod keys;
mod residency;
mod switches;
use crate::kernel::world_use::WorldApproach;
use bace_gameplay_api::{ActionContext, DoorChange, DoorOutcome, DoorRejection};
use bace_interactions::{DoorAction, DoorAuthority, DoorError, DoorMotion, DoorPhysics};
use bace_types::EntityId;
use bace_world::{DoorCollider, World};
use std::collections::{BTreeMap, VecDeque};
pub use switches::{
    MAX_DOOR_SWITCH_CHAIN, PreparedDoorSwitch, PreparedSwitchAnimation, SwitchMotion,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreparedDoorHook {
    pub offset_ticks: u64,
    pub ethereal: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreparedDoorAnimation {
    pub duration_ticks: u64,
    pub hooks: Vec<PreparedDoorHook>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct PreparedDoor {
    pub collider: DoorCollider,
    pub style: u16,
    pub initially_open: bool,
    pub initially_locked: bool,
    /// Authored LockCode (String 12), independent of current lock state.
    pub lock_code: Option<Box<str>>,
    pub reset_interval_ticks: Option<u64>,
    pub use_radius: f32,
    pub open: PreparedDoorAnimation,
    pub close: PreparedDoorAnimation,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DoorEvent {
    /// A successful user or linked activation, distinct from a reset or lock change.
    pub activated: bool,
    pub door: EntityId,
    pub style: u16,
    pub motion: Option<DoorMotion>,
    pub switch_motion: Option<SwitchMotion>,
    pub physics: Option<DoorPhysics>,
    pub locked: Option<bool>,
}
struct Animation {
    generation: u64,
    start: u64,
    next: usize,
    open: bool,
}
struct Entry {
    prepared: PreparedDoor,
    authority: DoorAuthority,
    unlock: Option<u64>,
    animation: Option<Animation>,
}
struct PendingUse {
    context: ActionContext,
    door: EntityId,
    approach: WorldApproach,
    cancelled: bool,
}
pub(crate) struct Doors {
    entries: BTreeMap<EntityId, Entry>,
    switches: BTreeMap<EntityId, switches::Switch>,
    events: VecDeque<DoorEvent>,
    approaches: BTreeMap<EntityId, PendingUse>,
    approach_scratch: Vec<EntityId>,
    completions: VecDeque<DoorOutcome>,
    capacity: usize,
}
impl Doors {
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            entries: BTreeMap::new(),
            switches: BTreeMap::new(),
            events: VecDeque::with_capacity(capacity),
            approaches: BTreeMap::new(),
            approach_scratch: Vec::with_capacity(capacity),
            completions: VecDeque::with_capacity(capacity),
            capacity,
        }
    }
    pub(crate) fn can_accept(&self) -> bool {
        self.events.len() < self.capacity
    }
    /// ACE Chest.DoOnOpenMotionChanges / DoOnCloseMotionChanges uses the
    /// same NonCombat On/Off motion as Door, without changing solidity.
    pub(crate) fn chest_event(
        &mut self,
        chest: EntityId,
        movement: Option<(bool, u64)>,
        relock: bool,
    ) {
        if movement.is_none() && !relock {
            return;
        }
        debug_assert!(self.can_accept());
        self.events.push_back(DoorEvent {
            activated: false,
            door: chest,
            style: 0x3d,
            motion: movement.map(|(open, generation)| DoorMotion {
                open,
                generation,
                autonomous: false,
                server_control: 0,
                animation_sequence: 0,
            }),
            switch_motion: None,
            physics: None,
            locked: relock.then_some(true),
        });
    }
    pub(crate) fn can_register(&self, additional: usize) -> bool {
        additional <= self.capacity.saturating_sub(self.entries.len())
    }
    pub(crate) fn has_state(&self) -> bool {
        !self.entries.is_empty()
            || !self.switches.is_empty()
            || !self.events.is_empty()
            || !self.approaches.is_empty()
            || !self.completions.is_empty()
    }
    pub(crate) fn pending_events(&self) -> usize {
        self.events.len()
    }
    pub(crate) fn take_event(&mut self) -> Option<DoorEvent> {
        self.events.pop_front()
    }
    pub(crate) fn take_completion(&mut self) -> Option<DoorOutcome> {
        self.completions.pop_front()
    }
    /// GDLE UseManager::MoveToUse uses a 15-second server-owned MoveToObject
    /// chain; final Activate happens only when the accepted body reaches range.
    pub(crate) fn begin_use(
        &mut self,
        context: ActionContext,
        door: EntityId,
        world: &mut World,
        tick: u64,
    ) -> Result<Option<DoorChange>, DoorRejection> {
        if self.approaches.contains_key(&context.actor) {
            return Err(DoorRejection::InvalidState);
        }
        let use_radius = self.use_radius(door).ok_or(DoorRejection::MissingDoor)?;
        let in_range = self.in_use_range(context.actor, door, world, use_radius)?;
        if in_range {
            return self.apply_use(context.actor, door, world, tick).map(Some);
        }
        if self.approaches.len() >= self.capacity {
            return Err(DoorRejection::Capacity);
        }
        let mut approach = if self.entries.contains_key(&door) {
            WorldApproach::for_door(tick, world, context.actor, door)
                .map_err(|_| DoorRejection::MissingGeometry)?
        } else {
            WorldApproach::new(tick)
        };
        if approach
            .advance(world, context.actor, door, use_radius)
            .is_err()
        {
            approach.stop(world, context.actor);
            return Err(DoorRejection::MissingGeometry);
        }
        self.approaches.insert(
            context.actor,
            PendingUse {
                context,
                door,
                approach,
                cancelled: false,
            },
        );
        Ok(None)
    }
    pub(crate) fn cancel_approach(&mut self, actor: EntityId, world: &mut World) {
        if let Some(pending) = self.approaches.get_mut(&actor) {
            pending.approach.stop(world, actor);
            pending.cancelled = true;
        }
    }
    fn poll_approaches(&mut self, world: &mut World, tick: u64) {
        self.approach_scratch.clear();
        self.approach_scratch
            .extend(self.approaches.keys().copied());
        while let Some(actor) = self.approach_scratch.pop() {
            if self.completions.len() >= self.capacity || !self.can_accept() {
                break;
            }
            let Some(mut pending) = self.approaches.remove(&actor) else {
                continue;
            };
            let result = if pending.cancelled {
                // GDLE UseManager::Cancel defaults error=0 and
                // OnUseCancelled emits NotifyUseDone(0), without Activate.
                Some(Ok(DoorChange::Unchanged))
            } else if tick.saturating_sub(pending.approach.started_tick) >= 450 {
                Some(Err(DoorRejection::OutOfRange))
            } else {
                let use_radius = match self.use_radius(pending.door) {
                    Some(use_radius) => use_radius,
                    None => {
                        pending.approach.stop(world, actor);
                        self.completions.push_back(DoorOutcome {
                            context: pending.context,
                            result: Err(DoorRejection::MissingDoor),
                        });
                        continue;
                    }
                };
                match self.in_use_range(actor, pending.door, world, use_radius) {
                    Err(error) => Some(Err(error)),
                    Ok(true) => {
                        pending.approach.stop(world, actor);
                        Some(self.apply_use(actor, pending.door, world, tick))
                    }
                    Ok(false) => {
                        if pending
                            .approach
                            .advance(world, actor, pending.door, use_radius)
                            .is_err()
                        {
                            Some(Err(DoorRejection::MissingGeometry))
                        } else {
                            None
                        }
                    }
                }
            };
            if let Some(result) = result {
                pending.approach.stop(world, actor);
                self.completions.push_back(DoorOutcome {
                    context: pending.context,
                    result,
                });
            } else {
                self.approaches.insert(actor, pending);
            }
        }
    }
    pub(crate) fn physics(&self, id: EntityId) -> Option<DoorPhysics> {
        self.entries.get(&id).map(|e| e.authority.physics())
    }
    pub(crate) fn register(
        &mut self,
        id: EntityId,
        prepared: PreparedDoor,
        world: &mut World,
    ) -> Result<(), DoorRejection> {
        self.preflight(id, &prepared)?;
        world
            .register_door(id, prepared.collider)
            .map_err(|_| DoorRejection::MissingGeometry)?;
        let authority = DoorAuthority::new(
            prepared.initially_open,
            prepared.initially_locked,
            prepared.reset_interval_ticks,
        );
        self.entries.insert(
            id,
            Entry {
                prepared,
                authority,
                unlock: None,
                animation: None,
            },
        );
        Ok(())
    }
    pub(crate) fn preflight(
        &self,
        id: EntityId,
        prepared: &PreparedDoor,
    ) -> Result<(), DoorRejection> {
        if self.entries.len() >= self.capacity {
            return Err(DoorRejection::Capacity);
        }
        if self.entries.contains_key(&id) {
            return Err(DoorRejection::InvalidState);
        }
        if !prepared.use_radius.is_finite()
            || prepared.use_radius < 0.0
            || prepared.use_radius > 192.0
        {
            return Err(DoorRejection::InvalidState);
        }
        for (animation, open) in [(&prepared.open, true), (&prepared.close, false)] {
            if animation.duration_ticks == 0
                || animation
                    .hooks
                    .last()
                    .is_none_or(|hook| hook.ethereal != open)
                || animation.hooks.len() > 64
                || animation
                    .hooks
                    .iter()
                    .any(|h| h.offset_ticks > animation.duration_ticks)
                || animation
                    .hooks
                    .windows(2)
                    .any(|w| w[0].offset_ticks > w[1].offset_ticks)
            {
                return Err(DoorRejection::InvalidState);
            }
        }
        if prepared.collider.solid == prepared.initially_open {
            return Err(DoorRejection::InvalidState);
        }
        Ok(())
    }
    pub(crate) fn apply(
        &mut self,
        actor: EntityId,
        door: EntityId,
        world: &World,
        tick: u64,
    ) -> Result<DoorChange, DoorRejection> {
        if !self.can_accept() {
            return Err(DoorRejection::Capacity);
        }
        if world.combatant(actor).is_some_and(|c| c.health() == 0) {
            return Err(DoorRejection::InvalidState);
        }
        let entry = self
            .entries
            .get_mut(&door)
            .ok_or(DoorRejection::MissingDoor)?;
        let (range, clear) = world
            .door_use_geometry(actor, door, entry.prepared.use_radius)
            .map_err(|_| DoorRejection::MissingGeometry)?;
        let mut change = Self::activate(entry, &mut self.events, door, tick, range, clear)?;
        // ACE Door.OnTalk and WorldObject.GetRelativeDir. Freeze this at
        // accepted Use time so later movement or queued projection cannot
        // change who hears the prompt. Linked switches never take this path.
        if let DoorChange::Motion {
            open: true,
            direct_front_open,
            ..
        } = &mut change
            && let Ok((cell, state)) = world.actor_state(door)
            && let Ok((from, _)) = world.actor_in_frame(actor, cell)
        {
            *direct_front_open =
                crate::combat::relative_bearing(from - state.position(), state.heading_radians())
                    .abs()
                    <= 90.;
        }
        Ok(change)
    }
    fn activate(
        entry: &mut Entry,
        events: &mut VecDeque<DoorEvent>,
        door: EntityId,
        tick: u64,
        range: bool,
        clear: bool,
    ) -> Result<DoorChange, DoorRejection> {
        if entry.unlock.is_some() {
            return Ok(DoorChange::Busy);
        }
        let action = entry
            .authority
            .activate(tick, range, clear)
            .map_err(rejection)?;
        if let DoorAction::Motion(motion) = action {
            Self::started(entry, motion, tick)?;
            events.push_back(DoorEvent {
                activated: true,
                door,
                style: entry.prepared.style,
                motion: Some(motion),
                switch_motion: None,
                physics: None,
                locked: None,
            });
        }
        Ok(change(door, action))
    }
    /// A server-issued Activate resolves the destination in the source landblock.
    /// Like a linked switch it has no second player use-distance test.
    pub(crate) fn scripted_activate(
        &mut self,
        door: EntityId,
        source_cell: bace_types::CellId,
        tick: u64,
    ) -> Result<DoorChange, DoorRejection> {
        if !self.can_accept() {
            return Err(DoorRejection::Capacity);
        }
        let entry = self
            .entries
            .get_mut(&door)
            .filter(|d| d.prepared.collider.cell.0 >> 16 == source_cell.0 >> 16)
            .ok_or(DoorRejection::MissingDoor)?;
        Self::activate(entry, &mut self.events, door, tick, true, true)
    }

    pub(crate) fn scripted_state(
        &mut self,
        door: EntityId,
        open: bool,
        tick: u64,
    ) -> Result<DoorChange, DoorRejection> {
        if !self.can_accept() {
            return Err(DoorRejection::Capacity);
        }
        let entry = self
            .entries
            .get_mut(&door)
            .ok_or(DoorRejection::MissingDoor)?;
        if entry.unlock.is_some() {
            return Ok(DoorChange::Busy);
        }
        let action = entry
            .authority
            .scripted_state(open, tick)
            .map_err(rejection)?;
        if let DoorAction::Motion(motion) = action {
            Self::started(entry, motion, tick)?;
            self.events.push_back(DoorEvent {
                activated: false,
                door,
                style: entry.prepared.style,
                motion: Some(motion),
                switch_motion: None,
                physics: None,
                locked: None,
            });
        }
        Ok(change(door, action))
    }
    fn started(entry: &mut Entry, motion: DoorMotion, tick: u64) -> Result<(), DoorRejection> {
        entry
            .authority
            .motion_started(motion.generation)
            .map_err(rejection)?;
        entry.animation = Some(Animation {
            generation: motion.generation,
            start: tick,
            next: 0,
            open: motion.open,
        });
        Ok(())
    }
    pub(crate) fn npc_contacts(&mut self, world: &World, tick: u64) {
        for (actor, _, _) in world.states() {
            if !self.can_accept() {
                break;
            }
            if world
                .combatant(actor)
                .is_none_or(|c| c.profile().player || c.health() == 0)
            {
                continue;
            }
            let Some(id) = world
                .body(actor)
                .ok()
                .and_then(|b| b.dynamic_contact())
                .map(EntityId)
            else {
                continue;
            };
            let Some(entry) = self.entries.get_mut(&id) else {
                continue;
            };
            if let Ok(DoorAction::Motion(motion)) =
                entry.authority.monster_contact(tick, false, true)
                && Self::started(entry, motion, tick).is_ok()
            {
                self.events.push_back(DoorEvent {
                    activated: false,
                    door: id,
                    style: entry.prepared.style,
                    motion: Some(motion),
                    switch_motion: None,
                    physics: None,
                    locked: None,
                });
            }
        }
    }
    pub(crate) fn step(&mut self, world: &mut World, tick: u64) {
        self.poll_approaches(world, tick);
        for (&door, entry) in &mut self.entries {
            if self.events.len() == self.capacity {
                break;
            }
            let Ok(overlapping) = world.door_occupied(door) else {
                continue;
            };
            let old_physics = entry.authority.physics();
            let old_locked = entry.authority.locked();
            let mut motion = None;
            if let Some(animation) = entry.animation.as_mut() {
                let prepared = if animation.open {
                    &entry.prepared.open
                } else {
                    &entry.prepared.close
                };
                while let Some(hook) = prepared.hooks.get(animation.next) {
                    if tick.saturating_sub(animation.start) < hook.offset_ticks {
                        break;
                    }
                    if entry
                        .authority
                        .ethereal_hook(animation.generation, hook.ethereal, true, overlapping)
                        .is_err()
                    {
                        break;
                    }
                    animation.next += 1;
                }
                if tick.saturating_sub(animation.start) >= prepared.duration_ticks
                    && animation.next == prepared.hooks.len()
                {
                    let _ = entry.authority.motion_finished(animation.generation);
                    entry.animation = None;
                }
            }
            if entry.authority.physics().retry_solidity {
                let _ = entry.authority.retry_solidity(true, overlapping);
            }
            if entry.unlock.is_none()
                && let Ok(reset) = entry.authority.poll_reset(tick)
                && let DoorAction::Motion(command) = reset.action
                && Self::started(entry, command, tick).is_ok()
            {
                motion = Some(command);
            }
            let physics = entry.authority.physics();
            if physics != old_physics && world.set_door_solid(door, !physics.ethereal).is_err() {
                continue;
            }
            let physics = (physics != old_physics).then_some(physics);
            let locked =
                (entry.authority.locked() != old_locked).then_some(entry.authority.locked());
            if motion.is_some() || physics.is_some() || locked.is_some() {
                self.events.push_back(DoorEvent {
                    activated: false,
                    door,
                    style: entry.prepared.style,
                    motion,
                    switch_motion: None,
                    physics,
                    locked,
                });
            }
        }
    }
}
fn change(door: EntityId, action: DoorAction) -> DoorChange {
    match action {
        DoorAction::Motion(m) => DoorChange::Motion {
            door,
            open: m.open,
            direct_front_open: false,
            generation: m.generation,
            server_control: m.server_control,
            animation_sequence: m.animation_sequence,
        },
        DoorAction::Busy => DoorChange::Busy,
        DoorAction::Locked => DoorChange::Locked { door },
        DoorAction::Unchanged => DoorChange::Unchanged,
    }
}
fn rejection(error: DoorError) -> DoorRejection {
    match error {
        DoorError::OutOfRange => DoorRejection::OutOfRange,
        DoorError::Obstructed => DoorRejection::Obstructed,
        DoorError::MissingGeometry => DoorRejection::MissingGeometry,
        DoorError::StaleAnimation | DoorError::Overflow => DoorRejection::InvalidState,
    }
}
