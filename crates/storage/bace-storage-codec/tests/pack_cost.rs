//! Opt-in release benchmark against an existing, immutable world base.
//! The output directory is disposable and separate from the source pack.
use bace_storage_codec::{PackGeneration, PackKey, PackLimits, PackLookup, load_manifest};
use std::{
    env, fs,
    hint::black_box,
    io::{BufReader, Read},
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
    time::Instant,
};

fn hits(generation: &PackGeneration, keys: &[PackKey]) -> u128 {
    let start = Instant::now();
    for &key in keys {
        let PackLookup::Record(row) = generation.lookup(black_box(key)).unwrap() else {
            panic!("missing record");
        };
        assert_eq!(row.key(), key);
        black_box(row.bytes());
    }
    start.elapsed().as_micros()
}

fn compare(left: &Path, right: &Path) {
    let mut a = BufReader::new(fs::File::open(left).unwrap());
    let mut b = BufReader::new(fs::File::open(right).unwrap());
    let mut first = [0; 65536];
    let mut second = [0; 65536];
    loop {
        let n = a.read(&mut first).unwrap();
        b.read_exact(&mut second[..n]).unwrap();
        assert!(first[..n] == second[..n]);
        if n == 0 {
            assert_eq!(b.read(&mut second).unwrap(), 0);
            break;
        }
    }
}

#[test]
#[ignore = "manual release probe, set BACE_PACK_MANIFEST and BACE_PACK_SCRATCH"]
fn world_base_cost() {
    let path = PathBuf::from(env::var_os("BACE_PACK_MANIFEST").unwrap());
    let scratch = env::var_os("BACE_PACK_SCRATCH").unwrap();
    let limits = PackLimits::default();
    let source = path.parent().unwrap();
    let manifest = load_manifest(&path, limits).unwrap();
    assert!(manifest.deltas.is_empty() && manifest.base.record_count > 0);
    let preflight = manifest.open(source, limits).unwrap();
    let mut keys = Vec::new();
    let mut after = None;
    let stride = manifest.base.record_count.div_ceil(32768);
    let mut n = 0u64;
    loop {
        let rows = preflight.scan(after, 1024).unwrap();
        if rows.is_empty() {
            break;
        }
        for (key, value) in rows {
            assert!(matches!(value, PackLookup::Record(_)));
            if n.is_multiple_of(stride) {
                keys.push(key);
            }
            after = Some(key);
            n += 1;
        }
    }
    assert_eq!(n, manifest.base.record_count);
    drop(preflight);
    // Deterministic key permutation, independent of filesystem and OS RNG.
    let mut state = 12345_u32;
    for i in (1..keys.len()).rev() {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        keys.swap(i, state as usize % (i + 1));
    }
    let start = Instant::now();
    let generation = manifest.open(source, limits).unwrap();
    let open = start.elapsed().as_micros();
    let first = hits(&generation, &keys);
    let warm = hits(&generation, &keys);
    let start = Instant::now();
    let mut cursor = None;
    let mut count = 0u64;
    loop {
        let rows = generation.scan(cursor, 256).unwrap();
        if rows.is_empty() {
            break;
        }
        cursor = Some(rows.last().unwrap().0);
        count += rows.len() as u64;
    }
    let scan = start.elapsed().as_micros();
    assert_eq!(count, n);
    // A fresh mapping prevents prior lookups from pre-validating compaction.
    let generation = manifest.open(source, limits).unwrap();
    let dir = tempfile::tempdir_in(scratch).unwrap();
    let start = Instant::now();
    let compacted = generation
        .compact(dir.path(), limits, &AtomicBool::new(false))
        .unwrap();
    let compact = start.elapsed().as_micros();
    assert_eq!(manifest.base, compacted);
    compare(
        &source.join(&manifest.base.file_name),
        &dir.path().join(&compacted.file_name),
    );
    println!(
        "pack records={n} keys={} open_us={open} first_us={first} warm_us={warm} scan_us={scan} compact_us={compact}",
        keys.len()
    );
}
