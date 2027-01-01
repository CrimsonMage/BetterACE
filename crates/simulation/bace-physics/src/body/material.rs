//! The admitted actor's material may differ from another using the same setup.
use crate::CollisionShape;

impl CollisionShape {
    /// PropertyFloat.Friction (78). ACE PhysicsObj.cs:3624–3625 keeps the
    /// current material when the supplied value is out of range.
    pub fn set_friction(&mut self, value: f64) {
        if (0.0..=1.0).contains(&value) {
            self.friction = value as f32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CollisionSphere;
    use bace_geometry::Vec3;

    #[test]
    fn material_is_local_to_one_setup_instance_and_invalid_values_preserve_it() {
        let setup = CollisionShape::prepare(
            vec![CollisionSphere {
                center: Vec3::ZERO,
                radius: 0.4,
            }],
            0.,
            0.,
        )
        .unwrap();
        let mut instance = setup.clone();
        instance.set_friction(0.35);
        for invalid in [f64::NAN, f64::INFINITY, -0.01, 1.01] {
            instance.set_friction(invalid);
            assert_eq!(instance.friction, 0.35);
        }
        assert_eq!(setup.friction, 0.95);
    }
}
