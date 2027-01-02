use bace_geometry::Vec3;
use bace_motion::*;
fn profile() -> LocomotionProfile {
    let zero = MotionPhysics {
        velocity: Vec3::ZERO,
        omega: Vec3::ZERO,
    };
    LocomotionProfile {
        style: 0x8000003d,
        ready: zero,
        walk: MotionPhysics {
            velocity: Vec3::new(0., 1., 0.),
            ..zero
        },
        run: MotionPhysics {
            velocity: Vec3::new(0., 2., 0.),
            ..zero
        },
        sidestep: MotionPhysics {
            velocity: Vec3::new(1., 0., 0.),
            ..zero
        },
        turn: MotionPhysics {
            omega: Vec3::new(0., 0., 1.),
            ..zero
        },
    }
}
#[test]
fn original_motioninterp_vectors_cover_independent_holdkeys_signed_axes_and_run_rates() {
    let mut count = 0;
    for line in include_str!("fixtures/physical_locomotion.csv")
        .lines()
        .filter(|l| !l.starts_with('#'))
    {
        let row: Vec<_> = line.split(',').collect();
        let n = |i: usize| row[i].parse::<u32>().unwrap();
        let f = |i: usize| row[i].parse::<f32>().unwrap();
        let mut raw = RawLocomotion {
            current_hold: n(1),
            forward: (0x41000003, 0, 1.),
            sidestep: (0, 0, 1.),
            turn: (0, 0, 1.),
        };
        let value = (n(3), n(2), f(4));
        match n(0) {
            0 => raw.forward = value,
            1 => raw.sidestep = value,
            _ => raw.turn = value,
        };
        let drive = profile()
            .interpret_axes(interpret_raw_controls(raw).unwrap(), f(5))
            .unwrap();
        let (actual_command, actual_speed) = match n(0) {
            0 => (drive.forward_motion, drive.forward_rate),
            1 => (0x6500000f, drive.side_rate),
            _ => (0x6500000d, drive.turn_rate),
        };
        assert_eq!(actual_command, n(6));
        assert_eq!(actual_speed.to_bits(), f(7).to_bits(), "{line}");
        count += 1;
    }
    assert_eq!(count, 432);
}
#[test]
fn explicit_axis_override_is_not_replaced_by_current_run_key() {
    let raw = RawLocomotion {
        current_hold: 2,
        forward: (0x45000005, 1, 1.),
        sidestep: (0x65000010, 2, 1.),
        turn: (0x6500000e, 0, 1.),
    };
    let drive = profile()
        .interpret_axes(interpret_raw_controls(raw).unwrap(), 2.5)
        .unwrap();
    assert_eq!(drive.forward_motion, 0x45000005);
    assert_eq!(drive.forward_rate, 1.);
    assert_eq!(drive.side_rate, -3.);
    assert_eq!(drive.turn_rate, -1.5);
    for bad in [f32::NAN, f32::INFINITY, -1.0001, 1.0001] {
        assert!(
            interpret_raw_controls(RawLocomotion {
                forward: (0x45000005, 0, bad),
                ..raw
            })
            .is_err()
        );
    }
    for command in [0x44000007, 0x10000063, 0x80000049, 0x4000001e] {
        assert!(
            interpret_raw_controls(RawLocomotion {
                forward: (command, 0, 1.),
                ..raw
            })
            .is_err()
        );
    }
    assert!(
        interpret_raw_controls(RawLocomotion {
            current_hold: 3,
            ..raw
        })
        .is_err()
    );
}

// Vitaeum a8b6e6cf2 live_movement/jump.rs:280–388,421–485 and
// ACE 47edade3 MotionInterp.get_state_velocity. The fixture uses
// intentionally different grounded DAT velocities (walk 1, run 2).
#[test]
fn jump_takes_interpreted_axes_and_caps_the_combined_vector_before_yaw() {
    let neutral = RawLocomotion {
        current_hold: 1,
        forward: (0x4100_0003, 0, 1.),
        sidestep: (0, 0, 1.),
        turn: (0, 0, 1.),
    };
    let jump = |raw, rate, cap, yaw| {
        profile()
            .interpret_axes(interpret_raw_controls(raw).unwrap(), rate)
            .unwrap()
            .jump_planar_velocity(cap, yaw)
    };
    let forward = RawLocomotion {
        forward: (0x4500_0005, 0, 1.),
        ..neutral
    };
    let run = RawLocomotion {
        current_hold: 2,
        ..forward
    };
    let backward = RawLocomotion {
        forward: (0x4500_0006, 0, 1.),
        ..neutral
    };
    let turn = RawLocomotion {
        turn: (0x6500_000d, 0, 1.),
        ..neutral
    };
    let close = |actual: Vec3, expected: Vec3| {
        assert!(
            (actual - expected).length_squared() < 1e-9,
            "{actual:?} vs {expected:?}"
        );
    };
    for still in [neutral, turn] {
        assert_eq!(jump(still, 4.5, 4.5, 1.), Vec3::ZERO);
    }
    close(jump(forward, 1., 1., 0.), Vec3::new(0., 3.12, 0.));
    close(jump(backward, 1., 1., 0.), Vec3::new(0., -2.028, 0.));
    close(
        jump(run, 1.5, 1.5, std::f32::consts::FRAC_PI_2),
        Vec3::new(-6., 0., 0.),
    );
    close(jump(run, 4.5, 1., 0.), Vec3::new(0., 4., 0.));
    for (side, expected) in [(0x6500_000f, 3.75), (0x6500_0010, -3.75)] {
        let strafe = RawLocomotion {
            sidestep: (side, 2, 1.),
            ..neutral
        };
        close(jump(strafe, 4.5, 4.5, 0.), Vec3::new(expected, 0., 0.));
        let diagonal = RawLocomotion {
            sidestep: strafe.sidestep,
            ..run
        };
        let launch = jump(diagonal, 4.5, 4.5, 0.);
        assert!((launch.x.hypot(launch.y) - 18.).abs() < 1e-5);
        assert!((launch.x / launch.y - expected / 18.).abs() < 1e-5);
    }
}

// Indexed retail CMotionTable::is_allowed and GetObjectSequence (da50a013,
// lines 202–223 and 407–470) check a Ready-only cycle before the modifier.
#[test]
fn sidestep_cycle_replaces_only_the_pure_lateral_modifier_and_has_its_own_phase() {
    let cycle = |rate, frames| {
        RootCycle::prepare(vec![RootSegment {
            low: 0,
            high: -1,
            frame_count: 4,
            framerate: rate,
            frames,
        }])
        .unwrap()
    };
    let ready = cycle(30., vec![]);
    let mut model = AnimatedLocomotion {
        profile: profile(),
        ready: ready.clone(),
        walk: ready.clone(),
        run: ready,
        rest: Default::default(),
        sidestep: Some(cycle(
            -30.,
            [-0.01, -0.02, -0.04, -0.08]
                .map(|x| RootFrame {
                    translation: Vec3::new(x, 0., 0.),
                    heading: 0.,
                })
                .into(),
        )),
    };
    let drive = |forward, sidestep| {
        profile()
            .interpret_axes(
                LocomotionAxes {
                    forward,
                    sidestep,
                    ..Default::default()
                },
                1.,
            )
            .unwrap()
    };
    let step = 1. / 30.;
    let mut cursor = RootCursor::default();
    let side = drive(0., 1.);
    let idle = drive(0., 0.);
    let mut sample = |model: &AnimatedLocomotion, drive| {
        model.advance(&mut cursor, step, drive).unwrap().translation
    };
    assert_eq!(sample(&model, idle), Vec3::ZERO);
    assert_eq!(sample(&model, side), Vec3::new(0.08, 0., 0.));
    assert_eq!(sample(&model, side), Vec3::new(0.04, 0., 0.));
    assert_eq!(sample(&model, idle), Vec3::ZERO);
    assert_eq!(sample(&model, side), Vec3::new(0.08, 0., 0.));
    assert_eq!(sample(&model, drive(0., -1.)), Vec3::new(-0.01, 0., 0.));
    let diagonal = drive(1., 1.);
    assert_eq!(sample(&model, diagonal), diagonal.local_velocity * step);
    model.sidestep = None;
    assert_eq!(sample(&model, side), side.local_velocity * step);
}
