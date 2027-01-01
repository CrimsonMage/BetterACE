# Portable V3 journal measurements

From the repository root run the following command to compare the two Rust
implementations. The [runner guide](../crates/storage/bace-db-sqlite/benchmarks/README.md)
covers workload parameters, pressure, optional drivers, adapter code and CSV
output. No existing world or migration is needed.

```sh
python3 crates/storage/bace-db-sqlite/benchmarks/compare.py --runs 3 --csv local.csv
```

The [follow-up measurements](journal-local.md) cover additional workloads,
session recovery, checkpoint changes and separate MariaDB client reconnects.

## Latest V3 rerun

Each cell gives **Rust V3 / comparator**. These are medians of three
alternating pairs with the default 250 owners, eight waves and groups of
16 on a shared Linux host with Btrfs SSD storage. See the [per-run
measurements](journal-portable-rerun.csv). The production journal uses
[CP05](journal-v5.md). Its transaction and lookup paths differ from V3.

| Pair or schedule | Owners saved/s | Group p99 µs | Warm read p99 µs |
| --- | ---: | ---: | ---: |
| sqlite | 3,405 / 1,246 | 17,568 / 28,988 | 7 / 859 |
| pressure | 1,338 / 450 | 19,568 / 75,575 | 7 / 1,751 |
| postgres | 3,242 / 2,502 | 10,686 / 15,377 | 8 / 281 |
| mariadb | 3,179 / 1,984 | 10,210 / 14,050 | 9 / 374 |
| mysql | 1,872 / 474 | 44,682 / 136,593 | 10 / 729 |
| sqlite-dbapi | 2,607 / 3,208 | 23,556 / 25,780 | 8 / 29 |
| custom | 1,861 / 1,750 | 43,189 / 41,929 | 8 / 29 |
| warm-only | 3,676 / 1,271 | 10,533 / 31,589 | 8 / 761 |
| concurrent | 2,982 / 1,191 | 10,828 / 23,908 | 73 / 990 |

The pressure, warm-only and concurrent rows use the Rust SQLite backend.
The custom example uses the Python SQLite adapter. PostgreSQL, MariaDB and
MySQL ran as separate local services over private sockets. Each stayed
open across client reconnects. The simple SQL adapters do fewer checks
than BetterACE. Compilers and other tests overlapped parts of this series,
including the pressure writer on the scratch device. These are observations
under varying load. The original runs below used another filesystem.

## Historical V3 measurements

These are medians of three alternating pairs per comparison. Each run
saved 250 owners in eight waves with groups of 16. A player, bag and
inner item were read after each group, then for every owner once the
writes were complete. The data comes from the
[Rust fixture](../crates/storage/bace-db-sqlite/src/owned_saves/comparison/workload.rs).
Each run checked the final version and exact payload bytes of all 750 objects
after reopening. Times are **milliseconds**, converted from the
[per-run microseconds](journal-portable.csv).

| Pair | Backend | Owners saved/s | Wave to ack p99 | Group service p99 | Read after group p99 | Warm tree p99 |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| SQLite | Rust V3 | 2,554 | 133.14 | 19.93 | 0.024 | 0.008 |
| SQLite | Rust SQLite | 1,016 | 322.89 | 31.95 | 1.052 | 0.800 |
| Pressure | Rust V3 | 756 | 389.75 | 53.18 | 0.029 | 0.007 |
| Pressure | Rust SQLite | 95 | 5,320.91 | 833.25 | 1.780 | 12.966 |
| PostgreSQL | Rust V3 | 2,750 | 119.05 | 16.93 | 0.025 | 0.010 |
| PostgreSQL | psycopg | 2,359 | 129.03 | 14.44 | 2.174 | 0.837 |
| MariaDB | Rust V3 | 2,265 | 199.03 | 24.43 | 0.025 | 0.006 |
| MariaDB | PyMySQL | 1,558 | 171.63 | 17.88 | 0.663 | 0.330 |

The Rust SQLite pairing used the real save checks with test-only grouping.
On this disk the journal saved 2.51 times as many owners per second at
the median. SQLite reopened through the first player lookup in 2.64 ms
versus 13.55 ms for V3. The recovery probe reopens for exact inspection.
It excludes startup takeover, which also has to persist lease changes.
The later batching of startup fences does not run in this timed workload.

All runs used a shared x86-64 Linux machine with local ext4 NVMe storage.
Other server processes and builds were active. The pressure wrapper ran
for 166 seconds with four writers performing 18,216 syncs in total. It
covered setup as well as timing. Both Rust writers used full sync.
The slowest journal group under pressure took 894 ms. The longest worker
checkpoint took 175 ms. There were three journal checkpoints per run and
no hard-limit waits. Across the three pressure runs, 200 SQLite owners
waited over five seconds to start service versus zero on V3. These are
synthetic back-to-back waves, not a production save deadline guarantee.

Pressure throughput ranged from 257 to 1,534 owners/s on V3 and 94 to 121
on SQLite. The [earlier V2 study](journal-rolling.md) found higher median
throughput on SQLite under pressure and also measured official ACE.
Background work and storage contention varied. These studies cannot
isolate the effect of changing journal versions. Run both engines on the
target host before selecting a storage policy.

PostgreSQL 16.2 with psycopg 3.3.11 and MariaDB 13.1.2 with PyMySQL 1.2.4
used local Unix sockets and disposable tables. The services remained up
with their own caches across reconnects. In this historical CSV, adapter
`reopen_us` means client reconnect and first tree read. The runner now
calls that field `reconnect_us`. Both had lower median p99
group service than V3 in their pairings. The generic adapters perform a
simpler transaction and include driver overhead. MariaDB here uses the
benchmark table, independent of the official ACE schema. MySQL has a driver
option but was not tested against a MySQL server. The raw CSV also includes
a separate two-pair Python SQLite smoke test with 73 owners, three waves
and groups of eight. Its small sample had faster median warm p99 reads on
Python SQLite. Keep it separate from the 250-owner comparisons.

## Does login scan the journal?

No. Opening the journal validates the checkpoint and replays the tail once.
V3 keeps a lowercase name-to-alias hash map and a layered alias index in RAM.
The latter supplies the file, byte offset, length, digest and lease. A tree
read follows that owner's child links. Cost grows with the requested
inventory and payloads, without walking other players or old versions.
The restart scan and those resident indexes are the tradeoff.

The [name probe](../crates/storage/bace-db-sqlite/src/owned_saves/comparison/names.rs)
looked up just the character ID. SQLite 3.46.0 reported
`SEARCH players USING INDEX player_active_name (canonical_name=?)`.
Both sides lowercased the input. Five alternating runs after warmup each
checked 2,000 hits across 250 characters and 250 misses for one absent name.
The table gives the median of each percentile in microseconds.
[Rerun timings](journal-name-rerun.csv) are in nanoseconds.

| Backend | Hit p50 | Hit p99 | Miss p50 | Miss p99 |
| --- | ---: | ---: | ---: | ---: |
| V3 in-process name index | 0.100 | 0.162 | 0.075 | 0.115 |
| SQLite via SQLx pool | 30.318 | 788.604 | 29.802 | 720.990 |

The [earlier run](journal-name-lookup.csv) is available separately.
The comparison includes the cost of the SQLx worker and pool on a busy
machine. The in-memory lookup includes a read lock but no disk access or
worker handoff. These timings do not measure password authentication,
loading a player, acquiring a lease or adding an actor to the world.

The live [account lookup](../crates/storage/bace-db-sqlite/src/accounts.rs)
uses the configured backend’s canonical name index. Character selection
[already supplies the ID](../crates/application/bace-runtime/src/game_login.rs).
The server verifies that the authenticated account owns it, checks the
character lease and durably begins loading before world admission. V3
supplies no account authentication. A name match grants no permission.

## CPU placement

The benchmark inherits process affinity. On the test i7-14700F, Linux
reported logical CPUs 0–15 in `cpu_core/cpus` and 16–27 in `cpu_atom/cpus`
under `/sys/bus/event_source/devices`. Both sets were allowed. In three
additional unpinned journal runs, a separate sampler polled each worker's
`/proc/<pid>/task/<tid>/stat` processor field at approximately 1 ms intervals
and counted intervals in which `schedstat` runtime advanced. It observed
the writer on E-cores in 323 of 1,812 samples and the checkpoint worker
in 16 of 78. These observations include fixture setup. They show scheduling
on both types of core and cannot quantify CPU time or establish an affinity
policy. The [runner guide](../crates/storage/bace-db-sqlite/benchmarks/README.md#cpu-placement-on-linux)
includes commands to restrict the two embedded engines to either set.

## Live storage

[CP05](journal-v5.md) now owns player operations by default. SQLite is
selectable. The V3 test isolates an earlier implementation. Its lookup
and grouped write times do not predict live world entry. The
[storage API](storage-api-design.md) defaults to off.
