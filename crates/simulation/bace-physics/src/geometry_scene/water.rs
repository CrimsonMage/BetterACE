//! Vitaeum a8b6e6cf2 terrain_surface.rs:145–316 and
//! transition_insert/transition_terrain.rs:51–99. AC uses Z for vertical.
//! See also ACE 47edade3 Physics/Common/{LandCell.cs:55, ObjCell.cs:473}.
//! Use Vitaeum's ethereal exemption and dominant corner in mixed terrain.
//! Water changes the moving body's support plane without changing the
//! authored terrain sampled by map queries, visibility or projectile casts.
use super::*;
use crate::gdle_polygon::TerrainWater;

impl GdlePolygon {
    /// Mark a terrain triangle using the three corresponding water flags,
    /// the remaining corner of the square and the complete block summary.
    pub fn prepare_terrain(
        vertices: [Vec3; 3],
        wet: [bool; 3],
        fourth_wet: bool,
        block_entirely_water: bool,
    ) -> Result<Self, BspQueryError> {
        let mut polygon = Self::prepare(vertices.into())?;
        let full_cell = fourth_wet && !wet.contains(&false);
        if polygon.plane.normal.z < 0.0002 || (block_entirely_water && !full_cell) {
            return Err(BspQueryError::InvalidGeometry);
        }
        polygon.water = if block_entirely_water {
            TerrainWater::FullBlock
        } else if full_cell {
            TerrainWater::FullCell
        } else if fourth_wet || wet.contains(&true) {
            TerrainWater::Mixed(wet)
        } else {
            TerrainWater::Dry
        };
        Ok(polygon)
    }

    fn depth(&self, p: Vec3) -> f32 {
        let wet = match self.water {
            TerrainWater::Dry => return 0.,
            TerrainWater::FullCell | TerrainWater::FullBlock => return 0.9,
            TerrainWater::Mixed(wet) => wet,
        };
        // Vitaeum uses a Y-up world so its second and third vertices
        // are reversed here. The last maximum wins ties.
        let [a, b, c] = [self.vertices[0], self.vertices[2], self.vertices[1]];
        let denom = (b.y - c.y) * (a.x - c.x) + (c.x - b.x) * (a.y - c.y);
        let alpha = ((b.y - c.y) * (p.x - c.x) + (c.x - b.x) * (p.y - c.y)) / denom;
        let beta = ((c.y - a.y) * (p.x - c.x) + (a.x - c.x) * (p.y - c.y)) / denom;
        let gamma = 1. - alpha - beta;
        let index = if gamma >= alpha && gamma >= beta {
            1
        } else if beta >= alpha {
            2
        } else {
            0
        };
        if wet[index] { 0.45 } else { 0.1 }
    }
}

impl GeometryRegion {
    /// A change of dominant corner can raise the support plane within
    /// a single triangle. There is no vertical polygon to trigger stairs.
    /// Only request a swept rise for a walker leaving deeper water.
    pub(super) fn shallower_step(
        &self,
        from: u32,
        start: Vec3,
        to: u32,
        end: Vec3,
        shape: &CollisionShape,
    ) -> Result<Option<(Vec3, Vec3)>, GeometryError> {
        let before = self
            .cell(from)
            .ok_or(GeometryError::MissingCell)?
            .support_depth(start + shape.spheres[0].center);
        if before == 0. {
            return Ok(None);
        }
        let destination = self.cell(to).ok_or(GeometryError::MissingCell)?;
        let depth = destination.support_depth(end + shape.spheres[0].center);
        if !destination.terrain || depth >= before {
            return Ok(None);
        }
        let (height, normal) = self.ground_at(to, end)?;
        if normal.z < 0.66417414 {
            return Ok(None);
        }
        let primary = &shape.spheres[0];
        let rise =
            height + (primary.radius - depth - normal.dot(primary.center)) / normal.z - end.z;
        if rise > shape.step_up + 0.0002 {
            return Err(GeometryError::Invalid);
        }
        Ok((rise > 0.0002).then_some((Vec3::new(0., 0., rise), normal)))
    }

    /// A wholly submerged *cell* in a mixed block is still traversable.
    /// Missiles use trace_sphere, not the walking admission gate.
    pub(crate) fn validate_movement_terrain(
        &self,
        cell: u32,
        shape: &CollisionShape,
    ) -> Result<(), GeometryError> {
        if !self.ocean_blocks.is_empty()
            && !shape.is_ethereal()
            && self.ocean_blocks.contains(&((cell >> 16) as u16))
            && self.cell(cell).ok_or(GeometryError::MissingCell)?.terrain
        {
            return Err(GeometryError::Invalid);
        }
        Ok(())
    }
}

impl GeometryCell {
    pub(super) fn is_ocean(&self) -> bool {
        self.terrain
            && self
                .faces
                .first()
                .is_some_and(|f| f.polygon.water == TerrainWater::FullBlock)
    }

    /// Shared by both terrain triangles. Sample the containing triangle
    /// once so a contact at a diagonal cannot see two different depths.
    pub(super) fn support_depth(&self, p: Vec3) -> f32 {
        if !self.terrain || self.faces.is_empty() {
            return 0.;
        }
        let first = &self.faces[0].polygon;
        if !matches!(first.water, TerrainWater::Mixed(_)) {
            return first.depth(p);
        }
        // Test in the horizontal plane even for a high airborne sample.
        let normal = first.plane.normal;
        let z = -(normal.x * p.x + normal.y * p.y + first.plane.distance) / normal.z;
        if first.contains_projection(Vec3::new(p.x, p.y, z), 0.0002) {
            return first.depth(p);
        }
        self.faces.get(1).map_or(0., |f| f.polygon.depth(p))
    }
}

impl CollisionFace {
    /// Vitaeum adds water depth to the signed plane distance. Translate
    /// the query vertically so the same swept collision primitives operate
    /// in the authored triangle frame, including its edges.
    pub(super) fn support_center(&self, mut center: Vec3, depth: f32) -> Vec3 {
        if depth != 0. && self.polygon.water != TerrainWater::Dry {
            center.z += depth / self.polygon.plane.normal.z;
        }
        center
    }
}
