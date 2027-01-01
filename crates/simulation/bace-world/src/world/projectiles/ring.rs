//! One expanding sector of a horizontal radial spell. Actor contacts sweep
//! accepted collision primitives, retaining the true vertical projectile radius.
//! Solid geometry uses the ordinary sphere trace, never a widened hit sphere.
use super::*;
use bace_physics::{CollisionSphere, DynamicSphere, PhysicsError};

#[derive(Clone, Copy, Debug)]
pub struct RadialSweep {
    pub cell: CellId,
    pub center: Vec3,
    pub heading: f32,
    pub rays: u16,
    pub first: bool,
    pub range: f32,
}
impl World {
    pub fn step_radial_projectile_filtered(
        &mut self,
        id: EntityId,
        seconds: f32,
        sector: RadialSweep,
        mut accept: impl FnMut(&World, EntityId) -> bool,
    ) -> Result<ProjectileStep, WorldError> {
        let shot = self.projectiles.get(&id).ok_or(WorldError::MissingActor)?;
        if shot.body.finished() {
            return Ok(ProjectileStep::Finished);
        }
        let (cell, offset, _) = *self
            .projectile_frames
            .get(&id)
            .ok_or(WorldError::MissingGeometry)?;
        if cell != sector.cell
            || !sector.center.is_finite()
            || !sector.heading.is_finite()
            || !(2..=1024).contains(&sector.rays)
            || !sector.range.is_finite()
            || !(0.0..=75.).contains(&sector.range)
        {
            return Err(PhysicsError::InvalidState.into());
        }
        let center = sector.center + offset + shot.body.collision_offset();
        let from = if sector.first {
            center
        } else {
            shot.body.position() + shot.body.collision_offset()
        };
        let to = shot.body.endpoint(seconds)? + shot.body.collision_offset();
        let radius = shot.body.radius();
        let horizontal = |v: Vec3| v.x.hypot(v.y);
        let inner = horizontal(from - center);
        let outer = horizontal(to - center);
        if !center.is_finite() || !outer.is_finite() || outer < inner {
            return Err(PhysicsError::InvalidState.into());
        }
        let (sin, cos) = sector.heading.sin_cos();
        let threshold = (std::f32::consts::PI / f32::from(sector.rays)).cos() - 2e-6;
        // A wall along the authored ray can stop this projectile. On the first
        // quantum include the segment skipped by the source's spawn offset.
        let solid = |world: &World, candidate| world.combatant(candidate).is_none();
        let mut nearest =
            self.sweep_projectile_filtered(shot.cell, from, to, radius, shot.source, &mut {
                solid
            })?;
        let mut path = None;
        for actor in self.actors.values() {
            if actor.id == shot.source
                || self.anchors.contains(&actor.id)
                || self.is_in_portal_transit(actor.id)
                || self.combatant(actor.id).is_none()
                || !accept(self, actor.id)
            {
                continue;
            }
            let position = if actor.cell == shot.cell {
                actor.body.accepted().position()
            } else {
                let Ok((position, _)) = self.actor_in_frame(actor.id, shot.cell) else {
                    continue;
                };
                position
            };
            let mut check = |mut sphere: CollisionSphere, cylinder_height: Option<f32>| {
                sphere.center = position + sphere.center;
                let delta = sphere.center - center;
                let distance = horizontal(delta);
                if distance > outer + radius + sphere.radius
                    || distance + radius + sphere.radius < inner
                    || delta.y * cos - delta.x * sin < distance * threshold
                {
                    return;
                }
                let dir = if distance > 0. {
                    Vec3::new(delta.x / distance, delta.y / distance, 0.)
                } else {
                    Vec3::new(-sin, cos, 0.)
                };
                let start = Vec3::new(center.x, center.y, from.z) + dir * inner;
                let end = Vec3::new(center.x, center.y, to.z) + dir * outer;
                let obstacle = DynamicSphere {
                    player_status: self.actor_player_status(actor.id),
                    object: actor.id.0,
                    cell: actor.cell.0,
                    sphere,
                    cylinder_height,
                };
                let fraction = if obstacle.overlaps(CollisionSphere {
                    center: start,
                    radius,
                }) {
                    0.
                } else {
                    let Some(hit) = obstacle.cast(start, end - start, radius) else {
                        return;
                    };
                    hit.fraction
                };
                let travel = inner + (outer - inner) * fraction;
                if travel > sector.range || nearest.is_some_and(|old| old.fraction <= fraction) {
                    return;
                }
                nearest = Some(ProjectileHit {
                    fraction,
                    target: Some(actor.id.0),
                });
                path = Some((actor.cell, start + (end - start) * fraction));
            };
            if let Some(shape) = actor.body.collision_shape() {
                for (sphere, height) in shape.obstacles_at(actor.body.collision_heading()) {
                    check(sphere, height);
                }
            } else {
                check(
                    CollisionSphere {
                        center: Vec3::ZERO,
                        radius: actor.body.collision_radius(),
                    },
                    None,
                );
            }
        }
        // Sweep the chosen radial line from its fixed launch center too. A
        // clear center ray alone cannot authorize a hit around a corner.
        if let Some((target_cell, contact)) = path {
            let transition = self
                .geometry
                .as_ref()
                .filter(|r| r.cell(shot.cell.0).is_some())
                .map(|r| r.trace_sphere(shot.cell.0, center, contact, radius))
                .transpose()
                .map_err(PhysicsError::from)?;
            if (target_cell != shot.cell
                && transition.is_none_or(|t| t.destination != target_cell.0))
                || self
                    .sweep_projectile_filtered(
                        shot.cell,
                        center,
                        contact,
                        radius,
                        shot.source,
                        &mut { solid },
                    )?
                    .is_some()
            {
                nearest = Some(ProjectileHit {
                    fraction: nearest.expect("selected contact").fraction,
                    target: None,
                });
            }
        }
        self.advance_projectile(id, seconds, nearest)
    }
}
