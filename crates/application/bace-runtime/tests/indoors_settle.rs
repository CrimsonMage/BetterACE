use bace_geometry::Vec3;
use bace_runtime::region_activation::{RegionAssetManifest, VerifiedRegionAssets};

fn retail_manifest() -> RegionAssetManifest {
    let dir = std::path::PathBuf::from(std::env::var_os("BACE_DAT_DIRECTORY").unwrap());
    RegionAssetManifest {
        portal: dir.join("client_portal.dat"),
        cell: dir.join("client_cell_1.dat"),
        portal_sha256: "dc6e500ba22e6b186db7171e3f3345238b6444c85d798adc85e550973b8d12e4".into(),
        cell_sha256: "6db0abf00fbceed62c3f1ee842ee7c1f423d732bed77a5b7c102ee89a52ab99e".into(),
        store: None,
    }
}

#[test]
#[ignore = "requires approved retail DATs"]
fn academy_region_merges_with_resident_landblocks_and_preserves_their_frames() {
    let mut assets = VerifiedRegionAssets::open(&retail_manifest()).unwrap();
    let preload = assets.prepare_geometry(0xe74e).unwrap();
    let starting_area = assets.prepare_geometry(0x7f03).unwrap();
    let academy = assets.prepare_geometry(0x8602).unwrap();
    let resident = preload
        .replace_landblock(0x7f03, &starting_area)
        .expect("admit the outdoor starting area");
    let resident = resident
        .replace_landblock(0x8602, &academy)
        .expect("admit Academy while both earlier regions are resident");
    let outdoor_cell = 0x7f03_0001;
    let academy_cell = 0x8602_026c;
    assert_eq!(
        resident.frame_offset(outdoor_cell, academy_cell).unwrap(),
        Vec3::new(7.0 * 192.0, -192.0, 0.0)
    );
    assert!(std::ptr::eq(
        preload.cell(0xe74e_0001).unwrap(),
        resident.cell(0xe74e_0001).unwrap()
    ));
    assert!(std::ptr::eq(
        starting_area.cell(outdoor_cell).unwrap(),
        resident.cell(outdoor_cell).unwrap()
    ));

    let after_eviction = resident.without_landblock(0xe74e).unwrap();
    assert!(after_eviction.cell(0xe74e_0001).is_none());
    assert_eq!(
        after_eviction.frame_offset(outdoor_cell, academy_cell),
        resident.frame_offset(outdoor_cell, academy_cell)
    );
}

#[test]
#[ignore = "requires approved retail DATs"]
fn tutorial_hall_stationary_pose_settles() {
    let manifest = retail_manifest();
    let mut assets = VerifiedRegionAssets::open(&manifest).unwrap();
    let geometry = assets.prepare_geometry(0x8602).unwrap();
    let mut portal = bace_dat::DatArchive::open(&manifest.portal).unwrap();
    let setup = bace_dat::CollisionSetup::decode(&portal.read(0x02000001).unwrap()).unwrap();
    let shape = bace_runtime::world_admission::prepare_collision_shape(&setup, 1.0).unwrap();
    let cell = 0x8602_01b6;
    // The rounded lip and beveled wall meet at this point. A vertical
    // support cast catches the wall before the walkable lip.
    let position = Vec3::new(22.99762, -40.01252, 0.351095);
    let mut body = bace_physics::Body::spawn_geometry(
        &geometry,
        bace_physics::GeometrySpawn {
            cell,
            position,
            shape,
            capabilities: bace_motion::Capabilities {
                speed: 3.0,
                jump_impulse: 3.0,
            },
            heading: 0.0,
            maximum_turn_rate: 3.0,
        },
    )
    .unwrap();
    for tick in 0..12 {
        let destination = body
            .step_geometry_with_access(&geometry, cell, 7, &[], &[], Some(2))
            .unwrap();
        assert_eq!(destination, cell);
        let accepted = body.accepted();
        assert!(accepted.grounded(), "tick {tick}: {accepted:?}");
        assert_eq!(accepted.velocity(), Vec3::ZERO, "tick {tick}");
        assert!((accepted.position() - position).length_squared() < 1e-8);
    }
}

#[test]
#[ignore = "requires approved retail DATs"]
fn retail_avatar_run_capability_comes_from_position_frames() {
    let manifest = retail_manifest();
    let locomotion = retail_avatar_locomotion(&manifest);
    // DAT 03000002 has 24 frames at 30 Hz with 3.2 m of forward displacement.
    assert!((locomotion.server_run_speed() - 4.0).abs() < 0.001);
}

fn retail_avatar_locomotion(
    manifest: &RegionAssetManifest,
) -> std::sync::Arc<bace_motion::AnimatedLocomotion> {
    retail_avatar_style(manifest, 0x8000_003d)
}

fn retail_avatar_style(
    manifest: &RegionAssetManifest,
    style: u32,
) -> std::sync::Arc<bace_motion::AnimatedLocomotion> {
    let mut portal = bace_dat::DatArchive::open(&manifest.portal).unwrap();
    let table = bace_dat::MotionTable::decode(&portal.read(0x0900_0001).unwrap()).unwrap();
    let mut animations = std::collections::BTreeMap::new();
    for motion in [0x4100_0003, 0x4500_0005, 0x4400_0007, 0x6500_000f] {
        let key = style.wrapping_shl(16) | (motion & 0x00ff_ffff);
        let cycle = &table.cycles[&key];
        assert_eq!(cycle.velocity, None);
        for segment in &cycle.animations {
            let animation =
                bace_dat::Animation::decode(&portal.read(segment.animation_id).unwrap()).unwrap();
            animations.insert(segment.animation_id, animation);
        }
    }
    for (source, destination) in [(3, 0x4400_0007), (7, 0x4100_0003), (0x15, 0x4100_0003)] {
        let key = style.wrapping_shl(16) | source;
        for segment in &table.links[&key][&destination].animations {
            let animation =
                bace_dat::Animation::decode(&portal.read(segment.animation_id).unwrap()).unwrap();
            animations.insert(segment.animation_id, animation);
        }
    }
    bace_runtime::world_admission::prepare_player_locomotion(&table, style, &animations, 1.0)
        .unwrap()
}

#[test]
#[ignore = "requires approved retail DATs"]
fn academy_run_and_turn_crosses_the_south_arch() {
    use bace_motion::{Capabilities, LocomotionAxes};
    use bace_physics::{Body, GeometrySpawn};

    let manifest = retail_manifest();
    let model = retail_avatar_locomotion(&manifest);
    let mut assets = VerifiedRegionAssets::open(&manifest).unwrap();
    let geometry = assets.prepare_geometry(0x8602).unwrap();
    let mut portal = bace_dat::DatArchive::open(&manifest.portal).unwrap();
    let setup = bace_dat::CollisionSetup::decode(&portal.read(0x0200_0001).unwrap()).unwrap();
    let shape = bace_runtime::world_admission::prepare_collision_shape(&setup, 1.0).unwrap();
    // All 81 DAT vertices above the Academy are ocean. Only the outdoor
    // terrain is closed. The hall, its south arch and the exit cell are live.
    let mut cells = bace_dat::DatArchive::open(&manifest.cell).unwrap();
    let block = bace_dat::Landblock::decode(&cells.read(0x8602_ffff).unwrap()).unwrap();
    assert!(
        block
            .terrain
            .iter()
            .all(|word| (16..=20).contains(&((word >> 2) & 31)))
    );
    let sea = 0x8602_0001;
    let mut surface = Vec3::new(8., 10., 0.);
    surface.z = geometry.ground_at(sea, surface).unwrap().0 + 0.005;
    geometry
        .validate_placement(sea, surface, &shape, &[], 7)
        .unwrap();
    assert_eq!(
        geometry.move_body(bace_physics::GeometryStep {
            cell: sea,
            position: surface,
            velocity: Vec3::new(0., 4., 0.),
            seconds: bace_physics::STEP_SECONDS,
            shape: &shape,
            dynamics: &[],
            ignore: 7,
            was_grounded: true,
            player_status: Some(2),
            allowed_restrictions: &[],
        }),
        Err(bace_physics::GeometryError::Invalid)
    );
    let mut cell = 0x8602_01b0;
    let heading = std::f32::consts::PI;
    let mut body = Body::spawn_geometry(
        &geometry,
        GeometrySpawn {
            cell,
            position: Vec3::new(21.7, -22.0, 0.005),
            shape,
            capabilities: Capabilities {
                speed: 4.0,
                jump_impulse: 3.0,
            },
            heading,
            maximum_turn_rate: 3.0,
        },
    )
    .unwrap();
    let mut controls = LocomotionAxes {
        forward: 1.0,
        forward_run: true,
        turn: -model.profile.turn.omega.z.signum(),
        ..LocomotionAxes::default()
    };
    body.submit_animated_axes(0, 1, model.clone(), controls, 1.5, Some(heading))
        .unwrap();
    for _ in 0..5 {
        cell = body
            .step_geometry_with_access(&geometry, cell, 7, &[], &[], Some(2))
            .unwrap();
    }
    let after_turn = body.accepted();
    assert!(after_turn.heading_radians() < heading);
    assert!(after_turn.position().y < -22.5);
    assert!(after_turn.position().x < 21.7);

    controls.turn = 0.0;
    let released_heading = 2.5;
    body.submit_animated_axes(0, 2, model, controls, 1.5, Some(released_heading))
        .unwrap();
    for _ in 0..24 {
        cell = body
            .step_geometry_with_access(&geometry, cell, 7, &[], &[], Some(2))
            .unwrap();
        if cell == 0x8602_01b1 {
            break;
        }
    }
    let outside = body.accepted();
    assert_eq!(cell, 0x8602_01b1, "{outside:?}");
    assert_eq!(outside.heading_radians(), released_heading);
    assert!(outside.grounded());
    assert_eq!(outside.epoch(), 0);
    assert!(
        body.teleport_geometry(&geometry, sea, surface, 7, &[])
            .is_err()
    );
    assert_eq!(body.accepted(), outside);
    body.teleport_geometry(
        &geometry,
        0x8602_01b0,
        Vec3::new(21.7, -22.0, 0.005),
        7,
        &[],
    )
    .unwrap();
    assert_eq!(body.accepted().epoch(), 1);
}

fn flat_jump_geometry(
    manifest: &RegionAssetManifest,
) -> (
    bace_physics::GeometryRegion,
    std::sync::Arc<bace_physics::CollisionShape>,
    Vec3,
) {
    use bace_physics::GeometryRegion;

    let mut portal = bace_dat::DatArchive::open(&manifest.portal).unwrap();
    let setup = bace_dat::CollisionSetup::decode(&portal.read(0x0200_0001).unwrap()).unwrap();
    let shape = bace_runtime::world_admission::prepare_collision_shape(&setup, 1.0).unwrap();
    let land = bace_dat::RegionLand::decode_prefix(&portal.read(0x1300_0000).unwrap()).unwrap();
    let flat = bace_dat::Landblock {
        id: 0x7d64_ffff,
        has_objects: false,
        terrain: [0; 81],
        heights: [10; 81],
    };
    let geometry = GeometryRegion::prepare(
        bace_runtime::region_geometry::terrain_cells(&flat, &land).unwrap(),
    )
    .unwrap();
    (geometry, shape, Vec3::new(8., 3., land.heights[10] + 0.005))
}

// The human RunForward cycle has 24 frames. At rate 1.5 a 30 Hz
// simulation advances alternating counts of root frames per tick. Sample
// two full cycles of release times against Vitaeum a8b6e6cf2
// live_movement/jump.rs:143–170 with the corresponding interpreted rates.
#[test]
#[ignore = "requires approved retail DATs"]
fn human_jump_speed_and_range_are_independent_of_release_frame() {
    use bace_motion::{Capabilities, LocomotionAxes};
    use bace_physics::{Body, GeometrySpawn};

    let manifest = retail_manifest();
    let model = retail_avatar_locomotion(&manifest);
    let (geometry, shape, position) = flat_jump_geometry(&manifest);
    let cell = 0x7d64_0001;
    let step = |body: &mut Body| {
        assert_eq!(
            body.step_geometry_with_access(&geometry, cell, 7, &[], &[], Some(2))
                .unwrap(),
            cell
        );
    };

    for (forward, sidestep, run, rate, expected_speed) in [
        (1., 0., true, 1., 4.),
        (1., 0., true, 1.5, 6.),
        (1., 0., false, 1., 3.12),
        (1., 1., true, 1.5, 6.),
        (0., 1., true, 1.5, 2.34),
    ] {
        let controls = LocomotionAxes {
            forward,
            sidestep,
            forward_run: run,
            sidestep_run: run,
            ..Default::default()
        };
        let mut range = None;
        for phase in 0..48 {
            let mut body = Body::spawn_geometry(
                &geometry,
                GeometrySpawn {
                    cell,
                    position,
                    shape: shape.clone(),
                    capabilities: Capabilities {
                        speed: 4.,
                        jump_impulse: 3.,
                    },
                    heading: 0.,
                    maximum_turn_rate: 3.,
                },
            )
            .unwrap();
            for _ in 0..8 {
                step(&mut body);
            }
            body.submit_animated_axes(0, 1, model.clone(), controls, rate, Some(0.))
                .unwrap();
            for _ in 0..phase {
                step(&mut body);
            }
            let start = body.accepted().position();
            body.authorize_jump_command(0, 2, 2.).unwrap();
            step(&mut body);
            assert!(!body.accepted().grounded());
            let launch = body.accepted().velocity();
            assert!(
                (launch.x.hypot(launch.y) - expected_speed).abs() < 0.0001,
                "phase {phase}, {controls:?}, rate {rate}: {launch:?}"
            );
            body.submit_animated_axes(
                0,
                3,
                model.clone(),
                LocomotionAxes::default(),
                rate,
                Some(0.),
            )
            .unwrap();
            for _ in 0..60 {
                if body.accepted().grounded() {
                    break;
                }
                step(&mut body);
            }
            assert!(body.accepted().grounded());
            let delta = body.accepted().position() - start;
            let traveled = delta.x.hypot(delta.y);
            let first = *range.get_or_insert(traveled);
            assert!(
                traveled > expected_speed && (traveled - first).abs() < 0.001,
                "phase {phase}, {controls:?}, rate {rate}: {traveled} vs {first}"
            );
        }
    }
}

// NonCombat displacements independently observed on the Academy route using
// the retail client. Compare at the corresponding source frames, independent
// of the time between network samples. Magic uses a different, asymmetric
// cycle (0x0300076a), so reversing direction must also reverse frame order.
#[test]
#[ignore = "requires approved retail DATs"]
fn retail_sidestep_displacement_uses_stance_frames_and_keeps_jump_speed() {
    use bace_motion::{LocomotionAxes, RootCursor};

    let manifest = retail_manifest();
    let noncombat = retail_avatar_locomotion(&manifest);
    let magic = retail_avatar_style(&manifest, 0x8000_0049);
    let sample = |model: &bace_motion::AnimatedLocomotion, direction: f32, cases: &[(u32, f32)]| {
        let controls = LocomotionAxes {
            sidestep: direction,
            sidestep_run: true,
            ..Default::default()
        };
        // Unit signed rate isolates one source frame per 30 Hz tick.
        let drive = model.profile.interpret_axes(controls, 0.801_282_1).unwrap();
        assert_eq!(drive.side_rate, direction);
        let mut cursor = RootCursor::default();
        let mut position = Vec3::ZERO;
        let mut elapsed = 0;
        for &(ticks, expected) in cases {
            for _ in elapsed..ticks {
                position = position
                    + model
                        .advance(&mut cursor, 1. / 30., drive)
                        .unwrap()
                        .translation;
            }
            elapsed = ticks;
            assert!(
                (position - Vec3::new(expected, 0., 0.)).length_squared() < 1e-9,
                "frame {elapsed}: {position:?} expected {expected}"
            );
        }
        assert_eq!(
            drive.jump_planar_velocity(1., 0.),
            Vec3::new(1.25 * direction, 0., 0.)
        );
    };
    sample(
        &noncombat,
        -1.,
        &[
            (15, -0.648),
            (60, -2.352),
            (75, -3.),
            (81, -3.145152),
            (112, -4.470016),
        ],
    );
    sample(&noncombat, 1., &[(25, 1.), (60, 2.352)]);
    sample(&magic, -1., &[(1, -0.00316875), (10, -0.2437496)]);
    sample(&magic, 1., &[(1, 0.0340437), (10, 0.4062498), (20, 0.65)]);
}

// Indexed retail CMotionTable.cpp:407–479, 568–575 and CSequence.cpp:824–860.
// Academy replay reference distances in the starting local frame. Use
// equivalent frame counts to avoid asserting packet interarrival times.
#[test]
#[ignore = "requires approved retail DATs"]
fn retail_run_links_match_academy_launch_and_short_magic_press() {
    use bace_motion::{AnimatedLocomotion, LocomotionAxes, RootCursor};
    let manifest = retail_manifest();
    let run_and_release = |model: &AnimatedLocomotion, rate: f32, held: usize| {
        let ready = model
            .profile
            .interpret_axes(Default::default(), rate)
            .unwrap();
        let run = model
            .profile
            .interpret_axes(
                LocomotionAxes {
                    forward: 1.,
                    forward_run: true,
                    ..Default::default()
                },
                rate,
            )
            .unwrap();
        let mut cursor = model.manual_cursor(RootCursor::default(), ready, run);
        let mut position = Vec3::ZERO;
        for _ in 0..held {
            cursor = model.manual_cursor(cursor, run, run);
            position = position
                + model
                    .advance(&mut cursor, 1. / 30., run)
                    .unwrap()
                    .translation;
        }
        let at_release = position;
        cursor = model.manual_cursor(cursor, run, ready);
        assert!(cursor.in_manual_link());
        for _ in 0..32 {
            cursor = model.manual_cursor(cursor, ready, ready);
            position = position
                + model
                    .advance(&mut cursor, 1. / 30., ready)
                    .unwrap()
                    .translation;
        }
        assert!(!cursor.in_manual_link());
        (at_release, position)
    };
    let (start, stop) = run_and_release(&retail_avatar_locomotion(&manifest), 1.5, 32);
    assert!((start.y - 5.83293).abs() < 0.0001, "{start:?}");
    assert!((stop.y - start.y - 0.788439).abs() < 0.0001, "{stop:?}");

    // Magic release occurs within the second launch clip. Retail retains
    // the two start clips, replaces the cyclic tail and appends both stops.
    let (start, stop) = run_and_release(&retail_avatar_style(&manifest, 0x8000_0049), 1.3, 12);
    assert!(
        (start.x + 0.14).abs() < 0.0001 && (start.y - 0.301684).abs() < 0.0001,
        "{start:?}"
    );
    assert!(
        (stop.x - 0.00392).abs() < 0.0001 && (stop.y - 1.687245).abs() < 0.0001,
        "{stop:?}"
    );
}

// Retail da50a013 CPhysicsObj::OnWalkable, CMotionInterp::HitGround and
// CSequence.cpp:824–856,980–990. Falling→Ready starts its second clip by
// applying the first position frame, then crosses that frame normally.
// All three Academy standing jumps gave the same final local displacement.
#[test]
#[ignore = "requires approved retail DATs"]
fn retail_magic_landing_matches_standing_jump_and_skips_run_stop() {
    use bace_motion::Capabilities;
    use bace_physics::{Body, GeometrySpawn};
    let manifest = retail_manifest();
    let (geometry, shape, position) = flat_jump_geometry(&manifest);
    let cell = 0x7d64_0001;
    let yaw = 2.45_f32;
    let (sin, cos) = yaw.sin_cos();
    let step = |body: &mut Body| {
        body.step_geometry_with_access(&geometry, cell, 7, &[], &[], Some(2))
            .unwrap();
    };
    for style in [0x8000_003d, 0x8000_0049] {
        let model = retail_avatar_style(&manifest, style);
        let mut body = Body::spawn_geometry(
            &geometry,
            GeometrySpawn {
                cell,
                position,
                shape: shape.clone(),
                capabilities: Capabilities {
                    speed: 4.,
                    jump_impulse: 3.,
                },
                heading: yaw,
                maximum_turn_rate: 3.,
            },
        )
        .unwrap();
        body.adopt_animated_style(model, true).unwrap();
        for _ in 0..40 {
            step(&mut body);
        }
        let start = body.accepted().position();
        assert!((start.x - position.x).hypot(start.y - position.y) < 0.0001);
        body.authorize_jump_command(0, 1, 0.407).unwrap();
        step(&mut body);
        assert!(!body.accepted().grounded());
        for _ in 0..60 {
            if body.accepted().grounded() {
                break;
            }
            step(&mut body);
        }
        assert!(body.accepted().grounded());
        let mut elapsed = 0;
        for (tick, local) in [
            (0, 0.),
            (15, 0.),
            (16, 0.00392),
            (17, 0.03416),
            (18, 0.09464),
            (19, 0.14),
            (20, 0.14392),
            (65, 0.14392),
        ] {
            for _ in elapsed..tick {
                step(&mut body);
            }
            elapsed = tick;
            let scale = if style == 0x8000_0049 { local } else { 0. };
            let expected = Vec3::new((cos - sin) * scale, (sin + cos) * scale, 0.);
            let delta = body.accepted().position() - start;
            assert!(
                (delta - expected).length_squared() < 1e-8,
                "style {style:x} landing tick {tick}: {delta:?} expected {expected:?}"
            );
        }
        assert!(!body.has_manual_translation());
    }
}
