# Rust journal versus SQLite for routine saves

The [rolling checkpoint follow-up](journal-rolling.md) measures V2 against
this synchronous V1 control, grouped SQLite and official ACE under disk pressure.
The figures below describe the original V1 experiment.

## Decision

Continue testing the Rust journal. Keep SQLite as BetterACE's production
database. On this Linux host the journal's median throughput was **2.26×**
SQLite's on the primary workload. Median p99 time to a durable acknowledgment
fell **2.9%**. These medians meet the proposed 20% throughput and non-regressing
p99 thresholds. Tail latency remains uncertain. The journal improved p99 in
three of five pairs. Its slowest checkpoint stalled the writer for 4.64 seconds.

The [journal contract](../crates/storage/bace-db-journal/README.md) covers
existing frozen player and nested inventory saves with fixed leases.
[SQLite's grouped comparison](../crates/storage/bace-db-sqlite/src/owned_saves/comparison.rs)
uses the production SQLx validation and update path and a savepoint for each
owner in a multi-owner transaction. SQLite also checks restrictions for other
registered domains. This measures the two implementations over their common
workload. It cannot separate SQLx scheduling cost from SQL execution or prove
that a journal can replace all relational constraints.

## Primary workload

Each run has 250 owners, eight consecutive waves and a maximum of 16 owners
per commit. Each owner has a PlayerSaveV6 with 3,900 UI bytes and two nested
ItemSaveV5 records. Every fourth owner changes its inner item along with its
player. The clean bag participates as an ancestor. Each wave is an already
due burst equivalent to one save interval. The benchmark omits idle time
between waves. Each engine makes 128 durable commits for 2,000 owner saves.

All times below are milliseconds. The request clock starts when its wave
enters the queue and stops after the group returns. Service includes validation,
I/O and any checkpoint before that group. Percentiles use nearest rank per
owner. Each summary cell is the median of the five run-level measurements.

| Metric | Rust journal | SQLite WAL + FULL |
| --- | ---: | ---: |
| Owners saved per second | 1,511 | 668 |
| Time to acknowledgment p50 | 60.35 | 178.57 |
| Time to acknowledgment p95 | 284.71 | 450.67 |
| Time to acknowledgment p99 | 484.35 | 498.70 |
| Queue wait p99 | 437.59 | 472.03 |
| Service p99 | 52.02 | 90.94 |
| Process CPU time for all writes | 70 | 1,040 |
| Peak writer RSS including fixtures, KiB | 14,152 | 19,876 |
| Kernel-accounted bytes written | 11,984,896 | 13,500,416 |
| Open database footprint, bytes | 2,941,204 | 6,754,216 |
| Reopen through first load | 9.00 | 26.55 |

The 2 MiB checkpoint threshold deliberately forces three journal checkpoints
and 29 replayed groups per primary run. The journal makes 128 group file syncs,
three checkpoint file syncs and three directory syncs. SQLite retains its
normal WAL autocheckpoint policy. We count SQLite commits. The harness does
not instrument SQLite's internal synchronization calls or checkpoint counts.
The journal index capacity accounts for at least 78,848 bytes across 750
objects. Process RSS includes the fixture generator, prebuilt requests,
libraries and temporary checkpoint state. The disk figures include the open
SQLite database, WAL and shared memory or the current journal generation.
Peak compaction disk space also includes the replacement file.

| Pair | First writer | Journal saves/s | SQLite saves/s | Journal p99 | SQLite p99 | Longest journal checkpoint |
| ---: | --- | ---: | ---: | ---: | ---: | ---: |
| 1 | Journal | 126 | 110 | 5,922 | 4,049 | 4,640 |
| 2 | SQLite | 3,205 | 612 | 97 | 499 | 21 |
| 3 | Journal | 1,511 | 668 | 484 | 524 | 21 |
| 4 | SQLite | 1,394 | 870 | 490 | 300 | 22 |
| 5 | Journal | 2,775 | 813 | 162 | 332 | 25 |

In pair 1, 154 journal requests waited over five seconds before service.
No SQLite request did so in the primary series. The journal exceeded the
throughput target in four pairs. The medians alone obscure disk pressure.
The comparison cannot establish an upper bound on lost work during outages.

## Batch size and contention

One 250-owner wave per process, five repetitions per engine and size,
64 MiB journal threshold, no journal checkpoint. Throughput is owners per
second. Larger groups reduce synchronization frequency at the cost of
holding the shared writer for more work. The experimental default stays
at 16 pending evidence on competing critical operations.

| Maximum group | Journal saves/s | SQLite saves/s | Journal p99 ms | SQLite p99 ms |
| ---: | ---: | ---: | ---: | ---: |
| 1 | 1,101 | 386 | 226.0 | 643.3 |
| 4 | 3,763 | 865 | 65.2 | 286.0 |
| 8 | 6,657 | 1,055 | 36.9 | 234.9 |
| 16 | 12,649 | 1,213 | 19.8 | 206.1 |
| 32 | 20,546 | 1,200 | 12.2 | 208.4 |
| 64 | 24,437 | 1,257 | 10.2 | 198.9 |

In a separate hot-owner case, 16 owners submit 128 consecutive waves at
group 16 with a 2 MiB checkpoint threshold. Median throughput was 7,957
versus 1,030 saves/s and p99 was 5.94 versus 36.80 ms. These short bursts
and the primary runs saw different host loads. Compare engines within each
series. A separate dirty coordinator regression injects newer revisions
while old replies are pending, fills capacity and checks oldest-first service.

## Scale

A single queued wave with 16 owners per group and the default 64 MiB
threshold. None of these waves forced a journal checkpoint. Each cell gives
the journal value followed by SQLite. Entries show medians across five runs.
The last column counts owners whose batch started over five seconds after
submission. These are burst tests on a shared host.

| Owners | Saves/s | p99 ms | Reopen ms | Peak RSS MiB | Waited over 5 s |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 250 | 14,027 / 1,373 | 17.8 / 182.1 | 4.9 / 2.3 | 6.0 / 12.1 | 0 / 0 |
| 500 | 10,089 / 943 | 48.9 / 519.9 | 10.4 / 3.2 | 7.1 / 13.4 | 0 / 0 |
| 1,000 | 1,923 / 592 | 518.5 / 1,670.5 | 20.1 / 19.0 | 9.4 / 15.5 | 0 / 0 |
| 5,000 | 771 / 204 | 6,472.5 / 24,406.8 | 89.8 / 38.3 | 28.7 / 31.0 | 1,176 / 2,840 |
| 10,000 | 3,319 / 377 | 2,992.2 / 26,208.5 | 164.1 / 69.8 | 52.7 / 52.8 | 0 / 7,360 |

The faster 10,000-owner median coincided with lower disk contention than
the 5,000-owner series. It does not establish improved scaling. At 10,000,
one journal wave had 5,360 owners waiting over five seconds. Its p99 was
11.73 seconds. The median hides that spike. Reopening the journal scans
30,000 checkpoint records and replays 625 groups at this size. SQLite
reached the first load sooner in the median at every scale tested.

[All 130 writer measurements](journal-measurements.csv) include per-run
latencies, resource use, commit counts and recovery timings for all profiles.

## Reproduction and limits

Use a local disk directory separate from any shard. On this host the default
temporary directory is tmpfs. From the repository root, run the following commands on Linux.

```sh
mkdir -p .local
TMPDIR="$PWD/.local" cargo test --release -p bace-db-sqlite --test journal_cost -- --ignored --nocapture
export BACE_JOURNAL_DISK="$PWD/.local"
export BACE_JOURNAL_RUNS=5
for profile in primary hot groups scale
do
    BACE_JOURNAL_PROFILE="$profile" cargo test --release -p bace-db-sqlite --lib compare_journal -- --ignored --nocapture
done
```

The [test driver](../crates/storage/bace-db-sqlite/src/owned_saves/comparison/measurements.rs)
launches a fresh child for each timed case, alternating launch order in each
pair. Keep the test executable unchanged until all children finish. A separate
build replacing the executable interrupted an exploratory run. The first 64
complete pairs used a fixed copy of the release test binary, SHA-256
`d6ea5e4c8d3357f532eae0fe9d06707bfec6076f3226b12789a356abf368a8f6`.
The last SQLite run matched every changed row but the subsequent untimed
quick_check hit the connection's 30-second request deadline. Both halves of
that pair were discarded. The replacement pair uses the same writer workload,
a separate 180-second limit for offline quick_check and explicit file unlock
on handle drop, outside the timed path. Its binary SHA-256 is
`7d41fb6ea737f1dfdebb782bfffa9e69c6290c953ad03ba2f782d67361426407`.
Reproduce that pair with
`BACE_JOURNAL_PROFILE=large BACE_JOURNAL_RUNS=1`. The CSV numbers pairs
from zero, with the replacement assigned run 4 for 10,000 owners.
The writer exits without destructors. The parent reopens through the first
player load, checks every changed row against the fixture generator’s final
bytes and CAS versions, and runs SQLite quick_check. This is a process restart
with uncontrolled OS page cache. It does not simulate physical power loss.

The [fixture](../crates/storage/bace-db-sqlite/src/owned_saves/comparison/workload.rs)
uses deterministic synthetic aliases, GUIDs, online leases and a single
reserved connection with foreign keys, WAL and FULL synchronization. The
journal receives the same identities, versions and bytes. A frozen input
wave skips intermediate mutation revisions to model coalescing. Capture
timing covers fixture construction and encoding only. Setup, capture,
verification, reopen and shutdown are outside write throughput. In the
raw results, `wait99_us` measures time queued, `service99_us` includes the
synchronous maintenance gate, and `overdue_5s` counts requests waiting
over five seconds after submission. This differs from the runtime metric
measuring lateness from the first dirty mutation. The experiment excludes
gameplay capture delays, contention for character reservations and network
work. No numbers here establish player capacity.

Linux x86-64, Intel Core i7-14700F, 28 logical processors, 31 GiB RAM,
ext4 on NVMe, Rust 1.96.1 release mode. Concurrent builds and paging caused
large variation. Linux process CPU uses user plus system ticks at 100 Hz,
peak RSS uses VmHWM and write accounting uses /proc/self/io write_bytes.
A zero tick delta is below the sampling resolution. On other platforms
unavailable OS counters are marked `na`. Journal-only counters are inapplicable
to SQLite. No macOS or Windows durability or performance claim is made.

## Optimization evidence and next checks

The earlier [raw append probe](login-performance.md) was rerun for three
repetitions on disk. For 1,000 × 4 KiB records the median times were 2.292 s
for individual appends and 2.833 s for individual SQLite CAS updates. Grouping
16 took 183 ms and 350 ms respectively. That probe omits hierarchy validation,
replay and checkpoints.

A 497-sample Linux user CPU profile of the initial journal writer, including
setup and fixture construction, attributed 34% to SHA-256 block processing
and 31% to character UI deserialization. The storage codec now copies a
length-checked borrowed Postcard byte span in one operation. A literal V1
fixture checks encoding, high bytes, truncation and the decode limit. The
journal also avoids a redundant envelope hash before typed decoding. A single
synchronized generation and rename replaced separate manifest and generation
publication, reducing Unix checkpoint sync calls from five to two. Median
journal CPU for the primary workload went from 100 ms in the first prototype
to 70 ms here. These were separate runs under different host loads, so the
measurements do not isolate any one optimization.

Repeat on an idle host and under controlled disk contention before considering
live integration. In particular, test whether incrementally preparing checkpoints
can bound foreground stalls and how grouped SQLite performs with set-based
validation. A replacement would still need durable operation receipts,
relational constraints for ownership changes, session fencing, migration and
independent crash validation on each target platform.
