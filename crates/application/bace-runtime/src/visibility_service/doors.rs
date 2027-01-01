//! ACE 47edade3 Door.Open/Close and GameMessageSetState. Keep the two
//! independently published values on the live incarnation, in publication
//! order. Only reliable visibility admission advances an observer's cursor.
use super::*;
use bace_replication::SequenceKind as Kind;
use bace_wire::{InterpretedMotion, MotionBody, MovementDescription, PhysicsMovement};

#[derive(Default)]
pub(super) struct DoorUpdates {
    pub(super) order: u64,
    motion: Option<(u64, ReplicationMessage, MovementDescription)>,
    physics: Option<(u64, ReplicationMessage, bool)>,
}

impl DoorUpdates {
    pub(super) fn missed(&self, cursor: u64, out: &mut Vec<ReplicationMessage>) {
        let motion = self.motion.as_ref().filter(|v| v.0 > cursor);
        let physics = self.physics.as_ref().filter(|v| v.0 > cursor);
        match (motion, physics) {
            (Some(m), Some(p)) if m.0 < p.0 => out.extend([m.1.clone(), p.1.clone()]),
            (Some(m), Some(p)) => out.extend([p.1.clone(), m.1.clone()]),
            (Some(m), None) => out.push(m.1.clone()),
            (None, Some(p)) => out.push(p.1.clone()),
            _ => {}
        }
    }

    pub(super) fn create(
        &self,
        projection: &ObjectProjection,
        sequences: &Sequences,
        limits: ObjectCodecLimits,
    ) -> Result<Vec<u8>, VisibilityServiceError> {
        let mut desc = projection.description.clone();
        if let Some((_, _, motion)) = &self.motion {
            desc.physics.options.movement = Some(PhysicsMovement::Motion(motion.clone()));
        }
        if let Some((_, _, ethereal)) = self.physics.as_ref() {
            desc.physics.state = state(desc.physics.state, *ethereal);
        }
        desc.physics.sequences = bace_replication::physics_sequences(sequences);
        desc.encode_create(limits)
            .map_err(|_| VisibilityServiceError::InvalidDescription)
    }
}

fn state(base: u32, ethereal: bool) -> u32 {
    if ethereal { base | 4 } else { base & !4 }
}

impl VisibilityService {
    pub(crate) fn publish_door(
        &mut self,
        event: bace_simulation::DoorEvent,
    ) -> Result<(), VisibilityServiceError> {
        let id = event.door;
        let obj = self
            .objects
            .get_mut(&id)
            .ok_or(VisibilityServiceError::Stale)?;
        let mut sequences = obj.sequences.proposal_copy();
        let mut order = obj.door.as_ref().map_or(0, |d| d.order);
        let mut physics = None;
        let mut motion = None;
        // The physics hook completes before poll_reset can issue a new motion
        // during the same simulation step. Never infer solidity from Off.
        if let Some(change) = event.physics {
            let state_sequence = sequences
                .advance(Kind::ObjectState, 0)
                .map_err(|_| VisibilityServiceError::Capacity)?;
            let bytes = ObjectControl::SetState {
                object_id: id.0,
                state: state(obj.blueprint.description.physics.state, change.ethereal),
                instance_sequence: sequences.current(Kind::ObjectInstance, 0),
                state_sequence,
            }
            .encode();
            order = order
                .checked_add(1)
                .ok_or(VisibilityServiceError::Capacity)?;
            physics = Some((
                order,
                ReplicationMessage { queue: 10, bytes },
                change.ethereal,
            ));
        }
        if let Some(change) = event.motion {
            let view = MovementDescription {
                autonomous: false,
                motion_flags: 0,
                current_style: event.style,
                body: MotionBody::State {
                    state: InterpretedMotion {
                        current_style: (event.style != 0x3d).then_some(event.style),
                        forward_command: Some(if change.open { 0xb } else { 0xc }),
                        ..Default::default()
                    },
                    sticky_object: None,
                },
            };
            let limit = self.limits.codec.max_message_bytes;
            let message = bace_replication::project_server_motion(
                id.0,
                &view,
                &mut sequences,
                bace_replication::BatchLimits {
                    max_messages: 1,
                    max_bytes: limit,
                    max_message_bytes: limit,
                    max_string_bytes: self.limits.codec.max_string_bytes,
                },
            )
            .map_err(|_| VisibilityServiceError::Projection)?;
            order = order
                .checked_add(1)
                .ok_or(VisibilityServiceError::Capacity)?;
            motion = Some((order, message, view));
        }
        let latest = obj.door.get_or_insert_with(Default::default);
        if motion.is_some() {
            latest.motion = motion;
        }
        if physics.is_some() {
            latest.physics = physics;
        }
        latest.order = order;
        obj.sequences = sequences;
        Ok(())
    }
}
