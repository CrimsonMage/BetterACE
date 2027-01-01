# BetterACE and ACE on loopback

## World entry and LogOff

Each row measures the entire group. Times are in seconds. The first three
columns of timings cover authentication through roster, the ready barrier
and the interval from the last selection to the last entry. The p95 is
the per-character interval from selection to entry. LogOff ends at the
last roster return. Every client entered and answered a fresh ping in the
15-second hold.

| Clients | Server | Auth | Ready | Entry | Entry p95 | LogOff | Mean CPU cores | Mean RSS MiB | PSS + swap MiB |
| ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 250 | BetterACE | 10.539 | 0.024 | 15.308 | 15.172 | 11.522 | 0.691 | 550.49 | 617.22 |
| 250 | ACE | 10.592 | 0.018 | 15.950 | 15.402 | 126.931 | 0.234 | 788.04 | 1,298.62 |
| 500 | BetterACE | 17.356 | 0.077 | 14.575 | 14.114 | 24.248 | 0.934 | 718.44 | 731.86 |
| 500 | ACE | 25.975 | 0.035 | 36.717 | 35.206 | 150.532 | 0.418 | 1,373.45 | 1,368.48 |
| 1,000 | BetterACE | 41.501 | 0.057 | 24.634 | 23.233 | 60.254 | 0.902 | 874.62 | 911.00 |
| 1,000 | ACE | 36.631 | 8.280 | 63.586 | 60.903 | 150.564 | 0.678 | 1,751.42 | 1,812.50 |

The earlier [pinned ACE](baselines.toml) reference includes MariaDB.
The comparisons use different test dates on a shared Linux machine, with
variable disk traffic and paging. BetterACE had three footprint samples
per hold. ACE had 13–14. Roster return measures the client experience and
does not establish shutdown behavior. ACE schedules a six-second animation
per logout wave, so the timing difference includes game policy.

The [BetterACE cohorts](login-rerun.csv) each used a fresh standalone
release process with CP05 and a separate strict UDP driver. We recreated
synthetic offline rosters and starter trees from the corresponding benchmark
fixtures, using V1 starter entities and V6 players. These are test seeds.
There is no operator migration. The release binary SHA-256 was
`83b190a927e8fb4be041c13c7006ef61df14acab3078e58e322ed5d01d0706f3`.
The game ran on CPUs 20–21 and the driver on 23, all efficiency cores.
Other tests, builds, paging and earlier draining servers varied across runs.
Each size has one completed run of this version. No fastest-run selection.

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

## ACE job limits and the meaning of LogOff

The following references use ACE `47edade3bd3f6044b676d4eb877c4965c7eda62b` under `Source/`.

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

## DAT startup and resource loading

The [official ACE DAT sources and golden tests](../crates/assets/bace-dat/README.md)
define the archive format. The server opens the archives concurrently,
retains a compact sorted index and leaves payload caching to the OS.
The [loader](../crates/assets/bace-dat/src/archive.rs) verifies archive
fingerprints and checks sector links as it reads each payload. Cold startup
depends on disk traffic and how much of each archive is already in RAM.

### Read measurements

The [latest release rerun](dat-rerun.csv) read and hashed 32,768 cell
records, 4,096 portal records and all 118 language records per pass.
After a warm-up, median times across 20 passes were 18.446, 8.982 and
0.325 ms respectively. Each archive's checksums were stable. The
independent index walk checked all 885,160 entries. The host was shared.
These timings cover local record reads and hashing. They exclude the
initial archive verification and network transfers.

Set `BACE_DAT_DIRECTORY` and run each archive separately with the
[manual probe](../crates/assets/bace-dat/tests/archive.rs). The second test
compares IDs, offsets, lengths and iterations with the positioned walk.

```sh
BACE_DAT_SAMPLE=client_cell_1.dat cargo test --release -p bace-dat --test archive sample_payload_reads -- --ignored --nocapture
cargo test --release -p bace-dat --test archive verified_indexes_match_positioned_walk -- --ignored --nocapture
```
