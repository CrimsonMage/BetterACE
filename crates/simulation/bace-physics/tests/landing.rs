//! Grounded displacement and timer velocity use one swept body. Numerical
//! references are from Vitaeum a8b6e6cf2, transition_kinematics.rs:63–126,
//! 228–258 and landing_slide_tests.rs:165–175. ACE 47edade3
//! PhysicsObj.cs:1832–1860,2120–2140 also separates this velocity from
//! animation and clamps incoming velocity before applying acceleration.
use bace_geometry::Vec3;
use bace_motion::{
    AnimatedLocomotion, Capabilities, LocomotionAxes, LocomotionProfile, MotionPhysics, RootCycle,
    RootSegment,
};
use bace_physics::{
    Body, CollisionFace, CollisionPlane, CollisionShape, CollisionSphere, GdlePolygon,
    GeometryCell, GeometryRegion, GeometrySpawn,
};
use std::sync::Arc;

fn chamber(wall: bool) -> GeometryRegion {
    let face = |points| CollisionFace {
        polygon: GdlePolygon::prepare(points).unwrap(),
        two_sided: true,
        object: None,
    };
    let mut faces = vec![face(vec![
        Vec3::new(-50., -50., 0.),
        Vec3::new(50., -50., 0.),
        Vec3::new(50., 50., 0.),
        Vec3::new(-50., 50., 0.),
    ])];
    if wall {
        faces.push(face(vec![
            Vec3::new(-5., 6., 0.),
            Vec3::new(5., 6., 0.),
            Vec3::new(5., 6., 6.),
            Vec3::new(-5., 6., 6.),
        ]));
    }
    GeometryRegion::prepare(vec![GeometryCell {
        id: 1,
        terrain: false,
        restriction: None,
        solids: vec![],
        static_primitives: vec![],
        faces,
        boundary: vec![CollisionPlane {
            normal: Vec3::new(1., 0., 0.),
            distance: 50.,
        }],
        portals: vec![],
    }])
    .unwrap()
}

fn spawn(region: &GeometryRegion, z: f32, friction: Option<f64>) -> Body {
    let mut shape = CollisionShape::prepare(
        vec![CollisionSphere {
            center: Vec3::new(0., 0., 0.25),
            radius: 0.25,
        }],
        0.0,
        0.1,
    )
    .unwrap();
    if let Some(value) = friction {
        shape.set_friction(value);
        for invalid in [f64::NAN, f64::INFINITY, -0.1, 1.1] {
            shape.set_friction(invalid);
        }
    }
    Body::spawn_geometry(
        region,
        GeometrySpawn {
            cell: 1,
            position: Vec3::new(0., 0., z),
            shape: Arc::new(shape),
            capabilities: Capabilities {
                speed: 4.,
                jump_impulse: 3.,
            },
            heading: 0.,
            maximum_turn_rate: 1.,
        },
    )
    .unwrap()
}

fn locomotion() -> Arc<AnimatedLocomotion> {
    let cycle = RootCycle::prepare(vec![RootSegment {
        low: 0,
        high: 0,
        frame_count: 1,
        framerate: 0.,
        frames: vec![],
    }])
    .unwrap();
    let idle = MotionPhysics {
        velocity: Vec3::ZERO,
        omega: Vec3::ZERO,
    };
    Arc::new(AnimatedLocomotion {
        sidestep: None,
        profile: LocomotionProfile {
            style: 0x8000_003d,
            ready: idle,
            walk: idle,
            run: MotionPhysics {
                velocity: Vec3::new(0., 4., 0.),
                ..idle
            },
            sidestep: idle,
            turn: idle,
        },
        ready: cycle.clone(),
        walk: cycle.clone(),
        run: cycle,
        rest: Default::default(),
    })
}

fn step(body: &mut Body, region: &GeometryRegion) {
    assert_eq!(body.step_geometry(region, 1, 7, &[]).unwrap(), 1);
}

fn run(body: &mut Body, sequence: u32, rate: f32) {
    let axes = LocomotionAxes {
        forward: 1.,
        forward_run: true,
        ..Default::default()
    };
    body.submit_animated_axes(0, sequence, locomotion(), axes, rate, None)
        .unwrap();
}

fn release(body: &mut Body, sequence: u32) {
    body.submit_animated_axes(
        0,
        sequence,
        locomotion(),
        LocomotionAxes::default(),
        1.,
        None,
    )
    .unwrap();
}

fn touchdown(region: &GeometryRegion, rate: f32, held: bool, friction: Option<f64>) -> Body {
    let mut body = spawn(region, 0., friction);
    step(&mut body, region);
    run(&mut body, 1, rate);
    body.authorize_jump_command(0, 2, 2.).unwrap();
    step(&mut body, region);
    assert!(!body.accepted().grounded());
    if !held {
        release(&mut body, 3);
    }
    for _ in 0..60 {
        step(&mut body, region);
        if body.accepted().grounded() {
            return body;
        }
    }
    panic!("unbounded flight")
}

#[test]
fn released_jump_retains_reference_slide_then_stops() {
    let region = chamber(false);
    // The 4 m/s lane is the 30 Hz human run vector from the DAT audit.
    // The 18 m/s lane matches Vitaeum's planar jump regression.
    for (rate, ticks, distance) in [(1., 29, 1.192_155_4), (4.5, 44, 5.636)] {
        let mut body = touchdown(&region, rate, false, None);
        let start = body.accepted().position().y;
        assert!((body.accepted().velocity().y - rate * 4.).abs() < 0.001);
        for tick in 1..=ticks {
            step(&mut body, &region);
            assert!(body.accepted().grounded());
            assert_eq!(body.accepted().velocity() == Vec3::ZERO, tick == ticks);
        }
        let end = body.accepted().position();
        assert!(
            (end.y - start - distance).abs() < 0.002,
            "{start} -> {end:?}"
        );
        step(&mut body, &region);
        assert_eq!(body.accepted().position(), end);
    }
}

#[test]
fn held_animation_adds_displacement_without_recharging_slide() {
    let region = chamber(false);
    let mut held = touchdown(&region, 1., true, None);
    let mut idle = touchdown(&region, 1., false, None);
    for _ in 0..6 {
        step(&mut held, &region);
        step(&mut idle, &region);
        assert!((held.accepted().velocity().y - idle.accepted().velocity().y - 4.).abs() < 0.001);
    }
    release(&mut held, 3);
    step(&mut held, &region);
    step(&mut idle, &region);
    assert_eq!(held.accepted().velocity(), idle.accepted().velocity());
    assert!((held.accepted().position().y - idle.accepted().position().y - 0.8).abs() < 0.001);

    let mut walk = spawn(&region, 0., None);
    step(&mut walk, &region);
    run(&mut walk, 1, 1.);
    step(&mut walk, &region);
    release(&mut walk, 2);
    step(&mut walk, &region);
    assert_eq!(walk.accepted().velocity(), Vec3::ZERO);
}

#[test]
fn slide_is_swept_and_cannot_survive_teleport_or_reappear_after_a_wall() {
    let region = chamber(true);
    let mut body = touchdown(&region, 1., false, None);
    for _ in 0..10 {
        step(&mut body, &region);
        assert!(body.accepted().position().y <= 5.75);
    }
    assert!((body.accepted().position().y - 5.75).abs() < 0.001);
    assert_eq!(body.accepted().velocity(), Vec3::ZERO);
    let open = chamber(false);
    step(&mut body, &open);
    assert_eq!(body.accepted().velocity(), Vec3::ZERO);

    let mut body = touchdown(&open, 1., false, None);
    let mut control = touchdown(&open, 1., false, None);
    assert!(
        body.teleport_geometry(&open, 2, Vec3::ZERO, 7, &[])
            .is_err()
    );
    step(&mut body, &open);
    step(&mut control, &open);
    assert_eq!(body.accepted(), control.accepted());
    body.teleport_geometry(&open, 1, Vec3::ZERO, 7, &[])
        .unwrap();
    step(&mut body, &open);
    step(&mut body, &open);
    assert_eq!(body.accepted().position(), Vec3::ZERO);
    assert_eq!(body.accepted().velocity(), Vec3::ZERO);
}

#[test]
fn free_fall_updates_zero_speed_before_displacement_and_bounds_impact() {
    let region = chamber(false);
    let mut body = spawn(&region, 300., None);
    step(&mut body, &region);
    assert_eq!(body.accepted().position().z, 300.);
    assert!((body.accepted().velocity().z + 0.326_666_68).abs() < 0.00001);
    for _ in 1..180 {
        step(&mut body, &region);
    }
    // 50 m/s is the cap on the velocity entering the quantum. Gravity
    // has already updated the outgoing velocity by 9.8/30 m/s.
    assert!((body.accepted().velocity().z + 50.326_668).abs() < 0.0001);
    let mut landing = None;
    for _ in 0..120 {
        let (_, hit) = body
            .step_geometry_with_landing(&region, 1, 7, &[], &[], None)
            .unwrap();
        if let Some(hit) = hit {
            assert!(landing.replace(hit).is_none());
        }
    }
    assert!((127.0..130.0).contains(&landing.unwrap().drop_meters()));
    assert!(body.accepted().grounded());
    assert_eq!(body.accepted().velocity(), Vec3::ZERO);
}

#[test]
fn authored_friction_changes_momentum_without_changing_acceptance_of_controls() {
    let region = chamber(false);
    for (friction, expected) in [(0., 4.), (0.5, 2.), (1., 0.)] {
        let mut body = touchdown(&region, 1., false, Some(friction));
        for _ in 0..30 {
            step(&mut body, &region);
        }
        assert!((body.accepted().velocity().y - expected).abs() < 0.001);
        // A fresh stationary jump replaces the slide velocity.
        body.authorize_jump_command(0, 4, 1.).unwrap();
        step(&mut body, &region);
        assert_eq!(body.accepted().velocity().y, 0.);
        assert!(body.accepted().velocity().z > 0.);
    }
}

// Exercise the body transition used by bace-simulation/src/magic.rs
// when an action stops movement and the following gesture is rootless.
// The action cancels authored travel. Already accepted inertia must still
// match an ordinary release at every tick, including the final stop.
#[test]
fn zero_translation_action_after_touchdown_decays_like_released_run() {
    let region = chamber(false);
    let mut body = touchdown(&region, 1., true, None);
    let mut idle = touchdown(&region, 1., false, None);
    body.stop_motion();
    for _ in 0..40 {
        body.apply_motion_root(bace_motion::RootFrame {
            translation: Vec3::ZERO,
            heading: 0.,
        })
        .unwrap();
        step(&mut body, &region);
        step(&mut idle, &region);
        assert_eq!(body.accepted(), idle.accepted());
    }
    assert_eq!(body.accepted().velocity(), Vec3::ZERO);
}

fn translation_link() -> RootCycle {
    RootCycle::prepare(vec![RootSegment {
        low: 0,
        high: 3,
        frame_count: 4,
        framerate: 30.,
        frames: vec![
            bace_motion::RootFrame {
                translation: Vec3::new(0., 0.1, 0.),
                heading: 0.,
            };
            4
        ],
    }])
    .unwrap()
}

#[test]
fn manual_link_displacement_is_swept_and_cleared_on_takeover_or_jump() {
    let mut style = locomotion();
    let profile = Arc::make_mut(&mut style);
    profile.profile.run.velocity = Vec3::ZERO;
    let link = translation_link();
    profile.run = profile.run.clone().with_manual_entry(link.clone()).unwrap();
    profile.ready = profile.ready.clone().with_manual_entry(link).unwrap();
    let region = chamber(true);
    let run = LocomotionAxes {
        forward: 1.,
        forward_run: true,
        ..Default::default()
    };
    let start_stop = |y| {
        let mut body = spawn(&region, 0., None);
        body.teleport_geometry(&region, 1, Vec3::new(0., y, 0.), 7, &[])
            .unwrap();
        step(&mut body, &region);
        body.adopt_animated_style(style.clone(), true).unwrap();
        body.submit_animated_axes(1, 1, style.clone(), run, 1., None)
            .unwrap();
        step(&mut body, &region);
        body.submit_animated_axes(1, 2, style.clone(), Default::default(), 1., None)
            .unwrap();
        assert!(body.has_manual_translation());
        body
    };
    let mut blocked = start_stop(5.6);
    for _ in 0..10 {
        step(&mut blocked, &region);
    }
    assert!(!blocked.has_manual_translation());
    assert!(blocked.accepted().position().y <= 5.751);

    let mut charging = start_stop(0.);
    let y = charging.accepted().position().y;
    assert!((y - 0.1).abs() < 0.0001);
    charging.cancel_manual_link();
    assert!(!charging.has_manual_translation());
    for _ in 0..10 {
        step(&mut charging, &region);
    }
    assert_eq!(charging.accepted().position().y, y);
    let mut jumping = start_stop(0.);
    jumping.authorize_jump_command(1, 3, 1.).unwrap();
    for _ in 0..40 {
        step(&mut jumping, &region);
    }
    assert!(jumping.accepted().grounded());
    assert_eq!(jumping.accepted().position().y, y);
}

fn magic_landing() -> Arc<AnimatedLocomotion> {
    let mut model = locomotion();
    let profile = Arc::make_mut(&mut model);
    profile.profile.style = 0x8000_0049;
    profile.ready = profile
        .ready
        .clone()
        .with_landing_entry(translation_link())
        .unwrap();
    model
}

#[test]
fn standing_jump_lands_once_through_the_sweep_and_never_on_settle() {
    let region = chamber(true);
    let style = magic_landing();
    for y in [0., 5.6] {
        let mut body = spawn(&region, 2., None);
        body.adopt_animated_style(style.clone(), true).unwrap();
        for _ in 0..45 {
            step(&mut body, &region);
        }
        assert!(body.accepted().grounded());
        assert_eq!(body.accepted().position().y, 0.);
        body.teleport_geometry(&region, 1, Vec3::new(0., y, 0.), 7, &[])
            .unwrap();
        for _ in 0..10 {
            step(&mut body, &region);
        }
        assert_eq!(body.accepted().position().y, y);
        body.authorize_jump(1.).unwrap();
        for _ in 0..45 {
            step(&mut body, &region);
        }
        assert_eq!(body.accepted().position().y, y);
        body.authorize_jump_command(1, 1, 1.).unwrap();
        step(&mut body, &region);
        assert!(!body.accepted().grounded());
        for n in 2..=45 {
            assert!(body.authorize_jump_command(1, 1, 1.).is_err());
            body.submit_animated_axes(1, n, style.clone(), Default::default(), 1., None)
                .unwrap();
            step(&mut body, &region);
        }
        assert!(body.accepted().grounded());
        assert!(!body.has_manual_translation());
        assert!((body.accepted().position().y - (y + 0.3).min(5.75)).abs() < 0.001);
    }
}

#[test]
fn interrupted_standing_jump_cannot_resume_a_landing() {
    let region = chamber(false);
    let style = magic_landing();
    for after_contact in [false, true] {
        for interrupt in 0..5 {
            let mut body = spawn(&region, 0., None);
            body.adopt_animated_style(style.clone(), true).unwrap();
            step(&mut body, &region);
            body.authorize_jump_command(0, 1, 1.).unwrap();
            step(&mut body, &region);
            assert!(!body.accepted().grounded());
            if after_contact {
                for _ in 0..45 {
                    step(&mut body, &region);
                    if body.accepted().grounded() {
                        break;
                    }
                }
                assert!(body.has_manual_translation());
            }
            match interrupt {
                0 => body.cancel_manual_link(),
                1 => body.apply_motion_root(Default::default()).unwrap(),
                2 => {
                    body.adopt_animated_style(locomotion(), true).unwrap();
                    body.adopt_animated_style(style.clone(), true).unwrap();
                }
                3 => body
                    .teleport_geometry(&region, 1, Vec3::ZERO, 7, &[])
                    .unwrap(),
                _ => {
                    run(&mut body, 2, 1.);
                    release(&mut body, 3);
                }
            }
            for _ in 0..45 {
                step(&mut body, &region);
            }
            assert!(body.accepted().grounded());
            assert!(!body.has_manual_translation());
            assert_eq!(body.accepted().position().y, 0.);
        }
    }
}
