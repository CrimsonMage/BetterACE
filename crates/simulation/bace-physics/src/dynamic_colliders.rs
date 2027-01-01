//! Cell-local dynamic collision candidates in the original object order.
use crate::{DynamicSphere, GeometryError};
use bace_geometry::Vec3;
use std::collections::BTreeMap;

pub(crate) const MAX_DYNAMIC_COLLIDERS: usize = 65_536;

/// Mutable index over accepted dynamic sphere and cylinder primitives. The
/// owning world rebuilds membership in object order and updates accepted
/// moves before stepping the next body.
#[derive(Default)]
pub struct DynamicSphereIndex {
    obstacles: Vec<DynamicSphere>,
    cells: BTreeMap<u32, Vec<usize>>,
}

impl DynamicSphereIndex {
    pub fn prepare_rebuild(&mut self, count: usize) -> Result<(), GeometryError> {
        if count > MAX_DYNAMIC_COLLIDERS {
            return Err(GeometryError::Budget);
        }
        self.obstacles.clear();
        self.obstacles.reserve(count);
        for cell in self.cells.values_mut() {
            cell.clear();
        }
        Ok(())
    }

    pub fn push(&mut self, obstacle: DynamicSphere) -> Result<(), GeometryError> {
        if self.obstacles.len() == MAX_DYNAMIC_COLLIDERS {
            return Err(GeometryError::Budget);
        }
        if self
            .obstacles
            .last()
            .is_some_and(|last| last.object > obstacle.object)
        {
            return Err(GeometryError::Invalid);
        }
        self.cells
            .entry(obstacle.cell)
            .or_default()
            .push(self.obstacles.len());
        self.obstacles.push(obstacle);
        Ok(())
    }

    pub fn finish_rebuild(&mut self) {
        self.cells.retain(|_, entries| !entries.is_empty());
    }

    pub fn as_slice(&self) -> &[DynamicSphere] {
        &self.obstacles
    }

    pub fn reposition(
        &mut self,
        index: usize,
        cell: u32,
        center: Vec3,
    ) -> Result<(), GeometryError> {
        let obstacle = self
            .obstacles
            .get_mut(index)
            .ok_or(GeometryError::Invalid)?;
        if obstacle.cell != cell {
            let previous = obstacle.cell;
            let source = self
                .cells
                .get_mut(&previous)
                .ok_or(GeometryError::Invalid)?;
            let offset = source
                .binary_search(&index)
                .map_err(|_| GeometryError::Invalid)?;
            source.remove(offset);
            if source.is_empty() {
                self.cells.remove(&previous);
            }
            let destination = self.cells.entry(cell).or_default();
            let offset = destination.partition_point(|entry| *entry < index);
            destination.insert(offset, index);
            obstacle.cell = cell;
        }
        obstacle.sphere.center = center;
        Ok(())
    }

    fn in_cell(&self, cell: u32) -> impl Iterator<Item = &DynamicSphere> {
        self.cells
            .get(&cell)
            .into_iter()
            .flatten()
            .map(|&i| &self.obstacles[i])
    }

    fn player_status(&self, actor: u32) -> Option<u32> {
        let index = self.obstacles.partition_point(|d| d.object < actor);
        self.obstacles
            .get(index)
            .filter(|d| d.object == actor)?
            .player_status
    }
}

#[derive(Clone, Copy)]
pub(crate) enum DynamicColliders<'a> {
    Slice(&'a [DynamicSphere]),
    Indexed(&'a DynamicSphereIndex),
}

impl<'a> DynamicColliders<'a> {
    pub(crate) fn as_slice(self) -> &'a [DynamicSphere] {
        match self {
            Self::Slice(rows) => rows,
            Self::Indexed(index) => index.as_slice(),
        }
    }

    pub(crate) fn in_cell(self, cell: u32) -> impl Iterator<Item = &'a DynamicSphere> {
        let (linear, indexed) = match self {
            Self::Slice(rows) => (rows, None),
            Self::Indexed(index) => (&[][..], Some(index.in_cell(cell))),
        };
        linear
            .iter()
            .filter(move |d| d.cell == cell)
            .chain(indexed.into_iter().flatten())
    }

    pub(crate) fn player_status(self, actor: u32) -> Option<u32> {
        match self {
            Self::Slice(rows) => rows.iter().find(|d| d.object == actor)?.player_status,
            Self::Indexed(index) => index.player_status(actor),
        }
    }
}
