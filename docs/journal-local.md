# Local V3 player storage tests

The journal had the higher median save rate in **seven of eight** local
workloads. SQLite led on the pressured disk and reopened faster in five
workloads. The journal had the lower warm p99 inventory read time in every
pair. These results cover synthetic storage calls. Game login also needs
authentication, authorization, assets, network traffic and world admission.

## Run the comparison

Use Python 3.10+ and the pinned Rust toolchain from the repository root.
The [runner guide](../crates/storage/bace-db-sqlite/benchmarks/README.md)
explains the optional drivers and safe use of scratch space. The defaults
are 250 players, eight waves and groups of 16. The commands below recreate
the workload shapes. Each invocation needs a new CSV path.

```sh
mkdir -p .local
probe=crates/storage/bace-db-sqlite/benchmarks/compare.py
for row in 'solo 1 128 1' 'ungrouped 64 4 1' 'hot 16 128 16' 'typical 250 8 16' 'burst 1000 1 16'; do
    set -- $row
    python3 "$probe" --owners "$2" --waves "$3" --group "$4" --runs 4 --disk .local --csv ".local/$1.csv"
done
for mode in warm-only concurrent; do
    python3 "$probe" --reads "$mode" --runs 4 --disk .local --csv ".local/$mode.csv"
done
```

Use the [pressure wrapper](journal-probe/pressure.py) only on a disposable
test disk away from serving workloads. It runs four competing 128 KiB
write-and-sync loops during setup, timing and verification.

```sh
python3 docs/journal-probe/pressure.py .local python3 "$probe" --runs 4 --disk .local --csv .local/pressure.csv
```

## Results after the changes

Each cell shows **journal / SQLite**. Rates count owners acknowledged per
second. Latencies are milliseconds except the warm tree column in microseconds.
Each number is the median of four run-level results with alternating order.
The [raw CSV](journal-local.csv) includes the earlier build as `initial` and
the results below as `final`. Both use full sync. SQLite uses SQLx, WAL and
test-only grouped commits. The journal checkpoints at 2 MiB for multi-wave
runs and 64 MiB for one wave. Both reopen after writer process exit with
warm OS caches and verify every record, including unchanged items.

| Scenario | Saves/s | Wave to ack p99 | Group service p99 | Warm tree p99 (µs) | Reopen + first player |
| --- | ---: | ---: | ---: | ---: | ---: |
| One player | 419 / 233 | 14.78 / 13.49 | 14.78 / 13.49 | 5 / 65 | 0.67 / 1.48 |
| Ungrouped | 547 / 281 | 129.86 / 248.23 | 9.56 / 14.95 | 7.5 / 616.5 | 1.39 / 1.91 |
| 16 hot players | 4,774 / 1,348 | 15.29 / 24.38 | 15.29 / 24.38 | 5.5 / 114 | 1.86 / 2.01 |
| Typical | 4,927 / 1,304 | 66.14 / 207.85 | 16.06 / 24.58 | 7 / 358.5 | 2.78 / 2.40 |
| 1,000-player burst | 8,456 / 1,411 | 120.73 / 736.28 | 7.50 / 20.20 | 6.5 / 529.5 | 7.57 / 1.44 |
| Warm sweep only | 4,979 / 1,188 | 63.14 / 253.97 | 15.34 / 27.87 | 8.5 / 549.5 | 2.95 / 1.68 |
| Concurrent reads | 5,060 / 1,249 | 58.14 / 228.92 | 15.21 / 25.30 | 6.5 / 580 | 2.74 / 2.10 |
| Disk pressure | 881 / 992 | 306.78 / 283.06 | 42.37 / 30.71 | 7.5 / 312.5 | 29.86 / 2.18 |

The warm sweep reads each player, bag and nested item once. With one
player that is a single observation. The typical p99 read immediately
after each save group took 21.5 / 672 µs. With an independent reader
dispatched just before each group it took 17.5 / 541.5 µs, excluding
dispatch. Including dispatch, concurrent p99 took 59 / 550 µs.
The [measurement code](../crates/storage/bace-db-sqlite/src/owned_saves/comparison/measurements.rs)
also reports dispatch-to-completion time and separates the warm sweep.

The checkpoint worker now swaps the frozen indexes and releases its
retired files outside the lock. The active layer still takes priority.
A regression test pauses publication, commits a newer version and verifies
both a pinned old record and the new record before the writer polls.
A full log still applies backpressure and each acknowledged group still
waits for its own durable sync.

During the final pressure run the four competing writers completed 18,969
syncs in 62.49 seconds. V3 completed three checkpoints per run with zero
hard-limit waits. Its longest worker checkpoint took 210 ms and its slowest
save group took 110 ms. SQLite won three of four throughput pairs.
The initial pressure medians were 634 / 618 saves/s. Load changed across
runs on this shared Linux x86-64 i7-14700F with ext4 on NVMe and Rust 1.96.1.
The change in ranking shows why these separate runs cannot isolate the
effect of the checkpoint worker changes.

### Larger save groups under pressure

A [separate four-pair run](journal-pressure64.csv) raised both engines to
64 owners per group. V3 led all four throughput pairs, with median rates of
**4,632 / 1,586 saves/s** and p99 wave acknowledgment of 70.30 / 199.44 ms.
Warm p99 reads took 6 / 480 µs. SQLite still reopened faster at 2.43 ms
versus 21.79 ms for V3.

This lowered the commit count from 128 to 32 and journal syncs from 140
to 44 including three checkpoints. It also reduced the number of after-group
reads from 128 to 32. Competing writers finished 21,062 syncs in 31.24
seconds, a different rate from the earlier run. Journal rates ranged
from 2,967 to 28,347 saves/s. Try both group sizes on the intended disk
before choosing one. The default stays at 16.

```sh
python3 docs/journal-probe/pressure.py .local python3 "$probe" --runs 4 --group 64 --disk .local --csv .local/pressure64.csv
```

## Startup and durable ownership

Run the [two storage probes](../crates/storage/bace-db-sqlite/src/owned_saves/comparison/lifecycle.rs)
separately. Both use the scratch directory above.

```sh
export BACE_JOURNAL_DISK="$PWD/.local"
cargo test --release -p bace-db-sqlite --lib compare_checkpoint_reopen -- --ignored --nocapture
cargo test --release -p bace-db-sqlite --lib compare_player_sessions -- --ignored --nocapture
```

On shared SATA storage with Btrfs, the [V3 open rerun](journal-open-rerun.csv)
measured median open through first load at 1.77 ms cached and 3.66 ms
uncached for 250 players. At 1,000 players it took 4.07 and 9.48 ms.
The [64-owner session rerun](journal-sessions-rerun.csv) gave the following
medians across four pairs.

| Operation | V3 journal | SQLite |
| --- | ---: | ---: |
| Recovery | 5.40 ms | 16.99 ms |
| Login p50 | 7.26 ms | 8.40 ms |
| Logout p50 | 7.50 ms | 9.24 ms |

The [earlier cache experiment](journal-reopen.csv) alternated eight pairs after
warmup on the same fully checkpointed files, with no tail to replay.
It timed open through the first player load, then checked every name and
inventory. The [optional cache](../crates/storage/bace-db-journal/README.md#disposable-v3-lookup-cache)
reduced the median from **2.86 to 1.12 ms** at 250 players and **10.40 to
4.05 ms** at 1,000. It used 12,786 and 51,703 bytes respectively. Every open
still reads and hashes the entire checkpoint. The burst workload above
also replays uncheckpointed commits.

The session test starts with 64 online characters on disk. V3 opens and
durably revokes the interrupted leases. SQLite opens, acquires world
ownership and recovers those characters. SQLite performs additional world
ownership checks. Login times include lease lookup, begin, actor load and
durable admission. Logout includes begin, final actor save and release.
The test checks login counts and verifies offline leases, saved actors
and untouched inventory after a second reopen.

The [session CSV](journal-sessions.csv) retains the initial run, then
four blocks in before/after/after/before order and the final rerun.
In the alternating build test, four recovery frames shared one sync.
The journal median fell from 31.51 to 24.79 ms over eight pairs per build.
SQLite took 18.48 and 17.54 ms respectively. The final four pairs
measured 1.45 / 5.49 ms for recovery, 0.93 / 1.26 ms for
median login and 0.94 / 1.58 ms for median logout. At 64 owners, nearest-rank
p99 is the maximum. The changes between runs are larger than some backend
differences.

## MariaDB with a running server

Four pairs used the typical workload with PyMySQL over a private Unix
socket. MariaDB 13.1.2 stayed running with a 128 MiB InnoDB buffer pool,
flush-on-commit set to 1 and TCP disabled. Both stores were open for all
timed saves and both read sweeps. The adapter uses a simpler indexed
version-check transaction and includes Python and driver overhead.

| Backend | Saves/s | Group service p99 | After-group read p99 | Warm tree p99 |
| --- | ---: | ---: | ---: | ---: |
| V3 in the MariaDB pairing | 2,800 | 21.94 ms | 23.5 µs | 8 µs |
| MariaDB via PyMySQL | 1,864 | 18.24 ms | 474.5 µs | 286.5 µs |

MariaDB led on group service p99 in three pairs. Its 15.32 ms client
reconnect includes connecting and reading a tree while the database
server retains its caches. It says nothing about MariaDB restart time.
The [raw results](journal-local.csv) keep adapter `reconnect_us` separate
from embedded `reopen_us`. No server memory or CPU comparison is implied.

The [official ACE probe](journal-probe/README.md) ran separately against
the disposable shard on the same host, using the [pinned ACE source](baselines.toml)
and a running MariaDB. The [five runs](journal-ace.csv) had medians of
2,344 saves/s, 7.89 ms p99 group service, 6.03 ms p99 after-group read
and 5.14 ms p99 warm read. ACE loads related biotas and saves objects
in parallel with different consistency checks. The probe uses synthetic
strings as a size proxy. It cannot establish end-to-end game speedups.
