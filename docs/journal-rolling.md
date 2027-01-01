# Rolling checkpoints and player reads

For fresh character storage and additional database drivers, see the
[V3 results and runnable comparison](journal-portable.md).

## Decision

Keep SQLite in production. The [experimental V2 journal](../crates/storage/bace-db-journal/README.md)
removes the foreground wait for a checkpoint to finish under ordinary load.
It also lets one reader load a committed player and inventory during a write.
The disk can still hold up a durable save. A full log applies backpressure,
and the experiment lacks the session transitions, economic operations and
migration needed for a live replacement.

## Reading a player after each save group

The figures are medians of five runs per row. Times are milliseconds.
The read during saves starts **after** the preceding group finishes. The
warm sweep reads all 250 owners once after the timed writes.

| Disk load | Backend | Owners saved/s | Durable group service p99 | Wave to acknowledgment p99 | Read during saves p99 | Warm sweep p50 | Warm sweep p99 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Ambient | Synchronous V1 | 2,487 | 34.05 | 140.96 | 0.032 | 0.005 | 0.011 |
| Ambient | Rolling V2 | 2,571 | 25.12 | 135.19 | 0.035 | 0.005 | 0.010 |
| Ambient | SQLite WAL FULL | 670 | 146.13 | 688.66 | 1.473 | 0.060 | 1.862 |
| Ambient | ACE / MariaDB | 2,097 | 9.21 | 127.09 | 6.418 | 3.007 | 5.639 |
| Pressure | Synchronous V1 | 577 | 192.40 | 611.74 | 0.113 | 0.005 | 0.009 |
| Pressure | Rolling V2 | 530 | 124.84 | 749.50 | 0.460 | 0.004 | 0.007 |
| Pressure | SQLite WAL FULL | 631 | 59.59 | 551.48 | 1.730 | 0.093 | 10.320 |
| Pressure | ACE / MariaDB | 768 | 35.43 | 339.32 | 8.397 | 3.887 | 7.090 |

The ACE columns time a group of parallel independent saves with different
consistency guarantees and data representation. The rows give context for
the cost of loading three related objects. They cannot establish a relative
speedup for a real player entering the world.

Under pressure V2 reduced median p99 group service by 35% from V1, but
its median wave latency increased and it lost to SQLite on median save
throughput. Across the five pressured runs V2 ranged from 239 to 2,100
owners/s, V1 from 224 to 2,423 and SQLite from 66 to 666. In this profile
SQLite recorded 488 owner waits over five seconds across two runs. Neither
journal recorded any. The slowest individual V2 group took 614 ms,
compared with 277 ms on V1 and 5,001 ms on SQLite. These wide ranges
make a general throughput ranking premature.

Each journal completed three checkpoints per run in this profile. On the
pressure runs, the median longest checkpoint took 88 ms on the V1 writer
and 128 ms on the V2 worker. The longest V2 worker time reached 278 ms.
No run hit the hard log limit. These numbers include shared disk contention
and say little about wakeup latency on a dedicated server. The deterministic
pause test independently verifies that the writer can commit before
checkpoint publication. V2 trades extra file and directory syncs for
overlap, 140 syncs versus 134 in V1. Its final resident index capacity
estimate was 154,944 bytes versus 115,520. This excludes allocator overhead
and temporary worker buffers. Under pressure median reopen through the
first player load was 29.85 ms for V2, 23.47 ms for V1 and 23.62 ms for
SQLite. Startup scans the full journal checkpoint, so warm lookup costs
cannot be used to predict startup on a much larger shard.

## Reading while a group is saving

Times are milliseconds. Read completion starts at dispatch, including any
queue delay. The service column measures the reader's own work. Each sample
returns the player and both inventory records.

| Disk load | Backend | Owners saved/s | Save service p99 | Wave to acknowledgment p99 | Read service p99 | Read completion p99 |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Ambient | Rolling V2 | 997 | 145.47 | 683.89 | 0.176 | 2.056 |
| Ambient | SQLite WAL FULL | 764 | 81.55 | 422.83 | 1.880 | 2.185 |
| Pressure | Rolling V2 | 1,502 | 23.59 | 184.56 | 0.032 | 1.817 |
| Pressure | SQLite WAL FULL | 643 | 63.54 | 502.08 | 10.502 | 10.514 |

The independent reader avoids waiting for the group sync. In the pressured
serial profile, measuring from group submission through the following
read gave a median p99 of 124.86 ms for V2 and 60.70 ms for SQLite.
Concurrent dispatch brought the measured p99 below 2 ms for V2 in the median
pressure run. Its worst run-level p99 was 6.49 ms under pressure and 19.38 ms
under ambient load. The exact gain depends on host scheduling and disk
conditions. In one ambient run the V2 worker took 1.97 s and the slowest
group took 1.27 s. Neither the pressure generator nor taking the median
removes background variation. The two profiles ran at different times,
so the higher concurrent write rate cannot be attributed solely to the
reader change.

## What was timed

The [driver](../crates/storage/bace-db-sqlite/src/owned_saves/comparison/measurements.rs)
used 250 owners, eight immediately due waves, 16 owners per group and
128 commits per Rust or SQLite run. The clock includes submitting writes,
validation, durable commits, interleaved reads and draining any running
checkpoint. It excludes setup, snapshot generation, the final read sweep
and recovery. Acknowledgment latency starts when the owner's wave enters
the queue. Service starts just before the group is submitted. The last
group of each wave has ten owners. The reported service percentiles are
weighted by owner count. Each table uses the median of five separate
nearest-rank measurements, with backend order rotated between runs.
ACE was run separately on the same filesystem.

- The [entry profile](../crates/storage/bace-db-sqlite/src/owned_saves/comparison/entry.rs)
  reads the first owner after every group, then does a separate 250-owner
  sweep in a fixed permutation. Both Rust paths load a player, bag and
  nested item with envelope integrity checks. The journal uses an in-memory
  children index and positional file reads. SQLite gets one recursive query
  over indexed ownership and snapshot tables under the fixed online lease.
  Both use the same PlayerSaveV6 with 3,900 UI bytes and ItemSaveV5 records.
  Every fourth owner updates the inner item along with the player.
- In the concurrent profile a dedicated thread receives one request as
  each group starts. SQLite has its own reader connection. The journal
  reader pins one tree under the shared metadata lock. The benchmark
  checks that player and inner item always have the same version and that
  the bag is unchanged. Either the complete old or new version is legal.
  The next group waits for both operations. The read clock includes dispatch
  and scheduling through completion on the reader thread. It excludes
  returning to the writer. There is no final sweep in this profile.
- Both journal versions use the same 2 MiB checkpoint trigger. V1 performs
  all maintenance on the writer. V2 uses one background checkpoint and
  can keep appending to its prepared log. SQLite uses WAL, FULL sync and its
  default autocheckpoint policy. Grouping uses production save validation
  with test-only savepoints. Production still commits one owner at a time.
- Each Rust or SQLite child exits with its files open. The parent reopens,
  checks the first player, verifies the final changed bytes and versions
  and runs SQLite quick_check. [Fault tests](../crates/storage/bace-db-journal/src/tests.rs)
  pause a checkpoint before publication, hold an unsynced write, force
  bounded backpressure and exit before and after the rename with a newer
  acknowledged group in the other file. This tests process failures.
  Physical power loss and non-Linux filesystems remain unverified.

## Official ACE reference

The [probe](journal-probe/Program.cs) calls unmodified
[ShardDatabase at the BetterACE pin](https://github.com/ACEmulator/ACE/blob/47edade3bd3f6044b676d4eb877c4965c7eda62b/Source/ACE.Database/ShardDatabase.cs#L225-L268)
from the official Release build using .NET 10 and an isolated local
MariaDB 13.1.2 Unix socket, with InnoDB flush-on-commit set to 1. The
750 synthetic biotas use the official ShardBase schema. It calls
`GetBiota` and [`GetPossessedBiotasInParallel`](https://github.com/ACEmulator/ACE/blob/47edade3bd3f6044b676d4eb877c4965c7eda62b/Source/ACE.Database/ShardDatabase.cs#L439-L502)
for the same player, container and nested item counts, including a wielded
item lookup. A 3,900-character ASCII string stands in for the larger player
payload. The inventory and all 313 changed final values are checked.
The ACE test uses the same loop sizes, warms the API and takes five runs
within one process. A separate reproduction check after packaging the probe
ran during other workspace validation. It verified all 313 changed values
again and measured 828 owners/s and 9.25 ms warm read p99 at the median.
That check is outside the 60-run matrix. It illustrates the sensitivity of
the ambient results to unrelated work on the host.

[`SaveBiotasInParallel`](https://github.com/ACEmulator/ACE/blob/47edade3bd3f6044b676d4eb877c4965c7eda62b/Source/ACE.Database/ShardDatabase.cs#L342-L382)
saves the changed player and item as independent objects. It uses EF
materialization, per-object contexts and parallel writes. It lacks the
same owner-wide CAS and atomicity contract. Its timing includes changing
the strings. The two BetterACE implementations use prebuilt requests.
Treat the ACE measurements as a separate storage reference. The experiment
does not time full character loading, login fences, world admission, client
traffic, game simulation or an ACE session. See the separate
[login measurements](login-performance.md).

## Reproduction and limits

See the [commands and fixture](journal-probe/README.md) and
[raw runs](journal-rolling.csv). `journal` is synchronous V1, `rolling` is
V2. `mixed99_us` times the read itself. `behind99_us` starts at group
submission and ends at read completion. Under `entry` this includes
waiting behind the save. In `concurrent` the read overlaps it.
`max_checkpoint_us` measures foreground compaction in V1 and elapsed worker
time in V2. SQLite checkpoint times are unavailable. Zeros for inapplicable
counters and empty ACE columns are unmeasured. `rate` counts owners per
second. `overdue_5s` counts queue waits over five seconds from wave submission,
distinct from age since a player's original mutation.

Linux x86-64, ext4 on NVMe, Intel i7-14700F, 31 GiB RAM, Rust 1.96.1
release test binary SHA-256
`d083b66671d594f88d470b8b9f3ae3c7ca63c6f4911a6188fafe8e66340a5444`.
Background builds, other processes, paging and the OS page cache were
uncontrolled. The ambient rows omit the deliberate stress writers. They
are not idle-machine measurements. The pressure runs add four writers
repeatedly writing 128 KiB and syncing after every write on the same disk.
The Rust and SQLite pressure window lasted 147.58 seconds with 24,313
scratch syncs. The separate ACE window lasted 36.94 seconds with 19,532.
This difference in completed work illustrates how much available disk
capacity varied. Repeat on a dedicated host with fixed I/O limits and
larger real-world inventory distributions before tuning production budgets.
