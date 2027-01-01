//! Vitaeum a8b6e6cf2 terrain_surface.rs, classify_cell_water and
//! classify_block_water. Test DAT words through the real block preparation.
use super::{Landblock, RegionLand};
use bace_geometry::Vec3;
use bace_physics::{CollisionShape, CollisionSphere, GeometryError, GeometryRegion, GeometryStep};
use bace_runtime::region_geometry::terrain_cells;

const WET: u16 = 16 << 2;
fn block(id: u16, terrain: [u16; 81]) -> GeometryRegion {
    let land = RegionLand {
        region_number: 0,
        version: 0,
        name: String::new(),
        block_length: 255,
        block_width: 255,
        square_length: 24.,
        landblock_length: 8,
        vertices_per_cell: 1,
        maximum_object_height: 100.,
        sky_height: 1000.,
        road_width: 1.,
        heights: [0.; 256],
    };
    let block = Landblock {
        id: u32::from(id) << 16 | 0xffff,
        has_objects: false,
        terrain,
        heights: [0; 81],
    };
    GeometryRegion::prepare(terrain_cells(&block, &land).unwrap())
        .unwrap()
        .with_landblock_metric(24., 8)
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

fn step(shape: &CollisionShape) -> GeometryStep<'_> {
    GeometryStep {
        cell: 0x7d64_0001,
        position: Vec3::new(2., 2., 0.005),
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
fn terrain_bits_and_all_eighty_one_vertices_determine_admission_and_depth() {
    let shape = shape();
    for kind in [15, 21] {
        let region = block(0x7d64, [kind << 2; 81]);
        assert!(region.move_body(step(&shape)).unwrap().position.z.abs() < 0.0002);
    }
    for kind in 16..=20 {
        let mut terrain = [(kind << 2) | 0xff83; 81];
        let ocean = block(0x7d64, terrain);
        assert_eq!(ocean.move_body(step(&shape)), Err(GeometryError::Invalid));
        terrain[80] = 0;
        let coast = block(0x7d64, terrain);
        let admitted = coast.move_body(step(&shape)).unwrap();
        assert!((admitted.position.z + 0.9).abs() < 0.0002);
    }
}

#[test]
fn partial_water_samples_the_correct_corner_of_the_dat_lattice() {
    let shape = shape();
    let mut terrain = [0; 81];
    terrain[9] = WET;
    let region = block(0x7d64, terrain);
    for (x, y, depth) in [
        (22., 2., 0.45),
        (2., 22., 0.1),
        (22., 22., 0.1),
        (2., 2., 0.1),
    ] {
        let moved = region
            .move_body(GeometryStep {
                position: Vec3::new(x, y, 0.005),
                ..step(&shape)
            })
            .unwrap();
        assert!((moved.position.z + depth).abs() < 0.0002);
    }
}

#[test]
fn crossing_submerged_block_seams_observes_resident_water_classification() {
    let mut coast = [WET; 81];
    coast[40] = 0;
    let west = block(0x7d64, coast);
    let ocean = west
        .replace_landblock(0x7e64, &block(0x7e64, [WET; 81]))
        .unwrap();
    let mut shape = shape();
    let cross = |region: &GeometryRegion, shape: &CollisionShape| {
        region.move_body(GeometryStep {
            cell: 0x7d64_0039,
            position: Vec3::new(191.9, 8., -0.9),
            velocity: Vec3::new(2., 0., 0.),
            ..step(shape)
        })
    };
    assert_eq!(cross(&ocean, &shape), Err(GeometryError::Invalid));
    shape.set_ethereal(true);
    assert_eq!(cross(&ocean, &shape).unwrap().cell, 0x7e64_0001);
    shape.set_ethereal(false);
    let flight = ocean
        .trace_sphere(
            0x7d64_0039,
            Vec3::new(191.9, 8., 1.),
            Vec3::new(192.1, 8., 1.),
            0.1,
        )
        .unwrap();
    assert_eq!(flight.destination, 0x7e64_0001);
    assert!(flight.contact.is_none());
    let mixed = ocean
        .replace_landblock(0x7e64, &block(0x7e64, coast))
        .unwrap();
    let moved = cross(&mixed, &shape).unwrap();
    assert_eq!(moved.cell, 0x7e64_0001);
    assert!(moved.grounded);
    assert!((moved.position - Vec3::new(0.1, 8., -0.9)).length_squared() < 1e-7);
    let unloaded = mixed.without_landblock(0x7e64).unwrap();
    assert_eq!(cross(&unloaded, &shape), Err(GeometryError::MissingCell));
    assert_eq!(cross(&ocean, &shape), Err(GeometryError::Invalid));
}
