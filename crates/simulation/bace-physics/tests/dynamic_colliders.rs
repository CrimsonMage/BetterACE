use bace_geometry::Vec3;
use bace_motion::{Capabilities, MotionIntent};
use bace_physics::*;
use std::{sync::Arc, time::Instant};

fn polygon(points: &[[f32; 3]]) -> GdlePolygon {
    GdlePolygon::prepare(points.iter().map(|&[x, y, z]| Vec3::new(x, y, z)).collect()).unwrap()
}

fn cell(id: u32, left: f32, right: f32) -> GeometryCell {
    GeometryCell {
        id,
        boundary: vec![
            CollisionPlane {
                normal: Vec3::new(1.0, 0.0, 0.0),
                distance: -left,
            },
            CollisionPlane {
                normal: Vec3::new(-1.0, 0.0, 0.0),
                distance: right,
            },
        ],
        faces: vec![CollisionFace {
            polygon: polygon(&[
                [left, 0.0, 0.0],
                [right, 0.0, 0.0],
                [right, 20.0, 0.0],
                [left, 20.0, 0.0],
            ]),
            two_sided: true,
            object: None,
        }],
        terrain: false,
        restriction: None,
        static_primitives: vec![],
        solids: vec![],
        portals: vec![],
    }
}

fn shape() -> Arc<CollisionShape> {
    Arc::new(
        CollisionShape::prepare(
            vec![CollisionSphere {
                center: Vec3::new(0.0, 0.0, 0.2),
                radius: 0.2,
            }],
            0.0,
            0.1,
        )
        .unwrap(),
    )
}

fn spawn(region: &GeometryRegion, cell: u32, position: Vec3, speed: f32) -> Body {
    Body::spawn_geometry(
        region,
        GeometrySpawn {
            cell,
            position,
            shape: shape(),
            capabilities: Capabilities {
                speed,
                jump_impulse: 1.0,
            },
            heading: 0.0,
            maximum_turn_rate: 0.0,
        },
    )
    .unwrap()
}

fn collider(object: u32, cell: u32, position: Vec3) -> DynamicSphere {
    DynamicSphere {
        object,
        cell,
        sphere: CollisionSphere {
            center: position + Vec3::new(0.0, 0.0, 0.2),
            radius: 0.2,
        },
        cylinder_height: None,
        player_status: None,
    }
}

fn rebuild(index: &mut DynamicSphereIndex, rows: &[DynamicSphere]) {
    index.prepare_rebuild(rows.len()).unwrap();
    for &row in rows {
        index.push(row).unwrap();
    }
    index.finish_rebuild();
}

#[test]
fn earlier_accepted_cell_change_keeps_portal_and_tie_order_for_the_next_body() {
    let mut left = cell(1, 0.0, 5.0);
    left.portals.push(CellPortalGeometry {
        destination: 2,
        polygon: polygon(&[
            [5.0, 0.0, 0.0],
            [5.0, 20.0, 0.0],
            [5.0, 20.0, 3.0],
            [5.0, 0.0, 3.0],
        ]),
        translation: Vec3::ZERO,
    });
    let region = GeometryRegion::prepare(vec![left, cell(2, 5.0, 10.0)]).unwrap();
    let start = Vec3::new(4.9, 2.0, 0.0);
    let mut rows = [collider(9, 1, start), collider(10, 3, start)];
    let mut index = DynamicSphereIndex::default();
    rebuild(&mut index, &rows);
    let step = |start, object, rows: &[DynamicSphere], index: &DynamicSphereIndex| {
        let mut scalar = spawn(&region, 1, start, 15.0);
        let mut indexed = spawn(&region, 1, start, 15.0);
        // A compound update must keep the first original object on exact ties.
        for body in [&mut scalar, &mut indexed] {
            body.submit_intent(
                0,
                1,
                MotionIntent::new(Vec3::new(1.0, 0.0, 0.0), false).unwrap(),
            )
            .unwrap();
        }
        let expected = scalar
            .step_geometry_with_landing(&region, 1, object, rows, &[], None)
            .unwrap();
        let actual = indexed
            .step_geometry_with_indexed_landing(&region, 1, object, Some(index), &[], None)
            .unwrap();
        assert_eq!(expected, actual);
        assert_eq!(scalar.accepted(), indexed.accepted());
        assert_eq!(scalar.dynamic_contact(), indexed.dynamic_contact());
        (
            actual.0,
            indexed.accepted().position(),
            indexed.dynamic_contact(),
        )
    };
    let (destination, position, contact) = step(start, 9, &rows, &index);
    assert_eq!((destination, contact), (2, None));
    for (slot, row) in rows.iter_mut().enumerate() {
        *row = collider(row.object, destination, position);
        index
            .reposition(slot, destination, row.sphere.center)
            .unwrap();
    }
    let (_, blocked, contact) = step(Vec3::new(4.65, 2.0, 0.0), 11, &rows, &index);
    assert!(blocked.x < 5.14);
    assert_eq!(contact, Some(9));

    let mut scalar = spawn(&region, 1, start, 15.0);
    let mut indexed = spawn(&region, 1, start, 15.0);
    let before = scalar.accepted();
    assert!(
        scalar
            .teleport_geometry(&region, 2, position, 11, &rows)
            .is_err()
    );
    assert!(
        indexed
            .teleport_geometry_indexed(&region, 2, position, 11, &index)
            .is_err()
    );
    assert_eq!(scalar.accepted(), before);
    assert_eq!(indexed.accepted(), before);

    for (slot, row) in rows.iter_mut().enumerate() {
        index.reposition(slot, 3, row.sphere.center).unwrap();
        row.cell = 3;
    }
    let (destination, _, contact) = step(Vec3::new(4.65, 2.0, 0.0), 11, &rows, &index);
    assert_eq!((destination, contact), (2, None));
    scalar
        .teleport_geometry(&region, 2, position, 11, &rows)
        .unwrap();
    indexed
        .teleport_geometry_indexed(&region, 2, position, 11, &index)
        .unwrap();
    assert_eq!(scalar.accepted(), indexed.accepted());
}

#[test]
#[ignore = "release timing of 250 synthetic live bodies with a slice reference"]
fn cell_index_cost_for_250_bodies_preserves_the_scalar_trajectory() {
    const BODIES: u32 = 250;
    const TICKS: u32 = 300;
    let region = GeometryRegion::prepare((1..=25).map(|id| cell(id, 0.0, 20.0)).collect()).unwrap();
    let sample = |indexed: bool| {
        let mut rows = Vec::with_capacity(BODIES as usize);
        let mut bodies = Vec::with_capacity(BODIES as usize);
        for id in 0..BODIES {
            let cell = id / 10 + 1;
            let position = Vec3::new(
                4.0 + (id % 2) as f32 * 6.0,
                2.0 + (id % 10 / 2) as f32 * 3.0,
                0.0,
            );
            bodies.push(spawn(&region, cell, position, 2.0));
            rows.push(collider(id + 1, cell, position));
        }
        let mut index = DynamicSphereIndex::default();
        let began = Instant::now();
        for seq in 1..=TICKS {
            if indexed {
                rebuild(&mut index, &rows);
            }
            for (slot, body) in bodies.iter_mut().enumerate() {
                if slot % 4 == 2 && seq % 12 == 1 {
                    let direction = if seq % 24 == 1 { 1.0 } else { -1.0 };
                    body.submit_intent(
                        0,
                        seq,
                        MotionIntent::new(Vec3::new(direction, 0.0, 0.0), false).unwrap(),
                    )
                    .unwrap();
                }
                let row = rows[slot];
                let (cell, _) = if indexed {
                    body.step_geometry_with_indexed_landing(
                        &region,
                        row.cell,
                        row.object,
                        Some(&index),
                        &[],
                        None,
                    )
                } else {
                    body.step_geometry_with_landing(&region, row.cell, row.object, &rows, &[], None)
                }
                .unwrap();
                rows[slot] = collider(row.object, cell, body.accepted().position());
                if indexed {
                    index
                        .reposition(slot, cell, rows[slot].sphere.center)
                        .unwrap();
                }
            }
        }
        let elapsed = began.elapsed();
        (
            elapsed,
            bodies
                .into_iter()
                .map(|b| (b.accepted(), b.dynamic_contact()))
                .collect::<Vec<_>>(),
        )
    };
    let (scalar, expected) = sample(false);
    let (indexed, actual) = sample(true);
    assert_eq!(expected, actual);
    eprintln!(
        "250 bodies x {TICKS} ticks, scalar {} us, indexed {} us",
        scalar.as_micros(),
        indexed.as_micros()
    );
}
