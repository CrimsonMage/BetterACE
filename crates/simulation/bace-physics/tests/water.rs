//! Reference values from Vitaeum a8b6e6cf2, terrain_surface.rs:167–310 and
//! transition_insert/transition_terrain.rs:41–106. Z is vertical here.
use bace_geometry::Vec3;
use bace_physics::*;

fn square(wet: [bool; 4], ocean: bool, roof: bool) -> GeometryRegion {
    let corners = [(0., 0.), (24., 0.), (0., 24.), (24., 24.)].map(|(x, y)| Vec3::new(x, y, 0.));
    let mut faces = [[0, 1, 2, 3], [3, 2, 1, 0]]
        .map(|[a, b, c, d]| CollisionFace {
            polygon: GdlePolygon::prepare_terrain(
                [a, b, c].map(|i| corners[i]),
                [a, b, c].map(|i| wet[i]),
                wet[d],
                ocean,
            )
            .unwrap(),
            two_sided: false,
            object: None,
        })
        .to_vec();
    if roof {
        faces.push(CollisionFace {
            polygon: GdlePolygon::prepare(
                [0, 1, 3, 2]
                    .map(|i| corners[i] + Vec3::new(0., 0., 0.4))
                    .into(),
            )
            .unwrap(),
            two_sided: true,
            object: Some(8),
        });
    }
    GeometryRegion::prepare(vec![GeometryCell {
        id: 1,
        terrain: true,
        restriction: None,
        solids: vec![],
        static_primitives: vec![],
        boundary: vec![CollisionPlane {
            normal: Vec3::new(1., 0., 0.),
            distance: 0.,
        }],
        faces,
        portals: vec![],
    }])
    .unwrap()
}

fn shape() -> CollisionShape {
    CollisionShape::prepare(
        vec![CollisionSphere {
            center: Vec3::new(0., 0., 0.35),
            radius: 0.35,
        }],
        0.5,
        1.2,
    )
    .unwrap()
}

fn step(shape: &CollisionShape, position: Vec3) -> GeometryStep<'_> {
    GeometryStep {
        cell: 1,
        position,
        velocity: Vec3::ZERO,
        seconds: 0.1,
        shape,
        dynamics: &[],
        ignore: 7,
        was_grounded: true,
        player_status: Some(2),
        allowed_restrictions: &[],
    }
}

#[test]
fn only_support_moves_below_the_terrain_surface() {
    let shape = shape();
    for (wet, x, y, depth) in [
        ([false; 4], 2., 2., 0.),
        ([true; 4], 2., 2., 0.9),
        ([true, false, false, false], 2., 2., 0.45),
        ([true, false, false, false], 21., 21., 0.1),
        ([false, false, false, true], 2., 2., 0.1),
        ([false, false, false, true], 21., 21., 0.45),
        // At (.5, .5, 0) the last equal weight wins in Y-up order.
        ([false, true, false, false], 12., 0., 0.45),
    ] {
        let region = square(wet, false, false);
        let pose = Vec3::new(x, y, 0.005);
        let moved = region.move_body(step(&shape, pose)).unwrap();
        assert!(moved.grounded);
        assert!((moved.position.z + depth).abs() < 0.0002, "{moved:?}");
        assert_eq!(region.ground_at(1, moved.position).unwrap().0, 0.);
        assert!(
            region
                .validate_placement(1, moved.position, &shape, &[], 7)
                .is_ok()
        );
        assert_eq!(
            region.validate_placement(1, moved.position - Vec3::new(0., 0., 0.01), &shape, &[], 7),
            Err(GeometryError::Invalid)
        );
    }
}

#[test]
fn crossing_a_mixed_triangle_respects_step_and_ceiling_limits() {
    let wet = [true, false, false, false];
    let region = square(wet, false, false);
    let mut shape = shape();
    let start = Vec3::new(10.9, 2., -0.45);
    let cross = |shape: &CollisionShape, scene: &GeometryRegion| {
        scene.move_body(GeometryStep {
            velocity: Vec3::new(2., 0., 0.),
            ..step(shape, start)
        })
    };
    let shallow = cross(&shape, &region).unwrap();
    assert!(shallow.grounded);
    assert!((shallow.position.z + 0.1).abs() < 0.0002);
    let back = region
        .move_body(GeometryStep {
            velocity: Vec3::new(-2., 0., 0.),
            ..step(&shape, shallow.position)
        })
        .unwrap();
    assert!((back.position - start).length_squared() < 1e-7);
    assert_eq!(
        cross(&shape, &square(wet, false, true)),
        Err(GeometryError::Invalid)
    );
    shape.step_up = 0.2;
    assert_eq!(cross(&shape, &region), Err(GeometryError::Invalid));
}

#[test]
fn whole_water_gate_exempts_ethereal_and_missile_paths() {
    let region = square([true; 4], true, false);
    let mut shape = shape();
    let p = Vec3::new(2., 2., 0.);
    assert_eq!(
        region.move_body(step(&shape, p)),
        Err(GeometryError::Invalid)
    );
    assert_eq!(
        region.validate_placement_with_player_status(1, p, &shape, &[], 7, Some(2)),
        Err(GeometryError::Invalid)
    );
    shape.set_ethereal(true);
    let admitted = region.move_body(step(&shape, p)).unwrap();
    assert!((admitted.position.z + 0.9).abs() < 0.0002);
    let start = Vec3::new(2., 2., 1.);
    let end = Vec3::new(20., 2., 1.);
    assert!(region.segment_clear(1, start, end, None).unwrap());
    assert!(
        region
            .trace_sphere(1, start, end, 0.1)
            .unwrap()
            .contact
            .is_none()
    );
    let impact = region
        .trace_sphere(1, start, Vec3::new(2., 2., -1.), 0.1)
        .unwrap()
        .contact
        .unwrap();
    assert!((impact.fraction - 0.45).abs() < 0.0002);
}

#[test]
fn first_stationary_frame_only_probes_existing_support_skin() {
    let shape = shape();
    for (wet, z, grounded) in [
        ([false; 4], 0.005, true),
        ([false; 4], 0.03, false),
        ([true; 4], 0., false),
    ] {
        let result = square(wet, false, false)
            .move_body(GeometryStep {
                was_grounded: false,
                ..step(&shape, Vec3::new(2., 2., z))
            })
            .unwrap();
        assert_eq!(result.grounded, grounded);
        let expected = if grounded { 0. } else { z };
        assert!((result.position.z - expected).abs() < 0.0002);
    }
}

#[test]
fn mobile_spawn_and_teleport_gate_ocean_before_state_publication() {
    let shore = square([true; 4], false, false);
    let ocean = square([true; 4], true, false);
    let spawn = || GeometrySpawn {
        cell: 1,
        position: Vec3::new(2., 2., 0.005),
        shape: shape().into(),
        capabilities: bace_motion::Capabilities {
            speed: 3.,
            jump_impulse: 3.,
        },
        heading: 0.,
        maximum_turn_rate: 3.,
    };
    assert!(Body::spawn_geometry(&ocean, spawn()).is_err());
    let mut body = Body::spawn_geometry(&shore, spawn()).unwrap();
    let before = body.accepted();
    let destination = Vec3::new(3., 3., 0.005);
    assert!(
        body.teleport_geometry(&ocean, 1, destination, 7, &[])
            .is_err()
    );
    assert_eq!(body.accepted(), before);
    body.teleport_geometry(&shore, 1, destination, 7, &[])
        .unwrap();
    assert_eq!(body.accepted().position(), destination);
}

#[test]
fn the_primary_sphere_selects_the_shore_corner_on_both_sides_of_a_step() {
    let region = square([true, false, false, false], false, false);
    let offset = CollisionShape::prepare(
        vec![CollisionSphere {
            center: Vec3::new(-1., 0., 0.35),
            radius: 0.35,
        }],
        0.5,
        1.2,
    )
    .unwrap();
    // The origin is already above the shallow corner. The sphere is
    // still in deep water until the next 20 cm of motion.
    let deep = region
        .move_body(step(&offset, Vec3::new(11.9, 2., 0.005)))
        .unwrap();
    assert!(deep.grounded);
    assert!((deep.position.z + 0.45).abs() < 0.0002);
    let shallow = region
        .move_body(GeometryStep {
            velocity: Vec3::new(2., 0., 0.),
            ..step(&offset, deep.position)
        })
        .unwrap();
    assert!(shallow.grounded);
    assert!((shallow.position.z + 0.1).abs() < 0.0002);
}
