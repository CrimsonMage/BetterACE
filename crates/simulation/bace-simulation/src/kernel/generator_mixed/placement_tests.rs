use super::*;
use bace_geometry::Vec3;
use bace_physics::{CollisionFace, GdlePolygon, GeometryRegion};

#[test]
fn ace_radial_search_keeps_mixed_roots_and_publishes_their_actual_positions() {
    // ACE 47edade3 Transition.FindPlacementPos:336–424. For r=.5 the
    // first eight samples at .5m overlap. The next ring begins 1m north.
    // The third actor's first three 1m samples also hit the second actor.
    let (mut k, key, shape) = setup_destination(false, 64);
    let roots = vec![item(100, shape.clone()), npc(101), item(102, shape)];
    let receipt = k.admit_generated_mixed_trees(key, roots).unwrap();
    assert!(receipt.failed_roots.is_empty());
    assert_eq!(receipt.roots.len(), 3);
    let expected = [
        Vec3::new(10., 10., 0.),
        Vec3::new(10., 11., 0.),
        Vec3::new(10.974928, 10.222521, 0.),
    ];
    for (id, point) in receipt.roots.iter().zip(expected) {
        let state = k.world.body(*id).unwrap().accepted();
        assert!((state.position() - point).length_squared() < 1e-9);
        let Some(crate::GeneratorWorldEvent::Spawned {
            entity, location, ..
        }) = k.take_generator_event()
        else {
            panic!("expected generator birth")
        };
        assert_eq!(entity, *id);
        assert_eq!(location.cell, 0x12340100);
        let p = state.position();
        assert_eq!(location.origin, [p.x, p.y, p.z]);
    }
}

#[test]
fn placement_cannot_slide_through_a_wall_or_repair_a_bad_origin() {
    for distance in [0.4, 0.75] {
        let (mut k, key, shape) = setup_destination(false, 64);
        let mut cell = k
            .world
            .geometry()
            .unwrap()
            .cell(0x12340100)
            .unwrap()
            .clone();
        // The first case intersects the authored spawn. In the second case
        // only the original actor fits, with plenty of room beyond the walls.
        for axis in [Vec3::new(1., 0., 0.), Vec3::new(0., 1., 0.)] {
            let side = Vec3::new(axis.y, axis.x, 0.) * 5.;
            let height = Vec3::new(0., 0., 3.);
            for sign in [-1., 1.] {
                let center = Vec3::new(10., 10., 0.) + axis * (distance * sign);
                cell.faces.push(CollisionFace {
                    polygon: GdlePolygon::prepare(vec![
                        center - side,
                        center + side,
                        center + side + height,
                        center - side + height,
                    ])
                    .unwrap(),
                    two_sided: true,
                    object: None,
                });
            }
        }
        k.world
            .install_geometry(Arc::new(GeometryRegion::prepare(vec![cell]).unwrap()))
            .unwrap();
        let result = k
            .admit_generated_mixed_trees(
                key,
                vec![item(100, shape.clone()), npc(101), item(102, shape)],
            )
            .unwrap();
        let accepted = usize::from(distance > 0.5);
        assert_eq!(result.roots.len(), accepted);
        assert_eq!(result.failed_roots.len(), 3 - accepted);
        for id in [EntityId(0x80000065), EntityId(0x80000066)] {
            assert!(!k.world.contains_identity(id));
            assert!(k.inventory.item(id).is_none());
            assert!(k.population.generated_origin(id).is_none());
        }
    }
}
