# Immutable world pack performance

The optimized reader and compiler keep the [V1 format](pack-format.md).
Existing accepted generations need no conversion. No business data, schema,
manifest authority or file-size change is involved.

## Current Linux release rerun

Five [current runs](pack-rerun.csv) read the same 1,011,980-record base
on shared ext4 NVMe storage and verified each compacted copy byte for
byte. Median open took 1.969 ms. The first 32,645 hits took 86.134 ms,
repeated hits 29.485 ms and a full scan 153.123 ms. Compaction including
publication took 6.796 seconds at the median, ranging from 2.246 to 26.331
seconds while builds were active. The earlier comparison below used
different host conditions. No new speedup is inferred.

## Historical paired Linux release benchmark

Five paired runs on the same local ext4 NVMe filesystem used the pinned
ACE-World v0.9.295 conversion. Its immutable base has 1,011,980 records
and 219,702,913 bytes. The source pack's generation is
`7a270ae7a3d62299acbc7077fbef1dc2a44605e145f1c614513150839225b6d1`.
Every run compacted the entire base into a new temporary directory, checked
the descriptor and compared **every output byte** against the original.

| Operation | Before, median ms | After, median ms | Speedup |
| --- | ---: | ---: | ---: |
| Open mapping and validate roots | 1.908 | 1.870 | 1.02× |
| First 32,645 scattered hits | 91.976 | 87.118 | 1.06× |
| Repeat those hits | 92.424 | 40.183 | 2.30× |
| Scan all rows in batches of 256 | 298.061 | 158.888 | 1.88× |
| Compact and publish a new base | 3,096.037 | 644.974 | 4.80× |

The [raw samples](pack-measurements.csv) include all five pairs in launch
order. Each child uses the same deterministic key permutation after a
preflight scan in a separate mapping. The first pass starts with no
validated index pages. The OS page cache may already be warm. Compaction
gets a fresh mapping, and its clock includes flushing, syncing and immutable
publication. The full output comparison happens afterward. No SQLite
manifest update, gameplay decoding, asset preparation or player login
occurs in this measurement.

The machine was shared with other workloads. Before the change compaction
ranged from 2.90 to 11.11 seconds, afterward from 0.63 to 5.78 seconds.
Four of five pairs improved. In the final pair the optimized build was
slower than the reference. The small differences in open and first-pass
time provide little evidence of a startup gain. These results describe
one Linux machine and one base without deltas.

## Resource tradeoffs

- The mapping stores one bit per index page, rounded up to a whole 32-bit
  word. This pack uses 3,956 bytes. One relaxed atomic load checks the bit.
  A first successful validation sets it. Racing readers may both validate.
  The flag publishes no mutable data. A cached page relies on the existing
  immutable backing contract. Damage introduced to its index **after**
  validation might escape detection until remap or compaction. Payloads
  remain individually checked on access.
- With no deltas, scans skip the ordered-map merge. Point lookups search
  up to 32 sorted entries by binary search. No decoded content cache,
  additional worker or unbounded queue is added.
- The old compactor issued a fresh one-row scan for each record. The new
  cursor advances through each page once and streams the winner from the
  mapping. Source records, including overwritten rows, still undergo
  integrity checks. The writer adds 192 KiB of fixed buffers to coalesce
  small payload and index writes. The pack worker retains its cancellation
  checks, publication rules and active generation limit.

## Reproduction

Use a canonical, tombstone-free V1 base manifest in a trusted immutable
directory and a disposable scratch directory on the disk being measured.

```sh
export BACE_PACK_MANIFEST=/path/to/world.manifest
export BACE_PACK_SCRATCH=/path/to/scratch
cargo test --release -p bace-storage-codec --test pack_cost -- --ignored --nocapture
```

The [probe](../crates/storage/bace-storage-codec/tests/pack_cost.rs)
was compiled with Rust 1.96.1 against the original pack modules at
`3f3804f` and against the optimized modules. To repeat a comparison, run
the same test file on both revisions, alternating which version runs
first. The synthetic [pack](../crates/storage/bace-storage-codec/tests/packs.rs)
and [compaction](../crates/storage/bace-storage-codec/tests/compaction.rs)
suites separately cover corrupt files, races, page boundaries, tombstones,
multiple deltas and retained readers.
