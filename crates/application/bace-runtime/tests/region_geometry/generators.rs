use super::approved_e74e_request;

#[test]
#[ignore = "requires approved DATs and accepted full native pack"]
fn missing_generator_children_keep_slots_through_geometry_preparation() {
    let (mut assets, mut request) = approved_e74e_request();
    for (block, expected) in [
        (0x00b7, &[39896][..]),
        (0x00b8, &[39897]),
        (0x00b9, &[39895]),
        (0x8765, &[71372, 71375]),
        (0x8966, &[71372, 71375]),
        (0x00a3, &[]),
        (0x00d5, &[]),
        (0x00db, &[]),
        (0x00e9, &[]),
        (0x1a73, &[]),
        (0xc6a9, &[]),
    ] {
        request.landblock = block;
        let region = assets
            .prepare(&request)
            .unwrap_or_else(|e| panic!("{block:04x}: {e}"));
        for (id, shape) in &region.physical {
            shape
                .as_ref()
                .unwrap_or_else(|e| panic!("{block:04x} shape {id}: {e}"));
        }
        for (id, creature) in &region.creatures {
            creature
                .as_ref()
                .unwrap_or_else(|e| panic!("{block:04x} creature {id}: {e}"));
        }
        if expected.is_empty() {
            continue;
        }
        let encounters = region
            .content
            .encounters
            .iter()
            .enumerate()
            .map(|(n, row)| (row.source.id, bace_types::EntityId(0x80000000 + n as u32)))
            .collect();
        let prepared = region
            .prepare_generator_admission(&encounters, Default::default())
            .unwrap_or_else(|e| panic!("{block:04x}: {e}"));
        let profiles: std::collections::BTreeSet<_> = prepared
            .admission
            .definitions
            .iter()
            .flat_map(|d| d.profiles.iter().map(|p| p.weenie_class_id))
            .collect();
        for child in expected {
            assert!(
                profiles.contains(child),
                "{block:04x} missing slot {child}, held {:?}",
                prepared.held
            );
            assert!(!region.physical.contains_key(child));
        }
    }
}

#[test]
#[ignore = "requires approved DATs and accepted full native pack"]
fn imprisoned_monougas_keep_original_event_generator_positions() {
    let (mut assets, mut request) = approved_e74e_request();
    request.landblock = 0x1a73;
    let region = assets.prepare(&request).unwrap();
    for (generator, child, row, cell) in [
        (87344, 35748, 26517, 0x1a730124),
        (87347, 87348, 26523, 0x1a73019d),
        (87351, 87352, 26529, 0x1a7301b7),
    ] {
        let source = &region.content.templates[&generator].properties.generators[0];
        assert_eq!(
            (
                source.weenie_class_id,
                source.database_record_id,
                source.obj_cell_id
            ),
            (child, row, Some(cell))
        );
        let position = bace_geometry::Vec3::new(
            source.origin_x.unwrap(),
            source.origin_y.unwrap(),
            source.origin_z.unwrap(),
        );
        let creature = region.creatures[&child].as_ref().unwrap();
        let shape = &creature.geometry.shape;
        assert_eq!(shape.spheres().len(), 2);
        assert_eq!(shape.spheres()[0].radius, 3.5);
        assert!((shape.step_down - 13.825).abs() < 0.001);
        region
            .geometry
            .validate_placement(cell, position, shape, &[], 0)
            .unwrap();
    }
}
