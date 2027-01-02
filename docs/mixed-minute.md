# 🌐 One minute of mixed BetterACE gameplay

These local UDP tests measure gameplay after all synthetic clients enter
the world. The [earlier ACE baseline](login-performance.md) covers entry, a
15-second hold and LogOff. It has no matching mixed-gameplay measurement.

<a id="clients-500"></a>
## 500 clients

On Linux with an i7-14700F and CP05, the server activated 114 landblocks.
All 500 clients answered a ping and stayed online for 15 seconds. Occupancy
then ranged from 494 to 500 during 125 roster round trips. The workload
included movement, chat, inventory, combat and looting, with 60 combatants.

| Server measurement | Result |
| --- | ---: |
| Tick work, mean / p95 / max | 14.35 / 19.71 / 33.26 ms |
| Ticks over the 30 Hz budget | 0 of 1,801 |
| RSS, min / mean / max | 1,532 / 1,624 / 1,644 MiB |
| Mean CPU | 0.65 cores |
| Mean outbound / inbound | 4.77 / 1.35 Mbit/s |
| Combined one-second peak | 10.71 Mbit/s |
| Player writes / journal transactions | 7,260 / 3,759 |

The server accepted 1,375 of 1,376 inventory moves and 27 of 29 loot
transfers. None timed out. All 500 players logged out and the server
exited normally. Reopening the journal verified all 500 saved offline,
10 player deaths and all 152 tracked item locations.

This instrumented release run used a local build based on `492b7df` and
seed `20270101`. The 60.007-second window counted ticks by start time.
Bandwidth includes IPv4 and UDP headers. The [300 server samples](mixed-minute-500.csv)
exclude the driver. An earlier 500-client build stalled unloading four
landblocks after logout. The 500- and 1,000-client runs used
different builds, so they do not isolate the effect of increasing load.

<a id="measured-run"></a>
## 1,000 clients

One Linux release run used the default CP05 journal and 1,000 private
loopback UDP clients. The game activated **224 distinct landblocks**.
Clients reported 223 occupied blocks and saw 180 distinct outdoor creatures
in 141 blocks, including entry. All 120 combatants saw targets.

The first 15 seconds held 1,000 characters in the world. All 1,000 answered
a fresh ping within 2.012 seconds. Occupancy ranged from 971 to 1,000
as players visited the roster. The driver recorded its cutoff at 60.006 s.

| Server process | Minimum | Mean | Maximum |
| --- | ---: | ---: | ---: |
| Resident memory, MiB | 2,555.64 | 2,564.97 | 2,574.36 |
| Proportional memory, MiB | 2,553.63 | 2,562.33 | 2,571.64 |
| CPU, equivalent cores | 1.009 | 1.096 | 1.339 |
| Swap, MiB | 0 | 0 | 0 |

The [300 samples](mixed-minute.csv) span 0.043–59.916 seconds. CPU
extremes use rolling intervals of about one second. One core means 100%
of one logical CPU. The game had 19 threads. Proportional memory was
sampled once per second. A second sampler measured 1.095 cores on
average and the same 2,574.36 MiB maximum RSS. Neither includes the
driver. Process disk counters increased by 20 KiB read and 102.18 MiB
written, including logs and other files.

| Activity | At the 60-second cutoff |
| --- | --- |
| Movement | Other clients observed 250 walkers, 4,915 motion updates and 5,603 position updates |
| Local chat | 3,940 sent, 28,701 deliveries to other clients |
| Combat | 1,402 attacks sent, 29 kill notices, 27 corpses observed |
| Loot | 27 opens sent, eight opens confirmed, seven of eight takes confirmed |
| Wand moves | 2,745 sent, 1,429 sack and 1,301 main-pack receipts |
| Roster visits | 250 of 250 returned and reentered, p95 3.925 s |
| Journal | 10,951 complete transactions, 9,743 player writes across 1,000 characters, 29.33 MiB appended |

The journal counters cover the sampled interval. Each counted transaction
passed the frame header and commit SHA-256 checks, sequence, TX05 record
boundaries and end marker. The CSV includes cumulative counts since the
first sample. The active tail did not rotate. This run does not measure
checkpoint stalls or maximum throughput.

**The driver could not classify 19 of 27 corpse opens.** After 18 extra
seconds for replies, eight opens had matching `ViewContents` events.
That run's driver checked for a nonzero `UseDone` error. The
[current driver](../crates/application/bace-runtime/src/game_runtime/tests/entered/comparison/mixed/gameplay.rs)
also recognizes explicit denials followed by `UseDone(0)`. The earlier
counters cannot distinguish those from missing replies. All eight item takes and all
2,745 wand moves had receipts by then. Wand receipt p95 was 491 ms with
zero rejections or timeouts. The last kill notice also arrived late.
These later replies are excluded from the timed counts.

Final LogOff took 26.982 s for all 1,000 clients. The driver reported
zero retransmissions. The server finished its own shutdown and exited
successfully. Reopening the closed journal verified all 1,000 characters
saved and offline, all 250 wand destinations and all eight loot transfers.
The metadata database passed SQLite `quick_check`.

### Controls

The shared Linux host used an Intel Core i7-14700F. The game ran on CPUs
0–19, the driver on 24–27 and sampling on 22. The guarded job had eight
cores of CPU quota, a 6 GiB soft memory threshold and no swap allowance.
No CPU throttling or memory threshold events occurred during the minute.
Authentication took 11.960 s. Staged entry took 50.256 s from first
selection to last entry, with per-character p95 of 2.417 s. Both were
outside the timed minute. The [entry comparison](login-performance.md)
uses a different selection schedule and CPU affinity.

The run used a fixed source snapshot while other workspace edits continued.
The SHA-256 digests identify the measured binaries.

* Server `a1f884a4d495b0a04cf4f058e12ba56ea5f3a97f946f79de5f72ae2112ebf6c9`
* Driver `731758de2c07b4df60c6fab319c76639a897c9db1357e3fceb55d72e880c45ad`

Recalculate the resource and journal totals with Python 3.

```sh
python3 crates/application/bace-runtime/benchmarks/minute.py docs/mixed-minute.csv
```

## Workload

Use a disposable journal with 1,000 accounts, one character per account
and starter inventories. The [populated storage test](journal-v5.md) uses
a separate 30,000-character fixture.

* Place 880 characters in groups of four across 220 outdoor landblocks.
  Choose walkable terrain without placed structures or instances and one
  starter encounter per block, with a generator name starting with
  `newbie` or `low`. Keep the accepted world pack, collision and spawn rules.
  This tests lightly populated terrain. Dense towns need a separate test.
* Assign the other 120 to 30 Academy sparring targets, four fighters per
  target. Each fighter has a distinct collision-checked position. Preload
  the training halls and wait 60 seconds after readiness.
* Stage authentication and allow 40 simultaneous entry attempts. Begin
  timing after entry and combat warmup. Record how many targets clients saw.
  The driver allows 15 seconds after entry for targets to appear and
  requires at least one.
* All clients ping and send local chat. Separate groups of 250 walk, move
  a wand between a sack and the main pack, or log off to the roster and
  reenter on the same UDP session. Combatants attack and try to loot
  tokens. A seed varies speech, inventory and LogOff timing. Walking and
  target selection follow scripts. The driver acknowledges respawn
  teleports with `LoginComplete`. It keeps sending pings every two seconds
  during the minute, treating the first reply as warmup if an earlier
  probe was outstanding. Occupancy drops during roster visits.

## Reading the results

Use the first reports at `workload_end`. The driver freezes coverage at
60 seconds. It checks movement, chat heard by other players, outdoor
creatures, kills, loot, both item destinations and completion of all
offered roster round trips. A later report allows up to 18 seconds for late
responses. The final group LogOff is separate. Check all 1,000 ping
responses, final roster returns and item ownership against the closed
journal before publishing a result. Check the server log for unresolved
save or world errors even when the traffic driver passes.

Count distinct nonplayer creature IDs from outdoor creation messages,
including entry. This measures visibility. A loaded creature can be
outside every client's view. Use entry and roster receipts for occupancy.
Player starting blocks and server-loaded landblocks are different counts.

Sample the standalone server process about every 200 ms during the minute.
Report the lowest, mean and highest sampled RSS, swap, CPU time divided by
elapsed time in cores, and disk I/O counter deltas. Brief spikes between
samples can be missed. Count complete, checksum-verified CP05 transactions
between the first and last sampled journal offsets. Count player row writes
separately. They include routine saves, inventory changes and lease
transitions. These counters cannot establish fsync latency or crash safety.

## Running the driver

Use the [approved assets](baselines.toml), a private loopback server and
`max_sessions = 1000`. Set the server's actual port below. Supply a new
private file path for the encounter plan. The exporter needs the same
`BACE_DAT_DIRECTORY` and `BACE_WORLD_MANIFEST` as the asset tests.

```sh
export BACE_COMPARE_ADDRESS=127.0.0.1:9000
export BACE_COMPARE_PLAYERS=1000
export BACE_COMPARE_ENCOUNTER_PLAN=/path/to/encounters.toml
export RUST_MIN_STACK=16777216
BACE_COMPARE_GROUPED=1 cargo test --release -p bace-runtime --lib export_standalone_encounter_plan -- --ignored --nocapture
```

Prepare a matching synthetic roster with
`provision_comparison_roster_over_udp` and position the offline characters
as described above. The driver needs the corresponding private fixture,
starter sacks and wands. The repository omits account data, saves and DATs.
Start the isolated server, then run the driver in a second terminal with
the same environment and enough file descriptors for the clients.

```sh
export BACE_COMPARE_MINUTE_SEED=20270101
cargo test --release -p bace-runtime --lib compare_mixed_retail_gameplay_over_udp -- --ignored --nocapture
```

On Linux, the [benchmark guard](benchmark-guard.md) can wrap the script
that starts both processes. Report any resource throttling and keep the
driver's CPU and RAM separate from the server samples. A one-minute run
alone cannot establish capacity for 10,240 concurrent players.

### Measure CPU and memory on Linux

Set `SERVER_PID` to the standalone game process ID. With the same seed
and environment, pipe the live driver output through the
[sampler](../crates/application/bace-runtime/benchmarks/minute.py).
Use a fresh CSV path. The report uses the server's clock ticks, RSS, swap
and process I/O counters from `/proc`. Reading an old log cannot recover
those measurements. The second command recalculates the report from CSV.

```bash
set -o pipefail
sampler=crates/application/bace-runtime/benchmarks/minute.py
cargo test --release -p bace-runtime --lib compare_mixed_retail_gameplay_over_udp -- --ignored --nocapture 2>&1 | python3 "$sampler" --pid "$SERVER_PID" minute.csv
python3 "$sampler" minute.csv
```

The sampler requires a passing driver test. It cannot verify the server
log, journal contents or shutdown. Check those separately.
