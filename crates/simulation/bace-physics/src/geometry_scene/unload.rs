//! Resident geometry shares each cold-prepared block across index updates.
use super::*;

// Matches the maximum configured resident landblock count. Each block also
// keeps the independent cell and polygon limits checked during preparation.
const MAX_RESIDENT_LANDBLOCKS: usize = 4096;

impl GeometryRegion {
    pub fn cell(&self, id: u32) -> Option<&GeometryCell> {
        self.landblocks.get(&((id >> 16) as u16))?.get(&id)
    }

    pub fn cell_ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.landblocks
            .values()
            .flat_map(|cells| cells.keys().copied())
    }

    pub(super) fn resident_cells(&self) -> impl Iterator<Item = &GeometryCell> {
        self.landblocks.values().flat_map(|cells| cells.values())
    }

    /// Share the validated cells of one prepared block with the resident scene.
    /// The world still checks live actor placement before adopting the update.
    pub fn replace_landblock(
        &self,
        landblock: u16,
        replacement: &Self,
    ) -> Result<Self, GeometryError> {
        let cells = replacement
            .landblocks
            .get(&landblock)
            .filter(|_| replacement.landblocks.len() == 1)
            .ok_or(GeometryError::Invalid)?;
        if self.landblocks.len() >= MAX_RESIDENT_LANDBLOCKS
            && !self.landblocks.contains_key(&landblock)
        {
            return Err(GeometryError::Budget);
        }
        if let (Some(current), Some(next)) = (self.landblock_metric, replacement.landblock_metric)
            && current != next
        {
            return Err(GeometryError::Invalid);
        }
        let mut result = self.clone();
        result.landblock_metric = self.landblock_metric.or(replacement.landblock_metric);
        Arc::make_mut(&mut result.landblocks).insert(landblock, cells.clone());
        if replacement.ocean_blocks.contains(&landblock) {
            Arc::make_mut(&mut result.ocean_blocks).insert(landblock);
        } else if self.ocean_blocks.contains(&landblock) {
            Arc::make_mut(&mut result.ocean_blocks).remove(&landblock);
        }
        result
            .building_cells
            .retain(|id| (id >> 16) as u16 != landblock);
        result
            .building_cells
            .extend(replacement.building_cells.iter().copied());
        Ok(result)
    }

    pub fn without_landblock(&self, landblock: u16) -> Option<Self> {
        let mut result = self.clone();
        Arc::make_mut(&mut result.landblocks).remove(&landblock);
        if self.ocean_blocks.contains(&landblock) {
            Arc::make_mut(&mut result.ocean_blocks).remove(&landblock);
        }
        if result.landblocks.is_empty() {
            return None;
        }
        result
            .building_cells
            .retain(|id| (id >> 16) as u16 != landblock);
        let mut disabled = std::mem::take(&mut result.disabled);
        disabled.retain(|id| {
            result.resident_cells().any(|c| {
                c.faces.iter().any(|f| f.object == Some(*id))
                    || c.static_primitives.iter().any(|p| p.object == *id)
            })
        });
        result.disabled = disabled;
        Some(result)
    }
}
