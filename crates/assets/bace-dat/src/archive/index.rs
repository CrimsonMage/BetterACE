//! Immutable ordered DAT records. Keep each ID only once and narrow large
//! searches by the top twelve bits before touching the record payloads.
use super::{DatError, DatRecord};
use std::ops::{Index, RangeInclusive};

const PREFIXES: usize = 4096;
const SHIFT: u32 = 20;

pub struct DatIndex {
    rows: Box<[DatRecord]>,
    starts: Box<[u32]>,
}

impl DatIndex {
    pub(super) fn build(mut rows: Vec<DatRecord>) -> Result<Self, DatError> {
        rows.sort_unstable_by_key(|r| r.id);
        if rows.windows(2).any(|pair| pair[0].id == pair[1].id) {
            return Err(DatError::Format("duplicate record ID"));
        }
        let mut starts = Vec::new();
        if rows.len() >= PREFIXES {
            starts.reserve_exact(PREFIXES + 1);
            for (i, row) in rows.iter().enumerate() {
                starts.resize((row.id >> SHIFT) as usize + 1, i as u32);
            }
            starts.resize(PREFIXES + 1, rows.len() as u32);
        }
        Ok(Self {
            rows: rows.into_boxed_slice(),
            starts: starts.into_boxed_slice(),
        })
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn get(&self, id: &u32) -> Option<&DatRecord> {
        let rows = if self.starts.is_empty() {
            &self.rows[..]
        } else {
            let key = (id >> SHIFT) as usize;
            &self.rows[self.starts[key] as usize..self.starts[key + 1] as usize]
        };
        rows.binary_search_by_key(id, |r| r.id)
            .ok()
            .map(|i| &rows[i])
    }

    pub fn contains_key(&self, id: &u32) -> bool {
        self.get(id).is_some()
    }

    pub fn keys(&self) -> impl DoubleEndedIterator<Item = &u32> + ExactSizeIterator {
        self.rows.iter().map(|r| &r.id)
    }

    pub fn values(&self) -> std::slice::Iter<'_, DatRecord> {
        self.rows.iter()
    }

    pub fn range(
        &self,
        ids: RangeInclusive<u32>,
    ) -> impl DoubleEndedIterator<Item = (&u32, &DatRecord)> {
        let first = self.rows.partition_point(|r| r.id < *ids.start());
        let rows = &self.rows[first..];
        let count = rows.partition_point(|r| r.id <= *ids.end());
        rows[..count].iter().map(|r| (&r.id, r))
    }
}

impl Index<&u32> for DatIndex {
    type Output = DatRecord;

    fn index(&self, id: &u32) -> &DatRecord {
        self.get(id).expect("DAT record absent from index")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_buckets_and_inclusive_ranges_preserve_order_and_extreme_ids() {
        let mut rows: Vec<_> = (0..4096)
            .rev()
            .chain([0x1122_ffff, u32::MAX])
            .map(|id| DatRecord {
                id,
                offset: id,
                size: 1,
                iteration: 4,
            })
            .collect();
        let index = DatIndex::build(rows.clone()).unwrap();
        assert_eq!(index[&0].offset, 0);
        assert_eq!(index[&u32::MAX].offset, u32::MAX);
        assert!(!index.contains_key(&0x1110_0000));
        assert!(!index.contains_key(&4096));
        assert_eq!(
            index
                .range(4095..=0x1122_ffff)
                .map(|(&id, _)| id)
                .collect::<Vec<_>>(),
            [4095, 0x1122_ffff]
        );
        assert_eq!(index.range(0x1123_0000..=u32::MAX).count(), 1);
        rows.push(rows[0]);
        assert!(DatIndex::build(rows).is_err());
    }
}
