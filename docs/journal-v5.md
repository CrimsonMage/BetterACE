# 💾 CP05 player storage

BetterACE opens the player store once per shard. A missing `player_storage`
setting selects `"journal"`. To continue an existing SQLite world, set
`player_storage = "sqlite"` **before starting**. Use the same choice with
`bace-cli --player-storage sqlite` for offline account and RNG commands.
The CLI defaults to the journal independently of server.toml. There is
no migration, mirroring or automatic fallback between the two player stores.

The journal owns account authentication records, character rosters, leases,
snapshots, inventory, item placement and gameplay receipts. Player operations
use the [native Rust transactions](../crates/storage/bace-db-journal/src/game.rs).
The host still needs SQLite for content and metadata. An indexed name or
GUID lookup selects the player, then indexed edges identify the inventory.
The [optional read API](storage-api-design.md) defaults to off. It exposes
specific queries and does not accept SQL.

## Operator limits

* Stop the world cleanly before taking an offline backup. Keep the entire
  `<database>.players/` directory, sibling `.players.required` marker,
  SQLite database and sidecars, RNG key and accepted packs together. Protect
  account hashes and keys. Restore and test a copy before deployment.
  Removing both journal and marker would allow a fresh world to initialize.
* CP05 validates the packed checkpoint and replays committed tail frames at
  open. Generation changes fence stale leases. A sealed generation can be
  checkpointed while the writer accepts new changes. A blocked checkpoint
  eventually causes backpressure. Durable writes still wait for disk sync.
* The live table is capped at 1 GiB of encoded records or 4,000,000 keys,
  including secondary indexes and retained receipts. Memory also includes
  decoded keys, deltas, checkpoint buffers and the game. Transactions allow
  up to 16,384 changes within the 64 MiB encoded budget. There is no
  automatic receipt expiration. At capacity affected writes fail. Plan
  headroom for growth, replacement checkpoints, and disk stalls.
* These are local Linux tests. A killed process tests replay boundaries.
  It cannot establish hardware power-loss safety. Sustained shard load,
  capacity exhaustion, backup recovery, Windows and macOS still need
  deployment-specific qualification. CP05 is a BetterACE storage format.
  No compatibility with earlier experimental journals is assumed.

## Reproduce the populated shard test

Use Python 3.10+, Rust and an existing scratch directory with several GiB
free. The release test creates disposable stores. It needs no game assets.
Avoid a production volume because the test performs thousands of syncs.

```sh
python3 crates/storage/bace-db-sqlite/benchmarks/populated.py --disk . --csv my-shard.csv
python3 crates/storage/bace-db-sqlite/benchmarks/populated.py --report docs/journal-v5.csv
cargo test -p bace-db-journal -p bace-db-sqlite
```

The [fixture](../crates/storage/bace-db-sqlite/src/owned_saves/comparison/scale.rs)
creates 4,000 accounts with seven or eight characters each, 30,000 V6
players and 179,982 V1 items. Each player has 3,900 bytes of UI options
and 0–12 items. Quests and most attributes are empty. One synthetic hash
is reused. This is a populated synthetic shard with small inventories.
Actual mature players and complex item graphs can cost more.

Setup is untimed. SQLite bulk loads the real schema and ownership tables.
The journal uses creation transactions and retains their receipts. Every
roster is checked against the full ID set. A fixed seed selects 500 distinct
IDs without replacement. Four rounds alternate which backend runs first,
reusing the same sample and files. Each round leaves 500 online leases for
the next takeover. There is no attempt to evict OS caches. Both use the
same asynchronous store interface. SQLite uses WAL with full synchronization
and a four-connection pool. The journal path includes host database opening.

## Measurements

Median of four phase totals in milliseconds on an i7-14700F running Linux
and Rust 1.96.1. The two series used a [Samsung 870 EVO, Btrfs](journal-v5.csv)
and [contended AGI NVMe, ext4](journal-v5-contended.csv). Other builds ran
on the shared machine. Disk and scheduling pressure varied during each
series. The NVMe run is an observation under contention, without a
controlled pressure level. Compare engines within each series cautiously.

| Phase | Journal SSD | SQLite SSD | Journal contended | SQLite contended |
| --- | ---: | ---: | ---: | ---: |
| Open | 534.57 | 1.72 | 1,638.01 | 40.37 |
| Ready including open | 729.55 | 676.88 | 1,660.27 | 965.63 |
| Read 500 snapshots | 6.86 | 102.64 | 17.03 | 999.52 |
| Repeat those reads | 5.82 | 25.85 | 14.08 | 72.84 |
| 500 account and roster lookups | 20.96 | 134.57 | 29.48 | 2,689.05 |
| 500 entries with inventory | 3,994.13 | 5,490.12 | 19,449.44 | 58,269.34 |
| 500 individual saves | 2,278.77 | 2,552.38 | 7,634.55 | 7,923.10 |
| 500 warm reads, up to 16 in flight | 8.09 | 8.83 | 23.80 | 96.79 |

Ready includes migration checks, exclusive world acquisition and recovery
of all 30,000 leases. SQLite won both restart medians. The journal does
more validation up front. Entry checks the lease, loads the snapshot and
inventory and commits the login receipt. It follows the read passes.
Saves use the reserved writer with identity, lease and version checks.
The test checks login counts, inventory sizes, acknowledgements and exact
player bytes, including after the last write. Password verification,
network, DAT loading and simulation are excluded.

Sequential totals sum timed calls. Concurrent reads measure one elapsed
interval including task dispatch and joins. The CSV records per-round
nanoseconds, nearest-rank percentiles and maxima. Single observations
cannot estimate a latency distribution. Four pairs give limited evidence
about small differences. For example, the worst individual save on the
Samsung took 202.40 ms with the journal and 38.50 ms with SQLite. Under
contention the highest per-round save p99 was 178.00 ms and 431.71 ms
respectively. A lower median does not guarantee a shorter stall.

See [end-to-end game measurements](login-performance.md) for a separate
UDP workload and [the benchmark guide](../crates/storage/bace-db-sqlite/benchmarks/README.md)
for the earlier CP04 session and portable V3 adapters.
