//! Placement checks for mobile bodies, authored roots and world colliders.
use super::*;

impl GeometryRegion {
    pub fn validate_placement(
        &self,
        cell: u32,
        position: Vec3,
        shape: &CollisionShape,
        dynamics: &[DynamicSphere],
        ignore: u32,
    ) -> Result<(), GeometryError> {
        self.validate_placement_with_colliders(
            cell,
            position,
            shape,
            DynamicColliders::Slice(dynamics),
            ignore,
        )
    }
    pub(crate) fn validate_placement_with_colliders(
        &self,
        cell: u32,
        position: Vec3,
        shape: &CollisionShape,
        dynamics: DynamicColliders<'_>,
        ignore: u32,
    ) -> Result<(), GeometryError> {
        let status = dynamics.player_status(ignore);
        self.validate_placement_for(cell, position, shape, dynamics, ignore, status)
    }
    /// The world owner supplies the moving actor's authoritative PK status
    /// when portal transit excludes that actor from the obstacle list.
    pub fn validate_placement_with_player_status(
        &self,
        cell: u32,
        position: Vec3,
        shape: &CollisionShape,
        dynamics: &[DynamicSphere],
        ignore: u32,
        player_status: Option<u32>,
    ) -> Result<(), GeometryError> {
        self.validate_movement_terrain(cell, shape)?;
        self.validate_placement_for(
            cell,
            position,
            shape,
            DynamicColliders::Slice(dynamics),
            ignore,
            player_status,
        )
    }
    /// Source-authored stationary portals can intersect the terrain they are
    /// mounted in. Keep their cell, primary-sphere and terrain support checks;
    /// their collision shape remains present for movement queries.
    pub fn validate_authored_static_placement(
        &self,
        cell: u32,
        position: Vec3,
        shape: &CollisionShape,
    ) -> Result<(), GeometryError> {
        self.validate_cell_center(cell, position, shape)?;
        let geometry = self.cell(cell).ok_or(GeometryError::MissingCell)?;
        if !geometry.terrain {
            return self.validate_placement(cell, position, shape, &[], 0);
        }
        let (floor, _) = self.ground_at(cell, position)?;
        if position.z < floor - 0.25 {
            return Err(GeometryError::Invalid);
        }
        Ok(())
    }
    #[allow(clippy::too_many_arguments)]
    pub(super) fn validate_placement_for(
        &self,
        cell: u32,
        position: Vec3,
        shape: &CollisionShape,
        dynamics: DynamicColliders<'_>,
        ignore: u32,
        player_status: Option<u32>,
    ) -> Result<(), GeometryError> {
        if !position.is_finite() || dynamics.as_slice().len() > MAX_DYNAMIC_COLLIDERS {
            return Err(GeometryError::Invalid);
        }
        let geometry = self.cell(cell).ok_or(GeometryError::MissingCell)?;
        self.validate_cell_center(cell, position, shape)?;
        let depth = geometry.support_depth(position + shape.spheres[0].center);
        if geometry.terrain {
            let (surface, normal) = self.ground_at(cell, position)?;
            if position.z < surface - depth / normal.z - 0.001 {
                return Err(GeometryError::Invalid);
            }
        }
        let mut budget = Budget(262144);
        let mut bsp_budget = crate::BspQueryBudget::default();
        for sphere in &shape.spheres {
            let sphere = CollisionSphere {
                center: position + sphere.center,
                radius: sphere.radius,
            };
            for solid in &geometry.solids {
                if solid.object.is_some_and(|id| self.disabled.contains(&id)) {
                    continue;
                }
                let query = CollisionSphere {
                    radius: (sphere.radius - 0.001).max(0.00021),
                    ..sphere
                };
                if solid
                    .geometry
                    .intersects_solid(query, true, &mut bsp_budget)
                    .map_err(|_| GeometryError::Budget)?
                {
                    return Err(GeometryError::Invalid);
                }
            }
            for other in &geometry.static_primitives {
                budget.spend()?;
                if other.object != 0 && self.disabled.contains(&other.object) {
                    continue;
                }
                if other.overlaps(sphere) {
                    return Err(GeometryError::Invalid);
                }
            }
            for face in &geometry.faces {
                budget.spend()?;
                if face.object.is_some_and(|id| self.disabled.contains(&id)) {
                    continue;
                }
                if face
                    .polygon
                    .contact(CollisionSphere {
                        radius: (sphere.radius - 0.001).max(0.00021),
                        center: face.support_center(sphere.center, depth),
                    })
                    .is_some()
                {
                    return Err(GeometryError::Invalid);
                }
            }
            for other in dynamics
                .in_cell(cell)
                .filter(|d| d.object != ignore && players_collide(player_status, d.player_status))
            {
                budget.spend()?;
                if other.overlaps(sphere) {
                    return Err(GeometryError::Invalid);
                }
            }
        }
        Ok(())
    }
}
