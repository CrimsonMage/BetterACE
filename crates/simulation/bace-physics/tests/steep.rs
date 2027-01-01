//! Synthetic counterpart to Vitaeum a8b6e6cf2
//! transition_insert/reported_slope_bounce_regression_tests.rs:117–168,
//! 226–291. AC uses Z up. The steep face runs along Y.
use bace_geometry::Vec3;
use bace_motion::{Capabilities, MotionIntent};
use bace_physics::{
    Body, CollisionFace, CollisionPlane, CollisionShape, CollisionSphere, GdlePolygon,
    GeometryCell, GeometryRegion, GeometrySpawn,
};
use std::sync::Arc;

fn strip(x0: f32, z0: f32, x1: f32, z1: f32) -> CollisionFace {
    CollisionFace {
        polygon: GdlePolygon::prepare(vec![
            Vec3::new(x0, -8., z0),
            Vec3::new(x1, -8., z1),
            Vec3::new(x1, 8., z1),
            Vec3::new(x0, 8., z0),
        ])
        .unwrap(),
        two_sided: true,
        object: None,
    }
}

fn room(faces: Vec<CollisionFace>) -> GeometryRegion {
    GeometryRegion::prepare(vec![GeometryCell {
        id: 1,
        terrain: false,
        restriction: None,
        solids: vec![],
        static_primitives: vec![],
        faces,
        boundary: vec![CollisionPlane {
            normal: Vec3::new(1., 0., 0.),
            distance: 8.,
        }],
        portals: vec![],
    }])
    .unwrap()
}

fn actor(region: &GeometryRegion, start: Vec3, speed: f32, step_up: f32) -> Body {
    let shape = CollisionShape::prepare(
        vec![CollisionSphere {
            center: Vec3::new(0., 0., 0.125),
            radius: 0.125,
        }],
        step_up,
        0.1,
    )
    .unwrap();
    Body::spawn_geometry(
        region,
        GeometrySpawn {
            cell: 1,
            position: start,
            shape: Arc::new(shape),
            capabilities: Capabilities {
                speed,
                jump_impulse: 3.,
            },
            heading: 0.,
            maximum_turn_rate: 1.,
        },
    )
    .unwrap()
}

fn step(body: &mut Body, region: &GeometryRegion) {
    body.step_geometry(region, 1, 7, &[]).unwrap();
}

#[test]
fn head_on_run_stops_and_oblique_run_keeps_the_cliff_tangent() {
    let region = room(vec![
        strip(-8., 0., 8., 0.),
        strip(2., 0., 6., 4. * 3_f32.sqrt()),
    ]);
    for lateral in [0., 0.75] {
        let mut body = actor(&region, Vec3::new(1.8, 0., 0.), 4., 0.);
        step(&mut body, &region);
        let run = MotionIntent::new(Vec3::new(1., lateral, 0.), false).unwrap();
        body.submit_intent(0, 1, run).unwrap();
        for _ in 0..24 {
            step(&mut body, &region);
            let state = body.accepted();
            assert!(state.grounded());
            assert!(state.position().z.abs() < 0.0002);
            assert!(state.velocity().z.abs() < 0.0002);
        }
        let end = body.accepted();
        // Sphere tangent to both the floor and the 60 degree slope.
        assert!((end.position().x - 1.927_831_2).abs() < 0.001);
        assert!(end.velocity().x.abs() < 0.0002);
        if lateral > 0. {
            assert!((end.position().y - 1.92).abs() < 0.001);
        } else {
            assert_eq!(end.position().y, 0.);
        }
    }
}

#[test]
fn initial_support_probe_and_clear_stair_trial_take_precedence_over_slide() {
    let region = room(vec![
        strip(-8., 0., 8., 0.),
        strip(2., 0., 2.08, 0.2),
        strip(2.08, 0.2, 8., 0.2),
    ]);
    let mut body = actor(&region, Vec3::new(1.84, 0., 0.005), 9., 0.25);
    step(&mut body, &region);
    assert!(body.accepted().grounded());
    assert!(body.accepted().position().z.abs() < 0.0002);
    let run = MotionIntent::new(Vec3::new(1., 0., 0.), false).unwrap();
    body.submit_intent(0, 1, run).unwrap();
    step(&mut body, &region);
    let end = body.accepted();
    assert!(end.grounded());
    assert!((end.position().x - 2.14).abs() < 0.001);
    assert!((end.position().z - 0.2).abs() < 0.001);
}

#[test]
fn airborne_body_slides_down_a_steep_face_without_gaining_walkable_contact() {
    // Vitaeum reported_roof_slide_regression_tests.rs:193–260.
    let region = room(vec![strip(-8., -16., 8., 16.)]);
    let mut body = actor(&region, Vec3::new(0., 0., 1.), 4., 0.);
    for _ in 0..30 {
        step(&mut body, &region);
        assert!(!body.accepted().grounded());
        assert!(body.accepted().velocity().z < 0.);
    }
    assert!(body.accepted().position().x < -0.25);
    assert!(body.accepted().position().z < 0.);
    assert!(body.authorize_jump(1.).is_err());
}
