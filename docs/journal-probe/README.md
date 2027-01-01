# Reproducing the storage probes

These are test fixtures for the [rolling checkpoint study](../journal-rolling.md).
Use disposable local disk space on a non-serving machine. Never point these
probes or the official shard setup script at a real database. The upstream
script drops and recreates the shard. The probe changes synthetic records.

## Portable comparison

For the fresh V3 player journal and a selectable backend, see the
[one-command runner](../../crates/storage/bace-db-sqlite/benchmarks/README.md).
The historical V1 and V2 procedures below remain available.

## Rust and SQLite

From the repository root, use a directory on the target disk and run the
release test once to build the harness. Avoid rebuilding the executable while
the subprocesses run.

```sh
mkdir -p .local
export BACE_JOURNAL_DISK="$PWD/.local" BACE_JOURNAL_RUNS=5
cargo test --release -p bace-db-sqlite --lib compare_journal --no-run
for profile in entry concurrent; do
    BACE_JOURNAL_PROFILE=$profile cargo test --release -p bace-db-sqlite \
        --lib compare_journal -- --ignored --nocapture
done
```

To exercise disk contention, wrap the loop in a script and run
`python3 docs/journal-probe/pressure.py .local bash /path/to/loop.sh`.
The wrapper runs four writers doing 128 KiB writes followed by fsync on
separate temporary files. Each reuses 16 MiB and stops at 8 GiB of writes.
The wrapper fails if a writer hits this cap. It can affect other users of
the disk. The report used a fixed copy of the release test executable with
`compare_journal --ignored --nocapture` to avoid rebuilds. Use the optional
`rolling` profile for a write-only three-way comparison.

## Official ACE

Linux prerequisites include a local .NET 10 SDK, the Release server output
directory from [the pinned official source](../baselines.toml), MariaDB
with Unix sockets and its sequence engine, and Python 3 for the pressure run.
No DAT files, game accounts or running game server are needed. The .NET
project references local managed DLLs. Keep the official source, license,
dependencies and binaries outside this repository's tracked files.

Set `AceBin` to the absolute Release output directory and `AceSource` to
the official repository root. In a new private scratch directory on the same
disk, copy this probe's project and source. Start a fresh socket-only MariaDB
as an unprivileged user. The commands use MariaDB's disposable local root
account inside a mode-700 directory. Wait for the server to become ready.

```sh
probe="$PWD/docs/journal-probe"
export AceBin AceSource
scratch=$(mktemp -d "$PWD/.local/ace-probe-XXXXXX")
cd "$scratch"
cp "$probe"/{Program.cs,Probe.csproj} .
mariadb-install-db --no-defaults --datadir="$PWD/data" \
    --auth-root-authentication-method=normal --skip-test-db
mariadbd --no-defaults --datadir="$PWD/data" --skip-networking \
    --socket="$PWD/db.sock" --pid-file="$PWD/db.pid" --log-error="$PWD/server.log" &
```

Initialize only the disposable socket. The populated-collection flags, property
IDs and container type follow ACE's ShardDatabase, PropertyInstanceId and
WeenieType. The 3,900-character string is a synthetic byte-size proxy.

```sh
mariadb --no-defaults -S "$PWD/db.sock" -uroot < "$AceSource/Database/Base/ShardBase.sql"
mariadb --no-defaults -S "$PWD/db.sock" -uroot ace_shard <<'SQL'
INSERT INTO biota
    SELECT 1342177280+seq, 1, CASE seq%3 WHEN 1 THEN 10 WHEN 2 THEN 21 ELSE 1 END,
           IF(seq%3=1,2097152,16384+IF(seq%3=0,2097152,0)) FROM seq_1_to_750;
INSERT INTO biota_properties_i_i_d
    SELECT id,2,id-1 FROM biota WHERE weenie_Type<>10;
INSERT INTO biota_properties_string
    SELECT id,1,REPEAT('a',IF(weenie_Type=10,3900,12)) FROM biota WHERE weenie_Type<>21;
SELECT @@innodb_flush_log_at_trx_commit;
SQL
dotnet build -c Release
dotnet bin/Release/net10.0/Probe.dll
python3 "$probe/pressure.py" . dotnet bin/Release/net10.0/Probe.dll
mariadb --no-defaults -S "$PWD/db.sock" -uroot -e SHUTDOWN
```

Confirm the InnoDB flush setting is 1. Each .NET invocation includes warmup
and five runs. The test checks all final changed string values after each run.
