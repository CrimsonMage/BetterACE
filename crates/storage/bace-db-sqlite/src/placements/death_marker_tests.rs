use super::*;
use bace_persistence::{PlacementChange, SaveSnapshot};

fn operation() -> PlacementOperation {
    let event_id = [7; 16];
    let marker = bace_storage_codec::PveDeathReceiptV1 {
        marker_object_id: 0x8000_0010,
        event_id,
        victim_object_id: 0x5000_0001,
        position: bace_content::Position {
            obj_cell_id: 0x1234_0100,
            position_x: 1.,
            position_y: 2.,
            position_z: 3.,
            rotation_w: 1.,
            rotation_x: 0.,
            rotation_y: 0.,
            rotation_z: 0.,
        },
        world_epoch: 9,
        killed: true,
    };
    PlacementOperation {
        operation_id: format!("native-no-corpse-{:032x}", u128::from_le_bytes(event_id)),
        snapshots: vec![SaveSnapshot {
            object_id: marker.marker_object_id,
            mutation_revision: 1,
            expected_version: 0,
            bytes: marker.encode().unwrap(),
        }],
        participants: vec![marker.marker_object_id],
        leases: vec![],
        changes: vec![],
        storage_views: vec![],
    }
}

#[test]
fn unplaced_zero_drop_death_requires_exact_world_fence_and_identity() {
    let valid = operation();
    assert!(validate_death_receipt_marker(&valid, Some(9)).is_ok());
    assert!(validate_death_receipt_marker(&valid, Some(8)).is_err());
    assert!(validate_death_receipt_marker(&valid, None).is_err());
    let mut mismatched = valid.clone();
    mismatched.operation_id = "native-no-corpse-other".into();
    assert!(validate_death_receipt_marker(&mismatched, Some(9)).is_err());
    let mut placed = valid;
    placed.changes.push(PlacementChange {
        item: 0x8000_0010,
        expected: None,
        destination: Place::World { cell: 0x1234_0100 },
    });
    assert!(validate_death_receipt_marker(&placed, Some(9)).is_err());
}
