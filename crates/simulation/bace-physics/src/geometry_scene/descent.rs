//! ACE 47edade3 Physics/Transition.cs:458–490, 847–885. Large multi-sphere
//! bodies can check ground in two half steps when descent exceeds a diameter.
use super::*;

impl CollisionShape {
    /// The caller first prepares the scaled body with one half-step. Only
    /// reviewed large creature setups opt in. Ordinary step limits stay intact.
    pub fn with_second_ground_probe(mut self) -> Result<Self, BspQueryError> {
        let total = 2. * self.step_down;
        if self.spheres.len() < 2
            || !(10.0..=20.0).contains(&total)
            || total <= 10.
            || total <= 2. * self.spheres[0].radius
            || self.step_up + total > 20.
        {
            return Err(BspQueryError::InvalidGeometry);
        }
        self.step_down = total;
        Ok(self)
    }
}

impl GeometryRegion {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn ground_sweep(
        &self,
        cell: u32,
        position: Vec3,
        down: Vec3,
        shape: &CollisionShape,
        dynamics: DynamicColliders<'_>,
        ignore: u32,
        budget: &mut Budget,
        player_status: Option<u32>,
    ) -> Result<Option<Hit>, GeometryError> {
        let cast = |from, delta, budget: &mut Budget| {
            self.sweep::<true>(
                cell,
                from,
                delta,
                shape.spheres(),
                dynamics,
                ignore,
                budget,
                player_status,
            )
        };
        if shape.step_down <= 10. {
            return cast(position, down, budget);
        }
        let half = down * 0.5;
        if player_status.is_some() || !(-10.0..0.0).contains(&half.z) {
            return Err(GeometryError::Invalid);
        }
        // Preserve the full-travel fraction expected by the movement solver.
        // Any contact, including a steep face, ends the search. Share the
        // original sweep budget, cell, dynamic colliders and ignored identity.
        if let Some(mut hit) = cast(position, half, budget)? {
            hit.contact.fraction *= 0.5;
            return Ok(Some(hit));
        }
        Ok(cast(position + half, half, budget)?.map(|mut hit| {
            hit.contact.fraction = 0.5 + hit.contact.fraction * 0.5;
            hit
        }))
    }
}
