//! Test-only interchange with the portable benchmark runner. No player data,
//! production URLs or external database drivers enter this process.
use super::workload;
use std::{
    env,
    fs::File,
    io::{BufWriter, Write},
    path::Path,
};

pub(super) fn case() -> (String, usize, u32, usize) {
    let spec = env::var("BACE_PORTABLE_CASE").unwrap();
    let mut fields = spec.split_ascii_whitespace();
    let backend = fields.next().unwrap();
    let owners = fields.next().unwrap().parse::<usize>().unwrap();
    let waves = fields.next().unwrap().parse::<u32>().unwrap();
    let group = fields.next().unwrap().parse::<usize>().unwrap();
    assert!(fields.next().is_none());
    assert!(matches!(backend, "players" | "sqlite" | "export"));
    assert!(
        (1..=10000).contains(&owners)
            && (1..=128).contains(&waves)
            && owners * waves as usize <= 10000
            && (1..=64).contains(&group)
    );
    (backend.to_owned(), owners, waves, group)
}

pub(super) fn export(root: &Path, owners: usize, waves: u32) {
    let file = File::create_new(root.join("fixture.bin")).unwrap();
    let mut out = BufWriter::new(file);
    out.write_all(b"BACEFIX1").unwrap();
    // Three seed rows per owner. Each subsequent batch contains a player
    // and optionally its innermost item. The bag is a clean ancestor.
    for seed in workload::fixture(owners) {
        let row = seed.aggregate;
        write_row(&mut out, row.object_id, row.persisted_version, &row.bytes);
    }
    for wave in 0..waves {
        for batch in workload::wave(owners, wave) {
            out.write_all(&[u8::try_from(batch.snapshots.len()).unwrap()])
                .unwrap();
            for row in batch.snapshots {
                write_row(&mut out, row.object_id, row.expected_version, &row.bytes);
            }
        }
    }
    out.flush().unwrap();
}

pub(super) fn write_row(out: &mut impl Write, id: u32, version: i64, bytes: &[u8]) {
    out.write_all(&id.to_le_bytes()).unwrap();
    out.write_all(&version.to_le_bytes()).unwrap();
    out.write_all(&u32::try_from(bytes.len()).unwrap().to_le_bytes())
        .unwrap();
    out.write_all(bytes).unwrap();
}

fn tree(seeds: &[super::Seed]) -> Vec<(bace_types::ObjectIdentity, Vec<u8>)> {
    seeds
        .iter()
        .map(|s| {
            (
                bace_types::ObjectIdentity {
                    alias: bace_types::EntityId(s.aggregate.object_id),
                    guid: s.guid,
                },
                s.aggregate.bytes.clone(),
            )
        })
        .collect()
}

/// Exercise V3's public atomic creation and lease transitions during setup.
/// Reopen after a full checkpoint so measured counters exclude setup.
pub(super) fn players(path: &Path, seeds: &[super::Seed], limits: super::Limits) -> super::Journal {
    let mut j = super::Journal::create_players(path, super::Limits::default()).unwrap();
    for owner in seeds.chunks_exact(3) {
        let offline = j.create_with_inventory(&tree(owner)).unwrap();
        let loading = j.begin_login(offline).unwrap();
        assert_eq!(Some(j.finish_login(loading).unwrap()), owner[0].lease);
    }
    j.checkpoint().unwrap();
    drop(j);
    super::Journal::open(path, limits).unwrap()
}

#[test]
fn new_inventory_is_visible_as_a_unit_across_rotation_and_recovery() {
    use super::{Journal, Limits};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fresh");
    let mut j = Journal::create_players(&path, Limits::default()).unwrap();
    let seeds = workload::fixture(2);
    let mut reader = j.entry_reader().unwrap();
    let mut bad = tree(&seeds[..3]);
    bad.swap(1, 2);
    assert!(j.create_with_inventory(&bad).is_err());
    assert_eq!(j.stats().commits, 0);
    assert!(j.load(seeds[0].aggregate.object_id).unwrap().is_none());
    let first = j.create_with_inventory(&tree(&seeds[..3])).unwrap();
    let initial = seeds[..3]
        .iter()
        .map(|s| s.aggregate.clone())
        .collect::<Vec<_>>();
    assert_eq!(reader.load_owner(first).unwrap(), initial);
    let mut mixed = tree(&seeds[3..]);
    mixed[2] = tree(&seeds[..3]).pop().unwrap();
    assert!(j.create_with_inventory(&mixed).is_err());
    assert!(j.load(seeds[3].aggregate.object_id).unwrap().is_none());
    let loading = j.begin_login(first).unwrap();
    assert!(reader.load_owner(first).is_err());
    let online = j.finish_login(loading).unwrap();
    let batch = workload::wave(1, 0).remove(0);
    j.commit_group(std::slice::from_ref(&batch))
        .unwrap()
        .remove(0)
        .unwrap();
    let rows = reader.load_owner(online).unwrap();
    assert_eq!(rows[0].bytes, batch.snapshots[0].bytes);
    assert_eq!(rows[1], initial[1]);
    assert_eq!(rows[2].bytes, batch.snapshots[1].bytes);
    drop(j);
    let mut j = Journal::open(&path, Limits::default()).unwrap();
    assert_eq!(j.load_owner(online).unwrap(), rows);
    j.checkpoint().unwrap();
    drop(j);
    let mut j = Journal::open_fenced(&path, Limits::default()).unwrap();
    let offline = j.character_lease(first.character_id).unwrap().unwrap();
    assert!(j.load_owner(online).is_err());
    assert_eq!(j.load_owner(offline).unwrap(), rows);
}
