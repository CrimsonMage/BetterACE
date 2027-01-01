# BetterACE login, logout and storage measurements

## Workload and controls

The original local report is `.local/mixed-load/entry-scale-comparison.md`.
It measures authentication and roster delivery, a ready barrier, one burst
of character selections, 15 seconds at full occupancy with fresh pings, and
normal LogOff back to the roster. Times below are seconds. The selection
interval starts after the final offer. It excludes the ready barrier.
These Linux loopback measurements do not establish retail client performance,
mixed gameplay throughput or a supported shard population.

The reference is [official ACE at the pinned revision](baselines.toml)
with its detached MariaDB included. The rerun uses the recorded CPU placement
(game on 20 and 21 with a two-core quota, driver on 23), approved local DATs,
accepted pack and a separate SQLite file per run. Other host activity and
paging varied. The ACE numbers are historical, so small differences need
paired repetitions. The original 250-player run used an earlier driver.
For the rerun the 250 seed is a backup of those offline characters. The
500 and 1,000 seeds are the original pre-run backups. No player data,
credentials or proprietary assets belong in the report.

The strict driver SHA-256 is
`0554035cc565df04c6359e2563a0837c391c823a28c6587815a90cbcc8e5e685`.
To repeat with the approved private fixtures, restore an offline seed into
a fresh working directory, point a copy of the corresponding comparator
configuration at it and bind an unused loopback port pair. Start the release
`bace-server serve` with that configuration. Run
`game_runtime::tests::entered::comparison::mixed::compare_preseeded_initial_entry_over_udp`
with `BACE_COMPARE_ADDRESS`, `BACE_COMPARE_PLAYERS` and
`BACE_COMPARE_INITIAL_SELECTION_BURST=1`. Use the original sampler
`.local/mixed-load/measure.py` with the new PID. Check occupancy, ping
responses, roster returns and socket drops before graceful shutdown.
Check offline ownership, the total login increment and SQLite
`quick_check` on the closed copy. A shutdown drain cannot count as a
successful client LogOff.

## Results and limits

The recorded comparison lost at 250 on entry, at 500 on the ready barrier,
and at 1,000 on authentication, entry and successful logout. A timeout
is a failure even if shutdown eventually saves everyone.

| Players | Build | Auth + roster | Ready | All entered | Entry p50 | Entry p95 | LogOff | Roster returns |
| ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 250 | ACE | 10.592 | 0.018 | 15.950 | 9.241 | 15.402 | 126.931 | 250 |
| 250 | Original report | 8.607 | 0.030 | 16.993 | 10.357 | 15.621 | 46.862 | 250 |
| 250 | Strict control | 10.980 | 0.034 | 23.762 | 10.513 | 21.701 | 34.008 | 250 |
| 250 | Lifecycle | 8.226 | 0.024 | 9.382 | 6.346 | 9.093 | 11.298 | 250 |
| 250 | Burst and snapshot changes under disk pressure | 11.025 | 0.094 | 188.927 | 77.850 | 175.553 | timeout | 37 |
| 250 | Detach scheduling under disk pressure | 8.551 | 0.090 | 12.253 | 8.787 | 12.009 | timeout | 38 |
| 250 | Flat index under disk pressure | 11.096 | 0.022 | 40.002 | 28.392 | 39.723 | 167.323 | 250 |
| 250 | Flat index repeat | 8.787 | 0.017 | 17.321 | 11.959 | 17.055 | 8.625 | 250 |
| 250 | Flat index closing series | 9.481 | 0.020 | 13.985 | 9.516 | 13.688 | 10.778 | 250 |
| 500 | ACE | 25.975 | 0.035 | 36.717 | 21.953 | 35.206 | 150.532 | 500 |
| 500 | Original report | 20.121 | 4.278 | 28.313 | 13.827 | 26.717 | 57.618 | 500 |
| 500 | Lifecycle | 15.706 | 4.276 | 16.819 | 8.543 | 15.987 | 27.334 | 500 |
| 500 | Detach scheduling under disk pressure | 17.959 | 0.118 | 212.602 | 182.162 | 210.379 | 180.643 | 500 |
| 500 | Flat index | 15.211 | 0.037 | 13.522 | 8.618 | 13.081 | 21.032 | 500 |
| 1,000 | ACE | 36.631 | 8.280 | 63.586 | 34.942 | 60.903 | 150.564 | 1,000 |
| 1,000 | Original report | 37.513 | 4.321 | 340.341 | 49.481 | 300.472 | timeout | 31 |
| 1,000 | Lifecycle | 37.898 | 4.316 | 111.916 | 36.284 | 98.830 | timeout | 774 |
| 1,000 | Flat index | 30.330 | 0.091 | 43.196 | 30.545 | 41.581 | 50.398 | 1,000 |

The [README](../README.md#benchmarks) selects the lowest entry time among
runs with full occupancy, fresh ping responses and all expected roster
returns at each size. It keeps each run's other metrics together. For
example, the 250-player repeat recorded a shorter logout but slower entry
than the selected lifecycle run. The selected lifecycle server SHA-256 is
`3a4527f6a24f586cddcffa09a0281196ac60672da3e5abf6e5f6c757affadae3`.

The strict control uses the previous 1,000-player server binary with the
same 250 seed and driver as the new runs. The lifecycle build includes
waker, loading, writer and save dispatch changes. The next build also
includes UDP, ingress, combat and snapshot changes. The 250-player
disk-pressure run on that build saw zero kernel drops, but the region
stage reached 101 seconds for one player. All 250 eventually entered and
answered pings. Only 37 returned before the deadline. All 250 subsequently
logged an Offline receipt on graceful shutdown. A follow-up scheduling
fix gives logout a turn after a delayed save receipt before refilling
routine captures. In this follow-up the 250-player run returned 38
rosters before timeout. All 250 subsequently reached Offline and the
closed database passed quick_check. All 500 clients in the larger run
returned to the roster with zero kernel drops or retransmissions. Entry
and logout still lost to ACE. Other builds were paging heavily, and the
storage worker was observed waiting on filesystem writes. These runs
include the first directory scan prototype before the final flat index.
They cannot isolate the effect of the scheduling change.

The flat index runs used release server SHA-256
`51f12f4464677b99515ee9e72c5dee243dba0c6155d2eccdef05721fb5a77366`
with the new record layout and direct reads before the final changes to
scan buffer placement, adaptive read length and the allegiance reply.
Three 250-player runs used the same seed and binary. All clients
responded to fresh pings and returned to the roster. Both UDP sockets showed zero drops and the driver recorded no
retransmissions. All ownership rows were Offline after shutdown, the
login increment was exactly 250 and SQLite quick_check passed in each.
Under less disk pressure the first repeat improved authentication and logout
versus ACE, but entry remained 1.371 s slower. The adaptive reader has separate
paired measurements below. A clean-host full-scale win is unverified.

The closing series ran at 1,000, 500 and 250 players in that order,
with separate private databases and a fresh server process each time.
The last 250-player run beat the ACE reference for authentication, total
entry, entry p95 and logout. Its entry median was 275 ms slower and the
ready barrier was 2 ms slower.
At 500, entry took 63% less time and the ready barrier was 2 ms slower
than the historical ACE run. That small gap is within the observed
run-to-run variability. All 500 clients returned in 21.032 s with zero
retransmissions and the offline ownership, login count and database
integrity checks passed.

At 1,000 the flat index build cut authentication time by 17%, cut selection
to entry by 32% and reduced the p95 from 60.903 to 41.581 s against
historical ACE. All 1,000 responded to pings, all returned to the roster
and the two sockets reported zero drops. The driver saw no retransmissions.
The closed shard passed quick_check, the login counter sum increased by
1,000 and all ownership rows were Offline. The original BetterACE report
recorded only 31 roster returns. The faster return includes ACE's
six-second policy per departure wave.

Mean CPU is in cores. RSS and proportional set size plus proportional swap
are in MiB, including the database. Use the latter for footprint comparisons
because swapping depresses RSS. Sample from one second after the start of
the steady window through its end, as in the original sampler. Under disk
pressure the detach runs only yielded two and three complete PSS samples
respectively. Each flat index run yielded three. Treat the PSS values
as indicative.

| Players | Build | CPU | RSS | PSS + swap |
| ---: | --- | ---: | ---: | ---: |
| 250 | ACE | 0.234 | 788.043 | 1,298.615 |
| 250 | Original report | 0.882 | 482.172 | 567.537 |
| 250 | Strict control | 0.677 | 173.014 | 562.828 |
| 250 | Lifecycle | 0.688 | 597.832 | 595.011 |
| 250 | Burst and snapshot changes under disk pressure | 0.585 | 251.513 | 553.815 |
| 250 | Detach scheduling under disk pressure | 0.576 | 529.163 | 579.409 |
| 250 | Flat index under disk pressure | 0.670 | 441.876 | 574.955 |
| 250 | Flat index repeat | 0.633 | 301.252 | 554.982 |
| 250 | Flat index closing series | 0.696 | 268.065 | 536.488 |
| 500 | ACE | 0.418 | 1,373.454 | 1,368.483 |
| 500 | Original report | 0.757 | 567.283 | 658.418 |
| 500 | Lifecycle | 0.815 | 696.463 | 694.758 |
| 500 | Detach scheduling under disk pressure | 0.988 | 296.642 | 674.326 |
| 500 | Flat index | 0.939 | 414.295 | 637.756 |
| 1,000 | ACE | 0.678 | 1,751.421 | 1,812.495 |
| 1,000 | Original report | 1.318 | 670.766 | 877.865 |
| 1,000 | Lifecycle | 1.021 | 271.874 | 858.347 |
| 1,000 | Flat index | 0.969 | 662.138 | 849.405 |

The lifecycle measurements use about 49–54% less memory than the ACE
reference, with higher CPU use. They reached full occupancy and ping
responses at all three sizes. They do not establish a win across scenarios.
The next matched comparison should alternate binaries on an otherwise
idle host, report at least three repetitions and separate cold pack
faults, SQL commit latency and retransmission recovery from admission CPU.

### Memory breakdown

These are the [README runs](../README.md#benchmarks), selected by fastest
complete world entry at each size. Each memory cell is **mean / highest
observed sample** in MiB during the in-world hold. The samples cover the
game and database together, including MariaDB for historical ACE and
embedded SQLite for BetterACE. Peaks exclude startup, entry and logout.

| Players | Build | Samples | Resident RAM (RSS) | Swap | Footprint (PSS + proportional swap) |
| ---: | --- | ---: | ---: | ---: | ---: |
| 250 | BetterACE lifecycle | 14 | 597.832 / 602.023 | 0.012 / 0.172 | 595.011 / 599.445 |
| 250 | ACE | 14 | 788.043 / 1,020.512 | 510.887 / 929.949 | 1,298.615 / 1,321.238 |
| 500 | BetterACE flat index | 14 | 414.295 / 427.215 | 225.983 / 230.062 | 637.756 / 640.935 |
| 500 | ACE | 13 | 1,373.454 / 1,383.078 | 13.601 / 29.871 | 1,368.483 / 1,374.085 |
| 1,000 | BetterACE flat index | 14 | 662.138 / 667.059 | 191.817 / 192.363 | 849.405 / 855.153 |
| 1,000 | ACE | 14 | 1,751.421 / 1,751.449 | 66.532 / 66.535 | 1,812.495 / 1,812.521 |

Sample counts apply to RSS and swap. The sampler recorded three footprint
samples per run, weighting shared pages by each process's share. Each
footprint peak comes from a single sample. RSS and swap can peak at
different times. At 500 and 1,000 players BetterACE used more swap than
ACE, so RSS alone overstates the savings. Including proportional swap,
the mean footprint fell by 54.2%, 53.4% and 53.1% at 250, 500 and 1,000
players respectively.

## ACE job limits and the meaning of LogOff

At ACE `47edade3bd3f6044b676d4eb877c4965c7eda62b`, under `Source/`:

* `ACE.Database/SerializedShardDatabase.cs` (queue and `DoWork`) uses
  one consumer that starts a job and waits for it to finish. The blocking
  collection has no configured queue bound. This is one active serialized
  shard job, independent of the number of pending logins.
* `ACE.Database/ShardDatabase.cs` (inventory loading) can parallelize
  work inside a job. `ACE.Common/ThreadConfiguration.cs` sets the
  database degree to the integer part of `max(1, ProcessorCount × 0.66)`
  with the standard multiplier, or one when two processors are visible.
  The legacy zero multiplier uses the processors left by world work.
* `ACE.Server/Managers/WorldManager.cs` and
  `ACE.Server/Entity/Actions/ActionQueue.cs` process a snapshot of queued
  actions. There is no single global ACE jobs limit.
* `ACE.Server/Network/Session.cs` waits six seconds before final LogOff
  messages. The [driver](../crates/application/bace-runtime/src/game_runtime/tests/entered/comparison/mixed.rs)
  permits four simultaneous departures per started hundred players. That
  gives 12, 20 and 40 slots, and roughly 126, 150 and 150 seconds of
  timer delay. BetterACE returns the roster after the durable Offline
  transition. The wall-time advantage includes this policy difference.

### What happens on disconnect?

Normal LogOff keeps the account connected at the roster. A peer disconnect
or timeout also retires the session. Neither path deletes the saved account
or character.

* The [network worker](../crates/application/bace-runtime/src/network/engine.rs)
  stops the peer. The [account registry](../crates/network/bace-session/src/accounts.rs)
  blocks a replacement until the old session finishes saving. A late
  completion for an old session cannot release its replacement.
* [Logout](../crates/application/bace-runtime/src/game_runtime/logout.rs)
  waits for outstanding operations, detaches the actor, saves the final
  snapshot and confirms the Offline lease before releasing ownership.
  A failed save can deliberately keep the account busy. A rejected load
  releases its own loading lease.
* The [simulation](../crates/simulation/bace-simulation/src/kernel/player_detach.rs)
  removes the character from the world. The [visibility service](../crates/application/bace-runtime/src/visibility_service.rs)
  queues removal for all observers and drops the departed observer's view.
  [ACE PR #4544](https://github.com/ACEmulator/ACE/pull/4544) describes
  monsters retaining stale player references. BetterACE's [monster AI](../crates/simulation/bace-simulation/src/pve.rs)
  stores a target ID and rechecks live candidates on its next targeting
  pass. A dormant monster can retain an ID without keeping a player alive.

The [entered-player test](../crates/application/bace-runtime/src/game_runtime/tests/entered.rs)
`disconnected_failed_session_saves_and_releases_online_lease` injects a
peer termination after a session failure and checks both session removal
and durable Offline state. The [UDP tests](../crates/application/bace-runtime/tests/network.rs)
cover replacement and stale completions. The timed runs above measure
normal LogOff. They do not measure long-term memory use under repeated
disconnects.

## Where the work went

* Retained I/O futures wake the adapter between timer turns. Admission
  overlaps up to 16 loading characters with at most eight cold preparation
  jobs. The simulation remains single-owner. Each ingress pass charges new
  selections against a local count instead of recounting every session.
* A diagnostic 500-player run saw 245 kernel receive drops by the ready
  barrier and 4.276 seconds to recover. Each paired UDP socket now requests
  up to 2 MiB of receive capacity when its default is smaller. The OS
  may clamp or account extra kernel memory outside process RSS. Network
  batches cap at 256 and extra passes yield to the regular adapter turn.
* In a 627-sample diagnostic profile of 1,000-player entry, two filter
  counts took about 15% and 11% of user CPU samples. Motion admission
  and retirement now use actor ranges in the existing ordered map.
  Snapshots synchronize the player's registry and owned items in key order.
  Routine ticks retain full synchronization. Inventory walks still scan
  the ordered items, sharing one parent lookup for consecutive siblings.
  Only due heartbeat clocks fetch their registry.
* The old 1,000-player post-drain diagnostic showed repeated save
  selection and an in-flight write racing a detached checkpoint. A
  single deadline-ordered pass now selects owners before cloning rows.
  Detach holds the baseline until the final capture is staged. Only staged
  detachments and shutdown bypass the five-second delay. Player lease
  transactions and routine owned saves take FIFO turns after obtaining
  connections. SQLite still enforces the lease, revision and commit fences.

## Early retail login

The approved-asset test `early_retail_login_complete_waits_for_world_entry`
reached Entered without a session failure but timed out waiting for the
allegiance panel reply. The client sends LoginComplete and a panel request
with a zero flag while entry is pending. Pinned ACE replies for both flag
values. The simulation now emits the profile before changing listener
membership and the replication owner stages Update and UpdateDone together.
If either message exceeds the batch limits the event counter stays put.
See the [source citations and golden vectors](../crates/network/bace-replication/README.md).
The separate approved-asset test passed after the fix, including durable
shutdown. The scale driver does not establish completion of this retail
sequence.

## Should a Rust journal replace SQLite?

Keep SQLite WAL with full synchronization for production under
[STORE-01](../ARCHITECTURE.md). Test group commit in the existing Rust
save worker first. The [manual probe](../crates/storage/bace-db-sqlite/tests/journal_cost.rs)
times 1,000 sequential 4 KiB writes to temporary files on one local
filesystem. It compares a raw Rust append and `sync_all` with SQLx,
one SQLite connection, an indexed revision check per row and a full WAL
commit per group. Setup, pre-seeding, last verification and close are
outside timing. Run on the intended local disk with the temporary directory
on that disk.

```sh
cargo test --release -p bace-db-sqlite --test journal_cost -- --ignored --nocapture
```

| Group | Syncs or commits | Raw append, median (range) | SQLite CAS, median (range) |
| --- | ---: | ---: | ---: |
| 1 | 1,000 | 18.403 (13.131–33.417) | 4.614 (3.445–15.921) |
| 16 | 63 | 0.349 (0.186–0.375) | 0.470 (0.442–0.639) |

Three runs per size on a busy Linux host showed substantial I/O variance.
Both paths benefited from fewer durability barriers. The raw append lacks
an index, atomic group framing, constraints, recovery and compaction.
SQLite updates a pre-existing row. Neither models a complete player save.
These timings cannot predict a database replacement speedup.

1. Prototype a bounded group of independent, already queued routine owners.
   Start with at most 16, a byte ceiling and no added wait when idle.
   Respect oldest age and reserved capacity. Separate conflicting participants,
   use savepoints for definite per-owner rejection, and release receipts
   only after the outer commit. Reconcile uncertain results before retry.
   Measure queue wait, commit time, p95 entry, logout and missed save deadlines.
2. A standalone journal would need a single writer and one authority for
   accounts, ownership epochs, unique names, GUIDs, inventory ancestry and
   slots, multi-owner CAS and idempotent operation receipts. Dual-writing
   SQLite and a flat file introduces a crash window. Keep content publication
   and accepted pack heads in their existing transactional owner.
3. Before changing storage policy, demonstrate bounded versioned frames with
   length and integrity checks, atomic commit records, checkpoint installation
   and replay. Inject interrupted writes, corruption, disk exhaustion, duplicate
   requests and crashes during compaction. Reject interior corruption, recover
   only a provably incomplete tail, and verify the same durable results after
   restart. Measure index RAM, peak compaction memory, restart latency and
   foreground stalls on each supported platform. No custom backend ships here.

## DAT startup and resource loading

The [official ACE DAT sources and golden tests](../crates/assets/bace-dat/README.md)
define the archive format. A local design comparison at revision
`a8b6e6cf261d3ab2cb18834f6d727c68d3899834` informed three decisions.

* **Archive index.** The comparison reader narrows searches by the top
  12 ID bits and reads a single block directly. BetterACE already opens
  the archives concurrently. It uses a compact prefix index and leaves
  payload caching to the OS. Keeping sector chains or decoded payloads
  for every record would increase retained memory.
* **Resource loading.** Passing metadata with a record lets the caller
  check its byte budget and read the payload with one lookup. Region
  loading, DAT distribution and table preparation now share this approach.
  It requires no additional decoded resource cache or work queue.
* **Transport.** The measured work was reading local archive sectors.
  No transfer protocol changes were needed.

The [loader](../crates/assets/bace-dat/src/archive.rs) recognizes contiguous
directory chains during the required SHA-256 scan on the retained descriptor.
It uses the original 64 KiB scan budget. The verified root walk selects
reachable entries and falls back to checked positioned reads for gaps or
misses. Temporary directory offsets are bounded and dropped at open. Rows
compact in place into a shared sorted index with one 16-byte record per ID.
Large indexes add 4,097 four-byte prefix offsets. This changes the Rust
return type of `records()` from a BTreeMap reference to a DatIndex reference.
The DAT format and saved data are unchanged.

Each payload uses a single allocation with at most one sector of extra
capacity for links. The reader batches adjacent sectors directly into the
result. It starts at up to eight sectors, doubles for consecutive runs
up to 64 KiB and falls back to a single sector after a gap. It checks
each link before consuming the next sector, detects cycles in constant
space and checks the terminal link. It retains no payloads between calls.

### Read measurements

I built the original and final readers with the same optimized Rust
compiler on Linux and pinned the probe to one CPU. Before timing, it
compared every ID, offset, size and iteration across all 885,160 entries.
It then read the first N records in ascending ID order, including checksum
work. After one warm-up it alternated which reader ran first on each of
40 pairs in one process. All payload checksums matched. Median times below
include hashing the payloads. The final reader was faster in all 40 pairs
for Cell and Portal and 35 of 40 for Language.

| Archive | N | Bytes | Old ms | New ms | Time saved | Old calls | New calls |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Cell | 32,768 | 9,543,460 | 17.574 | 13.654 | 22.3% | 52,016 | 33,143 |
| Portal | 4,096 | 8,856,441 | 7.945 | 6.492 | 18.3% | 10,824 | 4,313 |
| Language | 118 | 700,113 | 0.410 | 0.371 | 9.7% | 745 | 487 |

Separate processes measured memory to avoid counting both indexes at
once. Each opened one file and read the same sample 21 times. The table
shows the larger of two observed process peaks per build. Linux
`/proc/self/io` syscr deltas exclude the cost of reading the counter.
These calls include the fingerprint in the open column. Physical disk
I/O depends on page residency.

| Archive | Old open calls | New open calls | Old peak RSS MiB | New peak RSS MiB | Old VmData KiB | New VmData KiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Cell | 191,913 | 8,047 | 34.33 | 16.28 | 32,536 | 13,212 |
| Portal | 18,608 | 14,391 | 6.15 | 4.26 | 3,688 | 1,748 |
| Language | 26 | 19 | 2.92 | 2.87 | 272 | 216 |

The original 64 KiB stack buffer avoids a heap allocation during hashing.
A prototype that immediately read up to 64 KiB on every contiguous link
lost 3% on Language in a paired run. Its highly fragmented chains benefit
from growing the read window only after a successful run. A separate
process comparison of that prototype also produced inconsistent Portal
timing under paging, which motivated the alternating comparison.

Cold startup remains sensitive to page faults, especially for the 927 MB
Portal fingerprint. In individual runs the original Cell open ranged from
0.378 s to 167 s during concurrent builds. The final Cell opens took
0.286 and 0.313 s, with Portal at 0.672 and 0.677 s. These observations
have different cache conditions and cannot establish a cold-start speedup.
Peak reader RSS does not measure whole-server peak memory.

Set `BACE_DAT_DIRECTORY` and run each archive separately with the
[manual probe](../crates/assets/bace-dat/tests/archive.rs). The second test
compares IDs, offsets, lengths and iterations with the positioned walk.

```sh
BACE_DAT_SAMPLE=client_cell_1.dat cargo test --release -p bace-dat --test archive sample_payload_reads -- --ignored --nocapture
cargo test --release -p bace-dat --test archive verified_indexes_match_positioned_walk -- --ignored --nocapture
```

## Validation scope

* The shared checkout had other changes in progress, including housing
  and combat. The load builds used a private snapshot of the starting
  workspace with the performance edits applied. No DATs, player data or
  server configurations are included in this report.
* Live formatting and architecture checks passed. In the isolated tree
  the workspace run passed 2,451 tests, with 171 ignored by default.
  That build preceded the final read-window and panel changes. The
  final workspace Clippy check covered all targets with warnings denied.
* The adaptive reader passed the release DAT and distribution tests, the
  approved archive, table and geometry suites, and the original-reader
  comparisons above. The pinned character-table and visual DAT vectors,
  independent zlib oracle, and separate simulation, replication and group
  wire suites passed. The approved early-login and same-session reentry
  fixtures were run in separate processes because the fixture installs
  global treasure tables once.
