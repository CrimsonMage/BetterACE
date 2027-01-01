//! GDLE ObjCell.cpp::find_cell_list selects a cell using the primary sphere
//! center (lines 326–337), not the object's frame origin. EnvCell.cpp::
//! find_visible_child_cell tries the authored cell then its visible-cell list.
use super::*;
impl GeometryRegion {
    pub(super) fn movement_cell(
        &self,
        cell: u32,
        start: Vec3,
        end: Vec3,
        shape: &CollisionShape,
        budget: &mut Budget,
    ) -> Result<(u32, Vec3), GeometryError> {
        let source = self.cell(cell).ok_or(GeometryError::MissingCell)?;
        // Cell claims and portal crossing use the same primary sphere center.
        // A feet-origin test can miss a raised opening the sphere traveled through.
        let offset = shape.spheres.first().ok_or(GeometryError::Invalid)?.center;
        let center = start + offset;
        let motion = end - start;
        for portal in &source.portals {
            budget.spend()?;
            let plane = portal.polygon.plane();
            let from = plane.normal.dot(center) + plane.distance;
            let to = plane.normal.dot(end + offset) + plane.distance;
            if from * to < 0.0 || from == 0.0 && to != 0.0 {
                let point = center + motion * (from / (from - to));
                let destination = end + portal.translation;
                if portal.polygon.contains_projection(point, 0.0002)
                    && self
                        .validate_cell_center(portal.destination, destination, shape)
                        .is_ok()
                {
                    return Ok((portal.destination, destination));
                }
            }
        }
        Ok((cell, end))
    }

    pub(super) fn validate_cell_center(
        &self,
        cell: u32,
        position: Vec3,
        shape: &CollisionShape,
    ) -> Result<(), GeometryError> {
        let geometry = self.cell(cell).ok_or(GeometryError::MissingCell)?;
        let primary = shape.spheres.first().ok_or(GeometryError::Invalid)?;
        let center = position + primary.center;
        if !center.is_finite() {
            return Err(GeometryError::Invalid);
        }
        if geometry
            .boundary
            .iter()
            .any(|p| p.normal.dot(center) + p.distance < -0.0002)
        {
            return Err(GeometryError::MissingCell);
        }
        Ok(())
    }
    /// Resolve an authored indoor cell hint using its exact cold-prepared PVS
    /// order. This never moves a position and does not replace shape admission.
    pub fn placement_cell(
        &self,
        authored: u32,
        position: Vec3,
        shape: &CollisionShape,
        visible: &[u32],
    ) -> Result<u32, GeometryError> {
        if !position.is_finite() || visible.len() > 4096 {
            return Err(GeometryError::Invalid);
        }
        if self.cell(authored).is_none() {
            return Err(GeometryError::MissingCell);
        }
        for &cell in visible {
            if cell >> 16 != authored >> 16 || self.cell(cell).is_none() {
                return Err(GeometryError::MissingCell);
            }
        }
        for cell in std::iter::once(authored).chain(visible.iter().copied()) {
            if self.validate_cell_center(cell, position, shape).is_ok() {
                return Ok(cell);
            }
        }
        Err(GeometryError::MissingCell)
    }
}
