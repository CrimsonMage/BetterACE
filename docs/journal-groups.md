# 💾 CP05 grouped player saves

**CP05 won 7 of 8 paired NVMe rounds against PostgreSQL and 8 of 8
against MariaDB** at up to 16 players per commit. These are local storage
tests with ready work. Compare each pair within its own run.

## Median milliseconds for 500 saves ↓

| Disk | Pair | Backend | Single | 4 | 8 | 16 |
| --- | --- | --- | ---: | ---: | ---: | ---: |
| NVMe | PostgreSQL | CP05 | 534.12 | 156.14 | 97.38 | 57.85 |
| NVMe | PostgreSQL | PostgreSQL | 715.55 | 214.83 | 139.76 | 80.37 |
| NVMe | MariaDB | CP05 | 581.47 | 216.72 | 82.71 | 58.27 |
| NVMe | MariaDB | MariaDB | 1,774.94 | 761.17 | 460.76 | 234.92 |
| NVMe | MySQL | CP05 | 661.93 | 411.67 | 169.64 | 63.50 |
| NVMe | MySQL | MySQL | 5,675.02 | 1,705.88 | 1,945.43 | 896.26 |
| NVMe | SQLite | CP05 | 579.34 | 171.50 | 100.16 | 76.00 |
| NVMe | SQLite | SQLite | 1,788.87 | 688.02 | 541.44 | 419.18 |
| SATA | SQLite | CP05 | 1,733.52 | 420.98 | 231.54 | 123.50 |
| SATA | SQLite | SQLite | 2,137.72 | 683.52 | 425.94 | 305.32 |

Eight rounds per pair for PostgreSQL, MariaDB and SATA SQLite. Four for
NVMe SQLite and MySQL. The widths require 500, 125, 63 and 32 commits respectively.
MySQL reported a full 100 MiB redo log during untimed seeding. The test
ran under heavy disk contention and CP05 won three of four rounds at
width 16. These medians describe this setup only.

### Full UI rewrite, four rounds per pair

| Disk | Pair | Backend | Single | 4 | 8 | 16 |
| --- | --- | --- | ---: | ---: | ---: | ---: |
| NVMe | PostgreSQL | CP05 | 548.22 | 173.40 | 90.86 | 67.42 |
| NVMe | PostgreSQL | PostgreSQL | 809.40 | 293.53 | 175.72 | 139.45 |
| NVMe | MariaDB | CP05 | 198.02 | 109.36 | 59.39 | 18.61 |
| NVMe | MariaDB | MariaDB | 302.73 | 545.09 | 216.71 | 76.09 |

### Slow commits

| CP05 maximum, ms | Single | 4 | 8 | 16 |
| --- | ---: | ---: | ---: | ---: |
| SATA | 161.27 | 110.60 | 8.26 | 8.33 |
| NVMe | 229.56 | 131.56 | 189.22 | 135.43 |

These maxima cover the default workload. Disk sync can still stall writes.
The [632 ms regression](../crates/storage/bace-db-journal/src/game/tests/groups.rs)
holds a row save at the sync barrier. Account and small snapshot reads
return committed data, while the save acknowledgment stays blocked.
Lease changes and recovery queries remain ordered.

[Raw paired waves](journal-paired.csv) include median, p99 and worst commit
time per wave plus CP05 append bytes and phase totals in nanoseconds.
With 32 or 63 commits, nearest-rank p99 is the maximum.

## What ran

* The [populated fixture](journal-v5.md) uses 4,000 synthetic accounts,
  30,000 characters and 179,982 items. Each wave changes the revision of
  the same 500 distinct V6 players. Inventories stay unchanged. The default
  keeps a repetitive 3,900-byte UI blob. A separate rewrite test changes
  that whole blob using deterministic pseudorandom bytes. Neither workload
  models a mix of idle players, trades, login or game simulation.
* The [Rust test](../crates/storage/bace-db-sqlite/src/owned_saves/comparison/scale/groups.rs)
  uses open reserved writers with identity, ownership, lease and revision
  checks. CP05 uses the live API. SQLite 3.46.0 uses WAL, full sync and
  a test-only grouped writer with one savepoint per owner. Live SQLite
  commits individual requests.
* The [service runner](../crates/storage/bace-db-sqlite/benchmarks/groups.py)
  uses an indexed table with the same player and item payloads. Each group
  uses one set-based version-checked update inside a transaction. Services
  omit account, lease and ancestry tables and gameplay validation. The
  runner verifies stale-row rollback. Driver and local socket time count.
* Four rounds per series rotate widths 1, 4, 8 and 16. Each round switches
  which backend writes first. The timer starts with the prepared wave and
  ends after the final commit returns. Setup, login, snapshot construction,
  synchronization between tests and verification are excluded. Each wave
  verifies every updated version and payload. Both stores verify again
  after reopen or service reconnect.
* The CSV uses `compact` and `repeat` for the default workload and
  `rewrite` for changing options. At width 16 CP05 appended 82,537 bytes
  per default wave and 2,033,513 bytes per rewrite wave. Both used 32
  durable commits. No checkpoint completed during the timed waves.

Linux, i7-14700F, Rust 1.96.1 release, Samsung 870 EVO on Btrfs and
AGI1T0G43AI818 on ext4. The [guard](benchmark-guard.md) allowed eight
logical CPUs of time, a 6 GiB soft memory limit and no swap for the job.
PostgreSQL 16.2 used fsync and synchronous commit. MariaDB 13.1.2 and
MySQL 8.4.13 used InnoDB flush on every commit. Binary logging was off
for MariaDB and on with sync_binlog=1 for MySQL. Shared buffers or InnoDB
buffer pools were 256 MiB. Python 3.12.16 used psycopg 3.3.11 and
PyMySQL 1.2.4 over private Unix sockets. See the
[reproduction steps](../crates/storage/bace-db-sqlite/benchmarks/README.md#grouped-cp05-saves).

## Live commit behavior

The five-second autosave schedule checks for new revisions. A clean
player and inventory produce no routine saves, even after redundant dirty
notices. An [idle regression](../crates/application/bace-runtime/src/inventory_service/tests/fixture.rs)
covers twelve captures of one player with two items. An explicit accepted
replacement still increments the version. Login, logout and valuable
operations can require independent durable records.

The [worker](../crates/application/bace-runtime/src/saves/group.rs)
only groups already admitted routine owner batches in deadline order.
It never waits to fill a group. Default admission is eight requests per
lane per turn. Pending work can raise the group to 16. A group stops at
the first overlap, including a shared clean ancestor, or at 1,024 total
participants or 1 MiB of snapshot bytes. Large individual requests keep
their existing path. Offline events and valuable transactions such as
trades retain separate turns.

[CP05](../crates/storage/bace-db-journal/src/game/group.rs) stages each
owner privately. A stale lease, identity, revision or invalid replacement
rejects that owner's entire batch. Accepted replacements share one
transaction frame. Acknowledgments follow disk sync and index publication.
An uncertain outcome requires reconciliation of every affected batch.
The worker uses the existing writer thread.

[Journal fault tests](../crates/storage/bace-db-journal/src/game/tests/groups.rs)
cover torn frames, lost acknowledgments, stalled sync, cancellation,
checkpoint backpressure and recovery. [Worker tests](../crates/application/bace-runtime/tests/routine_groups.rs)
exercise deadline order, separate replies, timeout and shutdown drain.
These checks cannot demonstrate hardware power-loss safety.
