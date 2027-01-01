# Compare the Rust player journal on your hardware

For the live CP05 backend, compare 500 distinct players from 30,000
characters across 4,000 accounts with Python 3.10+ and Rust.

```sh
python3 crates/storage/bace-db-sqlite/benchmarks/populated.py --disk . --csv populated.csv
```

Use an existing scratch directory with several GiB free. See the
[method and raw results](../../../../docs/journal-v5.md).

For the independent CP04 session workload, run
`python3 crates/storage/bace-db-sqlite/benchmarks/players.py`.
Add `--disk . --pressure --csv player-results.csv` for both ambient and
contended runs. The pressure test issues sustained writes and syncs. Use
a scratch disk away from live saves. See the [workload and interpretation](../../../../docs/journal-v4.md).

## Grouped CP05 saves

Use an existing scratch directory with several GiB free on the disk under
test. The default runs CP05 and SQLite together in release mode. Each of
four rounds saves 500 distinct players individually and in groups of 4,
8 and 16. The CSV path must be new. See the [workload, limits and measured
results](../../../../docs/journal-groups.md).

```sh
probe=crates/storage/bace-db-sqlite/benchmarks/groups.py
python3 "$probe" --disk . --csv embedded.csv
```

For a service comparison use a disposable database on the same disk,
with a running server and the Python drivers described [below](#choose-the-comparison).
Supply credentials through the private environment. Each command creates
a randomly named scratch table, verifies rollback and every wave, reconnects,
checks the final versions and drops the table. A crash can leave the table.
The service schema only checks row versions. Only CP05 and SQLite run
the BetterACE ownership checks. Each service command also runs CP05,
alternating which store goes first each round. Wave handshakes and
verification take place outside the timer. The CSV contains both stores.
The console prints CP05 `tail` rows with round, width, bytes appended,
write, sync and publication nanoseconds, then completed checkpoints.

The default changes the revision and keeps the 3,900 UI bytes stable.
Set `BACE_GROUP_REWRITE=1` to generate a new low-redundancy options blob
per character and revision on both sides. Use a separate CSV for that run.

```sh
export BACE_BENCH_DATABASE=bace_probe BACE_BENCH_USER=bench
BACE_BENCH_SOCKET=/path/to/postgres-dir python3 "$probe" --backend postgres --csv pg.csv
BACE_BENCH_SOCKET=/path/to/mariadb.sock python3 "$probe" --backend mariadb --csv maria.csv
BACE_BENCH_SOCKET=/path/to/mysql.sock python3 "$probe" --backend mysql --csv mysql.csv
```

## Portable V3 grouped saves and reads

From the repository root, use the workspace Rust toolchain and Python 3.10+
with its standard SQLite module. The default command builds one release test
binary and runs both Rust backends. No server, DATs, accounts, database
credentials or running database service are needed.

```sh
python3 crates/storage/bace-db-sqlite/benchmarks/compare.py
```

For a longer comparison, a short smoke test, and the adapter correctness tests,
respectively, run the following commands. Pick an existing scratch directory
on the disk under test. Each invocation uses private temporary directories.
The CSV path must be new.

```sh
probe=crates/storage/bace-db-sqlite/benchmarks/compare.py
python3 "$probe" --disk . --runs 5 --owners 250 --waves 8 --group 16 --csv result.csv
python3 "$probe" --owners 17 --waves 2 --group 8 --runs 1
python3 -m unittest discover -s crates/storage/bace-db-sqlite/benchmarks
```

To stress a **non-serving** disk, first run the smoke test to build the binary.
This command creates heavy write traffic. The [wrapper](../../../../docs/journal-probe/pressure.py)
runs four competing 128 KiB write-and-sync loops, capped at 8 GiB written
per worker. Discard results if the wrapper fails, including on reaching its cap.

```sh
python3 docs/journal-probe/pressure.py . python3 "$probe" --disk . --csv pressure.csv
```

For one set of paired Linux runs, including regressions and outliers, see the
[measurements and raw data](../../../../docs/journal-portable.md).

## Time just the character name index

The [name-only benchmark](../../../../docs/journal-portable.md#does-login-scan-the-journal)
requires SQLite to use its indexed lookup. Both implementations return the
same character ID or a verified miss. This isolates the lookup from account
authentication, durable ownership changes and inventory loading.

```sh
mkdir -p .local
BACE_JOURNAL_DISK="$PWD/.local" cargo test --release -p bace-db-sqlite --lib compare_character_name_index -- --ignored --nocapture
```

## Test different read schedules and session changes

The Rust SQLite comparison supports three schedules. Each ends with the
same warm sweep and full verification after reopening.

* `--reads after` reads one owner after each commit. This is the default.
* `--reads concurrent` submits a read just before each write group to a
  separate reader. The writer waits for that read before the next group.
  A read can see the preceding or new committed version, never a mix of
  the player and updated item. The CSV's `behind99_us` includes dispatch.
* `--reads warm-only` removes reads from the timed write loop. Ignore
  `mixed99_us` and `behind99_us`, which are zero on this schedule.

To measure the durable part of login and logout, run the session test.
It uses 64 interrupted sessions and four alternating pairs. The test
checks the final offline leases, login counts, saved players and unchanged
inventory. See the [local workload comparisons](../../../../docs/journal-local.md)
for exact workloads and the limits of these storage-only measurements.

```sh
mkdir -p .local
BACE_JOURNAL_DISK="$PWD/.local" cargo test --release -p bace-db-sqlite --lib compare_player_sessions -- --ignored --nocapture
```

To isolate the journal's optional metadata cache, alternate opening the
same checkpoint with and without it. This checks all names and inventories
outside the timed open and first player read.

```sh
BACE_JOURNAL_DISK="$PWD/.local" cargo test --release -p bace-db-sqlite --lib compare_checkpoint_reopen -- --ignored --nocapture
```

## Choose the comparison

| Argument | What runs |
| --- | --- |
| `--backend sqlite` (default) | BetterACE's Rust SQLx SQLite adapter with production guards and test-only grouped commits, WAL and full sync |
| `--backend sqlite-dbapi` | Minimal indexed SQL table using Python's SQLite driver, WAL and full sync |
| `--backend postgres` | Same table via psycopg 3, requires fsync and synchronous commit |
| `--backend mysql` or `--backend mariadb` | Same table via PyMySQL, InnoDB with flush on every commit |
| `--adapter path/to/store.py` | A trusted local Python implementation of the contract below |

For server databases use a **disposable empty database** and an account
allowed to create, index, update, read and drop its own tables. The tool
creates one randomly named `bace_probe_...` table per run, keeps it through
reconnect and drops it on cleanup. A crash or lost connection can leave that
table behind. The runner never initializes or resets a server database.
Use local sockets or an already secured connection on a test machine.
The benchmark is independent of game server configuration.

```sh
# Inside a virtual environment, install only the driver you need.
python3 -m pip install 'psycopg[binary]' PyMySQL
export BACE_BENCH_DATABASE=bace_probe BACE_BENCH_USER=bench
# Supply BACE_BENCH_PASSWORD through your private environment when needed.
BACE_BENCH_SOCKET=/path/to/socket-directory python3 "$probe" --backend postgres
BACE_BENCH_SOCKET=/path/to/mysql.sock python3 "$probe" --backend mariadb
BACE_BENCH_HOST=localhost BACE_BENCH_PORT=3306 python3 "$probe" --backend mysql
```

The default host is localhost. Port defaults come from each driver.
Credentials are omitted from the Rust subprocess environment and results.
See the [separate official ACE fixture](../../../../docs/journal-probe/README.md)
for managed ACE with MariaDB and its own schema.

## Timing and interpretation

Three paired runs alternate which backend goes first. The synthetic fixture
has 250 owners, each with a player containing 3,900 UI bytes, a bag and an
item inside the bag. Eight back-to-back dirty waves update all players and
the inner item of every fourth owner. Groups of at most 16 owners commit
together. Each group is followed by a read of the first owner's complete
tree. The warm sweep visits every owner once after saving. One to 20 pairs,
1–64 owners per group, 1–128 waves and at most 10,000 owner saves per run
are supported. A one-wave run raises the journal rotation threshold from
2 MiB to 64 MiB. Use multiple waves to exercise checkpoints.

The V3 journal creates fresh characters with initial inventory, admits
them and checkpoints before timing. The SQL fixtures load equivalent synthetic
rows. All backends use the same Rust-generated frozen bytes. Setup, fixture
generation, the final warm sweep and recovery are outside throughput timing.
Setup includes three syncs per journal owner and can take time on slow disks.
The Rust writer exits with open handles. The parent reopens the files,
checks the first player, checks every row and version including untouched
items and runs SQLite quick_check. This is a process restart with warm OS
caches. It excludes session takeover, network login, asset loads and gameplay.

| Column | Meaning |
| --- | --- |
| saves/s | Owners acknowledged per second, including mixed reads and draining in-flight journal maintenance |
| ack99 | p99 from queuing the whole wave until acknowledgment, weighted by owners |
| service99 | p99 group service time, weighted by owners |
| mixed99 | p99 player-tree read on the selected schedule, excluding concurrent dispatch |
| warm99 | p99 player-tree read in the final sweep |
| reopen_us | Embedded Rust process reopen through first player lookup |
| reconnect_us | Adapter client reconnect through first tree read |

Latencies are microseconds. Each console value is a median across runs.
The CSV retains individual measurements, including queue delay, maximum
group service, checkpoint duration and backpressure where available. Empty
fields mean unsupported measurements. Report the machine, disk, filesystem,
database version and settings, driver, network and other load with your CSV.
There is no timing pass threshold. Compare results within the same pairing.

The generic adapters do less validation than the Rust backends. They use an
indexed owner ID and per-row version checks, skipping gameplay identity,
ownership and ancestry guards. They include Python, driver and round-trip
costs. For MariaDB the server keeps its InnoDB buffer pool across client
reconnects. The runner never restarts the database service or flushes its
caches. Compare mixed and warm reads with both sides open. The two startup
columns are separate and have no ratio. These measurements
describe those particular implementations and cannot establish a ranking
of database engines or predict end-to-end login latency.

## Use another store

Pass a trusted Python file with a `create(directory)` function. It runs
with the caller's permissions. The directory is an empty temporary Path.
For example, this complete adapter reuses the included SQLite implementation.

```python
from adapters import Store


def create(directory):
    return Store("sqlite-dbapi", directory)
```

Implement the same five methods as [Store](adapters.py) to use any other
driver. Inputs are immutable tuples. IDs and versions are integers.

* `seed(rows)` installs tuples of (owner ID, object ID, version, payload bytes).
* `commit(group)` takes one batch per owner. Each batch contains tuples of
  (object ID, **expected** version, payload bytes). Atomically compare every
  expected version, replace changed payloads and increment their versions by
  one. Return True after durable commit. A stale version must roll back the
  group and return False. Raise on I/O failure or uncertain outcomes.
* `read(owner)` returns a consistent tree of (object ID, version, payload bytes)
  in increasing object ID order, including the actor.
* `reopen()` closes and reopens the same store without seeding it.
* `close()` releases resources and removes only this run's scratch objects.

The [runner](workload.py) checks rollback of a deliberately stale item after
a valid player update, verifies envelope digests, checks mixed and warm reads,
then checks every row after reconnect. Any mismatch aborts reporting. These
checks cannot verify hardware flush behavior or the durability of a custom
adapter. Document any weaker guarantees when sharing results.

## CPU placement on Linux

Default runs inherit the caller's affinity. On a hybrid Intel host with
both Linux PMU lists available, inspect the allowed CPUs before comparing
placements. The following examples assume all listed CPUs are allowed.
Use your own lists, especially inside a container.

```sh
grep Cpus_allowed_list /proc/self/status
cat /sys/bus/event_source/devices/cpu_{core,atom}/cpus
taskset -c "$(cat /sys/bus/event_source/devices/cpu_core/cpus)" python3 "$probe" --csv performance.csv
taskset -c "$(cat /sys/bus/event_source/devices/cpu_atom/cpus)" python3 "$probe" --csv efficiency.csv
```

This constrains both embedded engines and their worker threads for that
invocation. An independently running database server retains its own CPU
placement. Run the build once before comparing. The runner does not pin
the simulation or change the host's scheduling policy.
