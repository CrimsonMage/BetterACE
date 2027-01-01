//! ACE Player_Character.HandleActionFinishBarber sends the optional private
//! MotionTable property and broadcasts GameMessageObjDescEvent.
use crate::{ReplicationMessage, SequenceKind as K, Sequences, SessionProjectionError as E};
use bace_types::EntityId;

pub fn project_barber_change(
    actor: EntityId,
    model: &bace_wire::ObjectModel,
    motion: Option<u32>,
    sequences: &mut Sequences,
) -> Result<(Option<ReplicationMessage>, ReplicationMessage), E> {
    let mut next = sequences.proposal_copy();
    let private = if let Some(value) = motion {
        let sequence = next.advance(K::PropertyDataId, 2).map_err(|_| E::Limit)? as u8;
        let bytes = bace_wire::PropertyUpdate {
            sequence,
            object_id: None,
            property: 2,
            value: bace_wire::PropertyValue::DataId(value),
        }
        .encode()?;
        Some(ReplicationMessage { queue: 9, bytes })
    } else {
        None
    };
    let bytes = bace_wire::AppearanceUpdate {
        object_id: actor.0,
        model: model.clone(),
        instance_sequence: next.current(K::ObjectInstance, 0),
        visual_sequence: next.advance(K::ObjectVisualDesc, 0).map_err(|_| E::Limit)?,
    }
    .encode(255)?;
    *sequences = next;
    Ok((private, ReplicationMessage { queue: 10, bytes }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn barber_visual_and_motion_have_independent_counters_and_no_partial_admission() {
        let mut counters = Sequences::with_instance(3, 9).unwrap();
        let actor = EntityId(0x50000001);
        let invalid = bace_wire::ObjectModel {
            palette_id: Some(0x04000001),
            ..Default::default()
        };
        assert!(project_barber_change(actor, &invalid, Some(0x0900020e), &mut counters).is_err());
        let (private, visual) =
            project_barber_change(actor, &Default::default(), Some(0x0900020e), &mut counters)
                .unwrap();
        let private = private.unwrap();
        assert_eq!(private.queue, 9);
        assert_eq!(private.bytes, [0xd7, 2, 0, 0, 0, 2, 0, 0, 0, 0x0e, 2, 0, 9]);
        assert_eq!(visual.queue, 10);
        assert_eq!(
            visual.bytes,
            [0x25, 0xf6, 0, 0, 1, 0, 0, 0x50, 0x11, 0, 0, 0, 9, 0, 1, 0]
        );
        assert!(
            project_barber_change(actor, &Default::default(), None, &mut counters)
                .unwrap()
                .0
                .is_none()
        );
        assert_eq!(counters.current(K::ObjectVisualDesc, 0), 2);
        assert_eq!(counters.current(K::PropertyDataId, 2), 0);
    }
}
