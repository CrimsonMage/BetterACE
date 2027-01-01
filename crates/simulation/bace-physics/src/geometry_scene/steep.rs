//! Vitaeum a8b6e6cf2 transition_insert/transition_response.rs:68–125,
//! retail_slide_retry. On a failed grounded step, moving along the obstacle
//! plane alone would convert forward motion into a climb.
use crate::gdle_polygon::{EPSILON, cross};
use bace_geometry::Vec3;

/// Keep the component common to the walkable support and the rising face.
/// The caller must retry the sweep, including the final support check. An old
/// normal can constrain travel but cannot establish new contact.
pub(super) fn slide_steep_face(
    normal: Vec3,
    support: Option<Vec3>,
    remaining: &mut Vec3,
    velocity: &mut Vec3,
) -> bool {
    const WALKABLE: f32 = 0.664_174_14;
    if normal.z <= 0.0 || normal.z >= WALKABLE || remaining.dot(normal) >= 0.0 {
        return false;
    }
    let Some(ground) = support.filter(|n| n.z >= WALKABLE) else {
        return false;
    };
    let tangent = cross(normal, ground);
    let length_squared = tangent.length_squared();
    if length_squared < EPSILON {
        return false;
    }
    let project = |v: Vec3| tangent * (v.dot(tangent) / length_squared);
    *remaining = project(*remaining);
    *velocity = project(*velocity);
    true
}
