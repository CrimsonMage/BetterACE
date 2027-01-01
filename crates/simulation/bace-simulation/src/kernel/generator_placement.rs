//! ACE 47edade3 PhysicsObj.enter_world:2408–2435, ObjCell.FindObjCollisions:150–158
//! and Transition.FindPlacementPos:336–424. The original location must first
//! pass environment checks. Only an overlapping actor can trigger a slide.
use bace_geometry::Vec3;
use bace_physics::{Body, CollisionShape, GeometrySpawn};
use bace_world::{World, WorldError};
use std::sync::Arc;

pub(in crate::kernel) struct PlacementSearch {
    remaining: u16,
}

impl PlacementSearch {
    pub(in crate::kernel) fn new() -> Self {
        // All ordinary radii need fewer than 300 probes for one search.
        // Share a limit across scatter attempts and tiny-sphere retries.
        Self { remaining: 320 }
    }

    pub(in crate::kernel) fn prepare(
        &mut self,
        world: &World,
        cell: u32,
        origin: Vec3,
        shape: &Arc<CollisionShape>,
        heading: f32,
    ) -> Option<Body> {
        let at = |position| {
            world.prepare_geometry_body(GeometrySpawn {
                cell,
                position,
                shape: shape.clone(),
                capabilities: bace_motion::Capabilities {
                    speed: 0.0,
                    jump_impulse: 0.0,
                },
                heading,
                maximum_turn_rate: 0.0,
            })
        };
        match at(origin) {
            Ok(body) => return Some(body),
            Err(WorldError::ActorOverlap(_)) => {}
            Err(_) => return None,
        }
        let region = world.geometry()?;
        let primary = shape.spheres().first()?;
        let facing = heading.rem_euclid(std::f32::consts::TAU);
        let (reach, stride) = if primary.radius < 0.125 {
            (2.0, primary.radius)
        } else {
            (4.0, primary.radius.max(0.48))
        };
        let steps = (reach / stride).ceil();
        if steps <= 1.0 {
            return None;
        }
        let distance_step = reach / steps;
        let radians_step =
            (std::f64::consts::PI * f64::from(distance_step) / f64::from(stride)) as f32;
        let mut distance = 0.;
        let mut radians = 0.0_f32;
        for _ in 0..steps as u32 {
            distance += distance_step;
            radians += radians_step;
            let count = 2 * radians.ceil() as u32;
            let angle = 360. / count as f32;
            for index in 0..count {
                self.remaining = self.remaining.checked_sub(1)?;
                // ACE AFrame.set_heading:179–191 starts north and turns clockwise.
                let direction = f64::from(angle * index as f32).to_radians() as f32;
                let (x, y) = direction.sin_cos();
                let point = origin + Vec3::new(x, y, 0.) * distance;
                // Never slide through a wall or leave the admitted cell.
                if !shape.spheres_at(facing).all(|sphere| {
                    region
                        .trace_sphere(
                            cell,
                            origin + sphere.center,
                            point + sphere.center,
                            sphere.radius,
                        )
                        .is_ok_and(|trace| trace.destination == cell && trace.contact.is_none())
                }) {
                    continue;
                }
                if let Ok(body) = at(point) {
                    return Some(body);
                }
            }
        }
        None
    }
}
