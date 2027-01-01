//! Frozen layers let a checkpoint take a snapshot without walking the live index.
//! Only writes after rotation populate the new active map.
use crate::store::Row;
use std::{collections::HashMap, fs::File, sync::Arc};

// Only in memory. The lease changed in this layer but the payload
// belongs to the nearest older layer. Compaction materializes it again.
pub(crate) const INHERITED: u64 = u64::MAX;

pub(crate) type Rows = HashMap<u32, Row>;

pub(crate) struct Layer {
    pub rows: Arc<Rows>,
    pub file: Arc<File>,
}

#[derive(Default)]
pub(crate) struct Index {
    /// Allow short, read-only point queries during a foreground disk barrier.
    pub syncing: Arc<std::sync::atomic::AtomicBool>,
    pub game: Option<crate::game::Tables>,
    pub catalog: Option<crate::catalog::Catalog>,
    pub active: Rows,
    pub children: crate::reader::Children,
    pub players: Option<crate::sessions::Registry>,
    pub reader: Option<Arc<File>>,
    pub sealed: Option<Layer>,
    pub base: Option<Layer>,
}

impl Index {
    pub fn get(&self, id: &u32) -> Option<&Row> {
        self.active
            .get(id)
            .or_else(|| self.sealed.as_ref()?.rows.get(id))
            .or_else(|| self.base.as_ref()?.rows.get(id))
    }

    pub fn get_mut(&mut self, id: &u32) -> Option<&mut Row> {
        let current = *self.get(id)?;
        Some(self.active.entry(*id).or_insert(current))
    }

    pub fn locate<'a>(&'a self, active: &'a Arc<File>, id: u32) -> Option<(&'a Arc<File>, Row)> {
        let mut current = *self.get(&id)?;
        if self.active.contains_key(&id) && current.offset != INHERITED {
            return Some((active, current));
        }
        for layer in [&self.sealed, &self.base].into_iter().flatten() {
            if let Some(row) = layer.rows.get(&id)
                && row.offset != INHERITED
            {
                current.offset = row.offset;
                return Some((&layer.file, current));
            }
        }
        None
    }

    pub fn capacity(&self) -> usize {
        self.active.capacity()
            + [&self.sealed, &self.base]
                .into_iter()
                .flatten()
                .map(|l| l.rows.capacity())
                .sum::<usize>()
    }
}

impl std::ops::Index<&u32> for Index {
    type Output = Row;
    fn index(&self, id: &u32) -> &Row {
        self.get(id).expect("validated journal participant")
    }
}
