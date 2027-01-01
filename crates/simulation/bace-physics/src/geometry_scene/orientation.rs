//! Vitaeum a8b6e6cf2 motion.rs:235–258 rotates the local centers of
//! moving collision spheres. AC uses Z as up. Static scenery is prepared
//! in world axes and is queried with a zero heading.
use super::*;
use std::borrow::Cow;

#[derive(Clone, Copy)]
struct Yaw(f32, f32);

impl Yaw {
    fn new(heading: f32) -> Self {
        if heading == 0.0 {
            return Self(0., 1.);
        }
        let (s, c) = heading.sin_cos();
        Self(s, c)
    }

    fn point(self, p: Vec3) -> Vec3 {
        Vec3::new(
            p.x * self.1 - p.y * self.0,
            p.x * self.0 + p.y * self.1,
            p.z,
        )
    }
}
impl CollisionShape {
    pub fn spheres_at(&self, heading: f32) -> impl Iterator<Item = CollisionSphere> + '_ {
        let rotation = Yaw::new(heading);
        self.spheres.iter().copied().map(move |mut sphere| {
            sphere.center = rotation.point(sphere.center);
            sphere
        })
    }
    pub fn movement_obstacles_at(
        &self,
        heading: f32,
    ) -> impl Iterator<Item = (CollisionSphere, Option<f32>)> + '_ {
        self.obstacles_at(heading)
            .take(if self.ethereal { 0 } else { usize::MAX })
    }
    pub fn obstacles_at(
        &self,
        heading: f32,
    ) -> impl Iterator<Item = (CollisionSphere, Option<f32>)> + '_ {
        let rotation = Yaw::new(heading);
        self.obstacles().map(move |(mut sphere, h)| {
            sphere.center = rotation.point(sphere.center);
            (sphere, h)
        })
    }
    pub(crate) fn has_offset_spheres(&self) -> bool {
        self.spheres
            .iter()
            .any(|s| s.center.x != 0. || s.center.y != 0.)
    }
    /// Cold placement and batch preflight. Live sweeps reuse a separate scratch shape.
    pub fn oriented(&self, heading: f32) -> Cow<'_, Self> {
        if heading == 0.
            || !self.has_offset_spheres()
                && self
                    .cylinders
                    .iter()
                    .all(|c| c.base.x == 0. && c.base.y == 0.)
        {
            return Cow::Borrowed(self);
        }
        let mut placed = self.clone();
        placed.orient_from(self, heading);
        Cow::Owned(placed)
    }
    pub(crate) fn orient_from(&mut self, local: &Self, heading: f32) {
        let rotation = Yaw::new(heading);
        for (s, source) in self.spheres.iter_mut().zip(&local.spheres) {
            s.center = rotation.point(source.center);
        }
        for (c, source) in self.cylinders.iter_mut().zip(&local.cylinders) {
            c.base = rotation.point(source.base);
        }
    }
}

/// Reuse the rotated shape for the next translational sweep. Only mobile
/// bodies with off-axis spheres allocate one, once, at admission.
pub(crate) struct Facing {
    pub(crate) heading: f32,
    pub(crate) shape: CollisionShape,
}

impl Facing {
    pub(crate) fn new(local: &CollisionShape, heading: f32) -> Option<Box<Self>> {
        local.has_offset_spheres().then(|| {
            Box::new(Self {
                heading,
                shape: local.oriented(heading).into_owned(),
            })
        })
    }

    pub(crate) fn set(&mut self, local: &CollisionShape, heading: f32) {
        self.heading = heading;
        self.shape.orient_from(local, heading);
    }

    /// Translation has already been swept at the committed facing. Check the
    /// shorter yaw arc at the new root, including turns without translation.
    /// A rejected turn leaves both the admitted shape and yaw unchanged.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn try_turn(
        &mut self,
        region: &GeometryRegion,
        local: &CollisionShape,
        target: f32,
        next: &GeometryMove,
        dynamics: DynamicColliders<'_>,
        actor: u32,
        status: Option<u32>,
    ) -> f32 {
        if self.heading == target || !target.is_finite() {
            return self.heading;
        }
        let from = self.heading;
        let delta = (target - from + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU)
            - std::f32::consts::PI;
        let mut budget = Budget(262144);
        for sphere in local.spheres() {
            let radius = sphere.center.x.hypot(sphere.center.y);
            if radius == 0. {
                continue;
            }
            // Arc-to-chord deviation <= radius * angle^2 / 8. Bound it
            // by polygon tolerance and bound total work even on bad setups.
            let count = (delta.abs() * (radius / (8. * crate::gdle_polygon::EPSILON)).sqrt())
                .ceil()
                .max(1.);
            if count > 128. {
                return from;
            }
            let mut begin = Yaw::new(from).point(sphere.center);
            for i in 1..=count as u32 {
                let angle = if i == count as u32 {
                    target
                } else {
                    from + delta * (i as f32 / count)
                };
                let end = Yaw::new(angle).point(sphere.center);
                let moving = CollisionSphere {
                    center: begin,
                    ..*sphere
                };
                if !matches!(
                    region.sweep::<true>(
                        next.cell,
                        next.position,
                        end - begin,
                        &[moving],
                        dynamics,
                        actor,
                        &mut budget,
                        status
                    ),
                    Ok(None)
                ) {
                    return from;
                }
                begin = end;
            }
        }
        self.set(local, target);
        if region
            .validate_placement_for(
                next.cell,
                next.position,
                &self.shape,
                dynamics,
                actor,
                status,
            )
            .is_err()
        {
            self.set(local, from);
        }
        self.heading
    }
}
