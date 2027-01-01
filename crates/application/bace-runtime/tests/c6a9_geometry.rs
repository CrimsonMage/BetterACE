//! ACE 47edade3 PhysicsObj.cs 412–444 and PartArray.cs 236–248.
//! A stationary DAT setup supplies obstacles. Its own locomotion step heights
//! must never be applied to a body traversing the scene.
use bace_dat::{BspSphere, CollisionCylinder, CollisionSetup, ModelFrame};
use bace_geometry::Vec3;
use bace_physics::{CollisionShape, CollisionSphere, GeometryError, GeometryRegion};
use bace_runtime::{
    region_activation::{RegionAssetManifest, VerifiedRegionAssets},
    region_geometry::prepare_static_object,
    world_admission::prepare_collision_shape,
};
use std::{collections::BTreeMap, path::PathBuf};

#[test]
fn static_cylinders_keep_primitive_checks_and_moving_steps_remain_bounded() {
    let id = 0x0200_0001;
    let bound = BspSphere {
        origin: [0.0; 3],
        radius: 24.0,
    };
    let mut setup = CollisionSetup {
        id,
        flags: 0,
        parts: vec![],
        parents: None,
        default_scales: None,
        holding_locations: BTreeMap::new(),
        connection_points: BTreeMap::new(),
        placements: BTreeMap::new(),
        cylinders: vec![CollisionCylinder {
            origin: [0.0; 3],
            radius: 3.0,
            height: 48.0,
        }],
        spheres: vec![],
        height: 48.0,
        radius: 3.0,
        step_up_height: 19.21,
        step_down_height: 19.21,
        sorting_sphere: bound.clone(),
        selection_sphere: bound,
        lights: BTreeMap::new(),
        default_animation: 0,
        default_script: 0,
        default_motion_table: 0,
        default_sound_table: 0,
        default_script_table: 0,
    };
    let prepare = |setup| {
        prepare_static_object(
            id,
            &ModelFrame {
                origin: [1., 2., 3.],
                rotation: [1., 0., 0., 0.],
            },
            &BTreeMap::new(),
            &BTreeMap::from([(id, setup)]),
        )
    };
    assert!(prepare_collision_shape(&setup, 1.0).is_err());
    let object = prepare(setup.clone()).unwrap();
    assert_eq!(object.primitives.len(), 1);
    let primitive = object.primitives[0];
    assert_eq!(primitive.sphere.center, Vec3::new(1., 2., 3.));
    assert_eq!(primitive.sphere.radius, 3.);
    assert_eq!(primitive.cylinder_height, Some(48.));
    setup.cylinders[0].radius = -1.;
    assert!(prepare(setup.clone()).is_err());
    setup.cylinders[0].radius = 3.;
    setup.step_down_height = f32::NAN;
    assert!(prepare(setup).is_err());
}

#[test]
#[ignore = "requires approved BACE_DAT_DIRECTORY"]
fn c6a9_preserves_both_stationary_cylinders_across_the_cell_edge() {
    let directory = PathBuf::from(std::env::var_os("BACE_DAT_DIRECTORY").unwrap());
    let mut assets = VerifiedRegionAssets::open(&RegionAssetManifest {
        portal: directory.join("client_portal.dat"),
        cell: directory.join("client_cell_1.dat"),
        portal_sha256: "dc6e500ba22e6b186db7171e3f3345238b6444c85d798adc85e550973b8d12e4".into(),
        cell_sha256: "6db0abf00fbceed62c3f1ee842ee7c1f423d732bed77a5b7c102ee89a52ab99e".into(),
        store: None,
    })
    .unwrap();
    let region = assets.prepare_geometry(0xc6a9).unwrap();
    verify_cylinders(&region);
}

fn verify_cylinders(region: &GeometryRegion) {
    // Setup 02000325. The first cylinder extends across x=120 into cell 27.
    let body = CollisionShape::prepare(
        vec![CollisionSphere {
            center: Vec3::ZERO,
            radius: 0.25,
        }],
        0.1,
        0.1,
    )
    .unwrap();
    for (cell, x, y) in [
        (0xc6a9_0027, 119., 158.62),
        (0xc6a9_002f, 120.57, 158.62),
        (0xc6a9_002f, 124.87, 156.71),
    ] {
        let inside = Vec3::new(x, y, 80.);
        let above = Vec3::new(x, y, 90.);
        assert_eq!(
            region.validate_placement(cell, inside, &body, &[], 0),
            Err(GeometryError::Invalid)
        );
        region
            .validate_placement(cell, above, &body, &[], 0)
            .unwrap();
        assert!(!region.segment_clear(cell, above, inside, None).unwrap());
        assert!(
            region
                .segment_clear(cell, above, above + Vec3::new(0., 0., 1.), None)
                .unwrap()
        );
    }
}
