//! Slice and indexed entry points share the same integration and narrow phase.
use super::*;
use crate::{DynamicSphere, DynamicSphereIndex, GeometryRegion};

impl Body {
    pub fn teleport_geometry(
        &mut self,
        region: &GeometryRegion,
        cell: u32,
        position: Vec3,
        actor: u32,
        dynamics: &[DynamicSphere],
    ) -> Result<(), PhysicsError> {
        self.teleport_geometry_with_colliders(
            region,
            cell,
            position,
            actor,
            DynamicColliders::Slice(dynamics),
        )
    }

    pub fn teleport_geometry_indexed(
        &mut self,
        region: &GeometryRegion,
        cell: u32,
        position: Vec3,
        actor: u32,
        dynamics: &DynamicSphereIndex,
    ) -> Result<(), PhysicsError> {
        self.teleport_geometry_with_colliders(
            region,
            cell,
            position,
            actor,
            DynamicColliders::Indexed(dynamics),
        )
    }

    pub fn step_geometry_with_landing(
        &mut self,
        region: &GeometryRegion,
        cell: u32,
        actor: u32,
        dynamics: &[DynamicSphere],
        allowed_restrictions: &[u32],
        player_status_override: Option<u32>,
    ) -> Result<(u32, Option<LandingImpact>), PhysicsError> {
        self.step_geometry_with_colliders(
            region,
            cell,
            actor,
            DynamicColliders::Slice(dynamics),
            allowed_restrictions,
            player_status_override,
        )
    }

    pub fn step_geometry_with_indexed_landing(
        &mut self,
        region: &GeometryRegion,
        cell: u32,
        actor: u32,
        dynamics: Option<&DynamicSphereIndex>,
        allowed_restrictions: &[u32],
        player_status_override: Option<u32>,
    ) -> Result<(u32, Option<LandingImpact>), PhysicsError> {
        self.step_geometry_with_colliders(
            region,
            cell,
            actor,
            dynamics.map_or(DynamicColliders::Slice(&[]), DynamicColliders::Indexed),
            allowed_restrictions,
            player_status_override,
        )
    }
}
