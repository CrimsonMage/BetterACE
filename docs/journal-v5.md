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

For queued routine saves see [CP05 group commits and measurements](journal-groups.md).
The individual-save comparison below submits one request at a time.

## Operator limits

* Stop the world cleanly before taking an offline backup. Keep the entire
  `<database>.players/` directory, sibling `.players.required` marker,
  SQLite database and sidecars, RNG key and accepted packs together. Protect
  account hashes and keys. Restore and test a copy before deployment.
  Removing both journal and marker would allow a fresh world to initialize.
* **Before upgrading**, keep a verified offline backup. New builds read
  existing CP05 data and can write [RS05 segments and DX05 deltas](../crates/storage/bace-db-journal/README.md#cp05-recovery-and-upgrades)
  automatically. Older binaries cannot read these additions. Allow an
  extra 120 MiB per shard at the default checkpoint threshold.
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

Four paired runs used a [Samsung 870 EVO on Btrfs](journal-v5.csv),
an i7-14700F, Linux and Rust 1.96.1 in release mode. This shared machine
had variable background load. See [paired group commits](journal-groups.md)
for the NVMe save tests.

| Median total, ms ↓ | CP05 journal | SQLite |
| --- | ---: | ---: |
| Open | 337.53 | **1.22** |
| Ready including open | **347.02** | 533.76 |
| Read 500 snapshots | **5.27** | 18.37 |
| Repeat those reads | **5.10** | 18.12 |
| 500 account and roster lookups | **16.17** | 71.88 |
| 500 entries with inventory | **3,568.63** | 4,023.85 |
| 500 individual saves | **1,699.70** | 2,112.61 |
| 500 warm reads, up to 16 in flight | **5.09** | 7.44 |

Ready includes migration checks, exclusive world acquisition and recovery
of all 30,000 leases. SQLite opened faster. CP05 did more validation
at open but completed recovery sooner in this series. Entry checks the lease, loads the snapshot and
inventory and commits the login receipt. It follows the read passes.
Saves use the reserved writer with identity, lease and version checks.
The test checks login counts, inventory sizes, acknowledgements and exact
player bytes, including after the last write. Password verification,
network, DAT loading and simulation are excluded.

Sequential totals sum timed calls. Concurrent reads measure one elapsed
interval including task dispatch and joins. The CSV records per-round
nanoseconds, nearest-rank percentiles and maxima. Single observations
cannot estimate a latency distribution. Four pairs give limited evidence
about small differences. The worst individual saves in this series took
102.64 ms with the journal and 132.89 ms with SQLite. Larger stalls
remain possible.

See [end-to-end game measurements](login-performance.md) for a separate
UDP workload.
