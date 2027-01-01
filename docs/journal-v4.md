# Independent Rust player storage vs SQLite

CP04 is a standalone player database. It keeps native accounts, rosters,
ownership epochs, snapshots, contained items and operation receipts in the
same journal. Live worlds now default to [CP05](journal-v5.md). There is no migration or dual write.

## Reproduce the comparison

From the repository root with Python 3.10+ and the workspace Rust toolchain,
run the following commands. Choose a scratch disk away from live saves before
using `--pressure`. Omit that flag for ambient load only. Use a new CSV path.

```sh
mkdir -p .local
python3 crates/storage/bace-db-sqlite/benchmarks/players.py \
  --disk .local --pressure --csv .local/players.csv
```

The runner builds one release test binary before timing either database.
Each load condition runs four pairs in alternating order. The pressure
phase adds four looping writers. Each syncs every 128 KiB and wraps at
16 MiB. Both backends use the same scratch filesystem. The script removes
temporary databases and fails if a pair or correctness check is missing.

## Local rerun

These [four paired runs per condition](journal-v4-rerun.csv) used the older
CP04 probe on shared SATA storage with Btrfs. Each cell gives the median
per-run p50 / p99 in ms. Reopen has one sample per run. With 64 owners
and 32 transfers the p99 is the maximum in each run.

| Operation | Journal | SQLite | Journal under pressure | SQLite under pressure |
| --- | ---: | ---: | ---: | ---: |
| Account lookup | 0.0016 / 0.0025 | 0.1234 / 0.9175 | 0.0017 / 0.0028 | 0.1347 / 3.2599 |
| Login | 13.976 / 84.212 | 13.969 / 56.471 | 23.124 / 76.908 | 24.164 / 68.662 |
| Routine save | 6.958 / 39.453 | 7.319 / 26.100 | 11.659 / 45.404 | 11.697 / 46.096 |
| Transfer | 7.300 / 22.725 | 9.290 / 29.210 | 11.010 / 65.604 | 19.646 / 51.335 |
| Logout | 14.991 / 88.037 | 16.384 / 89.461 | 22.183 / 69.892 | 23.552 / 75.218 |
| Reopen + first read | 3.853 | 1.480 | 7.729 | 10.631 |

The journal led on account lookup and median transfer time. SQLite had the
lower login p99 in both conditions. The pressured routine save medians
were within 0.04 ms. See [CP05](journal-v5.md) for the live storage format.

## Earlier NVMe measurements

The journal had lower median and p99 times for all five operations while
open. SQLite reopened faster overall. [Raw results](journal-v4.csv) show
substantial variation. This was a shared Linux x86-64 host with an i7-14700F,
ext4 on NVMe, Rust 1.96.1, active game servers and other development work.

Times in milliseconds are the median of four per-run **p50 / p99** pairs.
Reopen has one timing per run. With 64 sessions and only 32 transfers, p99
is the maximum sample in each run. These are small samples.

| Operation | Journal | SQLite | Journal under pressure | SQLite under pressure |
| --- | ---: | ---: | ---: | ---: |
| Account lookup | 0.0007 / 0.0019 | 0.0780 / 1.2866 | 0.0015 / 0.0032 | 0.1119 / 0.8008 |
| Login | 0.439 / 1.676 | 1.739 / 6.592 | 10.509 / 34.581 | 19.266 / 38.012 |
| Routine save | 0.223 / 0.580 | 1.158 / 3.340 | 4.391 / 21.295 | 9.916 / 39.155 |
| Transfer | 0.295 / 1.106 | 1.751 / 5.175 | 6.847 / 20.063 | 15.497 / 48.029 |
| Logout | 0.443 / 1.800 | 1.780 / 4.577 | 7.816 / 48.512 | 19.361 / 50.940 |
| Reopen + first read | 1.931 | 1.720 | 16.870 | 13.404 |

The journal led all four paired medians for each open-store operation on
ambient storage. Under pressure it led 19 of 20 such comparisons. SQLite
won the fourth pair's routine save, 9.97 ms against 12.10 ms. Each backend
won two of four reopen pairs per condition. Long waits still occurred.
One journal logout took 195 ms under pressure and one SQLite logout took
693 ms. Checkpoints ran five times per journal trial including setup. The
longest background checkpoint under pressure took 178 ms. That duration
measures the worker, not a pause on the save thread.

The four pressure writers completed 13,311 syncs over 43.64 seconds. The
[earlier CP04 measurements](journal-v4-baseline.csv) used extending logs and
full actor copies for lease changes. That run saw 21,001 competing syncs
in 32 seconds and omitted idle accounts on SQLite. Compare paired results
within a run. Changed load and fixture setup prevent attributing the full
difference between runs to these optimizations.

## What is timed

Each backend stays open for 64 active and 128 idle synthetic accounts.
Each character has a frozen player snapshot including 3,900 bytes of UI
options, one bag and one nested item. Setup, password hashing, stale-write
probes, closing both stores and final validation are outside the timers.
SQLite uses the real SQLx store with one connection, WAL and FULL sync.
The journal calls the synchronous Rust store directly. These measurements
exclude the runtime queues, game clients, assets and simulation.

- Account lookup retrieves the credential record by canonical name. Both
  backends use an index. Password verification is separate.
- Login acquires the current lease, durably enters Loading, loads the player
  and inventory, then durably admits the character and increments its counter.
- A routine save commits one owner at a time. Every fourth save includes an
  item. The test does not batch multiple players behind one sync.
- Each of 32 transfers moves a nested item between two bags. The commit
  checks both leases and five versions, writes the new snapshots and
  containment, and stores the operation fingerprint. SQLite uses its
  placement operation. CP04 supports only the contained inventory case.
- Logout commits LoggingOut followed by the final snapshot and Offline.
- Reopen includes reading the first player after all owners logged out.
  This measures process-local reopen with OS caches available. CP04 verifies
  the checkpoint, rebuilds indexes and replays the tail. SQLite opens its
  existing indexes. A MariaDB reconnect leaves the database service running.

The journal rolls at 256 KiB in this test. It reserves space for the next
tail on the checkpoint thread, syncs data before publishing changes and
references existing snapshot bytes during lease-only transitions. At most
4 MiB per segment is reserved, so longer logs eventually pay file-extension
costs. The catalog uses copy-on-write 64 KiB pages. A concurrent append
copies at most one data page plus its page index. Details and limitations
are in the [journal README](../crates/storage/bace-db-journal/README.md).

## Correctness checks

```sh
cargo test -p bace-db-journal
cargo test -p bace-db-sqlite --lib owned_saves::comparison::database
cargo test -p bace-runtime --lib native_authentication_session_and_save_dispatcher_reopen
```

The paired test rejects stale transfers, reopens both stores, verifies the
final snapshots and item ownership, resolves exact retries and rejects a
changed request with the same ID. A separate test interrupts the transfer
header, body and checksum and checks both inventories and the receipt.
The runtime test uses actual password hashing and the bounded save queue.
Fault injection does not certify a particular drive's power-loss behavior.

See the [portable V3 grouped-save comparison](journal-local.md) for additional
engines and the [official ACE / MariaDB reference](journal-rolling.md#official-ace-reference)
for a different workload. Neither measures CP04 session transactions.
