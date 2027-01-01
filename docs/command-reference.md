# 🧰 BetterACE command reference

Run the [quick start](../README.md#quick-start) first. These Bash examples
assume you are in the repository root with the built executables on your
`PATH`. Use the same working directory for the CLI and server.

[🌍 World setup](#first-world) · [🖥️ Host and accounts](#host-console) ·
[📦 Content](#content) · [🗺️ Assets](#assets) · [🧪 Tests](#validation)

<a id="commands"></a>
## 🧰 Commands

Use `--help` on an executable or subcommand for exact arguments. The host
manages its child process internally. Only one process can own a world.
Stop the supervised child before using `serve` for the same shard.

Build the optional editor with `cargo build -p bace-content-gui`.
For release binaries, add `--release` to the build command and use `target/release` on your PATH.

| Executable | Command | What it does |
|---|---|---|
| `bace-server` | no command, or `host [--config FILE]` | Creates `server.toml` in the working directory on first run without `--config`, then starts the authenticated host dashboard and supervised game child. |
| `bace-server` | `check --config FILE` | Validates configuration without opening game sockets or a database. |
| `bace-server` | `exercise [--ticks N] [--players N] [--bodies N]` | Runs the synthetic fixed-step simulation harness. |
| `bace-server` | `content-worker --config FILE` | Validates durable publication candidates and delivers catalog generations. |
| `bace-server` | `serve [--config FILE]` | Creates `server.toml` on first run without `--config`, then starts the game runtime directly. It requires the [world setup](#first-world). |
| `bace-cli` | `host-init [--state-directory DIR]` | Provisions separate host credentials from piped stdin. |
| `bace-cli` | `account-create --name NAME [--password-env VAR]` | Creates an ordinary player account using a password environment variable. |
| `bace-cli` | `convert --input FILE --output FILE --from FORMAT --to FORMAT` | Converts one template between supported legacy/native formats. |
| `bace-cli` | `import-sql --input FILE --output-directory DIR` | Converts a supported weenie SQL batch into native TOML. |
| `bace-cli` | `migrate` | Applies native SQLite schema migrations. |
| `bace-cli` | `local-database [--directory DIR]` | Creates or opens a SQLite file in the chosen directory and applies the schema. |
| `bace-cli` | `rng-init --key-file FILE [--version N]` | Provisions a private randomness key on Unix and binds its fingerprint to the selected player database. |
| `bace-cli` | `loot-build [--table FILE] [--rare-profile FILE] --output-directory NEW_DIR` | Builds one offline loot supplement from the supplied profiles. |
| `bace-cli` | `loot-sample --input FILE [--events N]` | Samples a loot table with a synthetic seed. Defaults to 10,000 events. |
| `bace-cli` | `loot-publish [--table FILE] [--rare-profile FILE]` | Queues loot edits in the durable publication journal for validation. |
| `bace-cli` | `world-build --input SQL --output-directory NEW_DIR` | Compiles complete world content into one aggregate `.bace` base. |
| `bace-cli` | `world-activate --manifest FILE [--reindex]` | Validates initial content or source-identical replacement indexes and records the accepted manifest. |
| `bace-cli` | `publish --input FILE --format FORMAT` | Queues an immutable content candidate for validation. |
| `bace-cli` | `content-status` | Reads persisted generation and content/publication counts. |
| `bace-cli` | `dat-inspect FILE [--fingerprint] [--record HEX] [--output FILE]` | Inspects a DAT archive and optionally extracts a record. |
| `bace-content-gui` | launch directly | Opens the native editor, importer/exporter, and pack builder. |
| Cargo | `cargo xtask check` | Enforces architecture, dependency, source-size, and coverage rules. |

CLI input formats are `toml`, `ace-json`, `binary` and `ace-sql`. Outputs are
`toml` and `binary`. Use **Content Studio** for legacy JSON/SQL export and
folder-to-pack builds. The global `--database-url-env VAR` option selects
the variable to read (default `BACE_DATABASE_URL`). For isolated SQL
staging, `--mariadb-basedir DIR` overrides `BACE_MARIADB_BASEDIR`.

### 🎲 Sample loot

```sh
bace-cli loot-sample --input tests/fixtures/loot/nested.toml --events 10000
```

Repeat `--table` and `--rare-profile` for multiple inputs to the build and
publication commands. The [loot and rares guide](native-loot-and-rares.md)
explains the disabled example profile and the distinction between building,
queueing and activating content.

<a id="first-world"></a>
## 🌍 First world setup

The quick start runs without game data. To host a world, use the
[default configuration](../crates/foundation/bace-config/src/default_server.toml)
as a checklist. Run the commands below from the same working directory.

| Resource | Default | What to supply |
|---|---|---|
| 🗺️ Game data | `data/dats/` | The [approved](baselines.toml) `client_portal.dat`, `client_cell_1.dat` and `client_local_English.dat` |
| 💾 Player journal | `.local/betterace.sqlite3.players/` | Created on first use with a sibling `.players.required` file |
| 💾 Content and optional SQL players | `.local/betterace.sqlite3` | A local SQLite file initialized by the CLI |
| 🎲 Gameplay randomness | `state/random-key` | A private key bound to this database. Back it up with the database. |
| 📦 World | `.local/world-packs/` | An accepted generation with its immutable `.bace` files |
| 🔌 Game ports | `127.0.0.1:9000` and `:9001` | The configured UDP address and the next port |

For a fresh Linux installation with the three DATs in place, use a private
MariaDB installation to stage the [pinned world SQL](baselines.toml).
Extract the SQL dump first. Replace the two example paths. The pack output
directory must be new.

```sh
bace-cli local-database
mkdir -p state
bace-cli rng-init --key-file state/random-key
BACE_MARIADB_BASEDIR=/path/to/mariadb/usr \
  bace-cli world-build --input /path/to/complete-world.sql \
  --output-directory .local/world-packs
# A fresh build produces one manifest. Activate it after the build succeeds.
bace-cli world-activate --manifest .local/world-packs/*.manifest
```

The default player database is the [Rust journal](journal-v5.md).
Stop the game before offline account or key maintenance. For SQLite players,
set `player_storage = "sqlite"` in the server configuration and pass
`--player-storage sqlite` to both `rng-init` and `account-create`. The stores
have separate records and switching does not migrate them.

An existing installation can reopen its accepted generation. Keep the key,
database and pack files together across restarts. Existing PostgreSQL
deployments require an operator-supplied conversion to SQLite.

The generated `server.toml` uses `sqlite://.local/betterace.sqlite3`.
A nonempty `BACE_DATABASE_URL` overrides that URL. **The CLI does not read
server.toml.** For a custom shard, set the same environment variable for
the CLI and server before running database commands. `local-database` always
uses its directory argument and prints the resulting URL.

<a id="host-console"></a>
## 🖥️ Host console and accounts

Provision a host password once with a hidden prompt. Then launch the dashboard.

```sh
python3 -c "import getpass, sys; sys.stdout.write(getpass.getpass('Host password: '))" \
  | bace-cli host-init --state-directory state/host

bace-server
```

Without `--config`, the first launch creates `server.toml`. Later launches
preserve edits. For an existing file use `bace-server host --config server.toml`.
Git ignores the generated configuration and local state.

Open the printed URL (default `http://127.0.0.1:8080`). Host privileges are separate from game accounts. The dashboard supervises a game child and reports its readiness independently.

Hosts can [review a native TOML content inbox](content-inbox.md) there and
confirm one bounded `.bace` delta publication without restarting the host.

The [host console](host-console.md) runs on loopback. Linux is the
tested host platform. Native Windows credential and ACL provisioning is
unsupported, and macOS execution remains unverified. On Linux, the game
startup log includes stage timings, RSS, peak RSS, CPU time and thread count
when available.

After initializing the SQLite database, you can create a player account explicitly.

```sh
read -rsp "Initial player password: " BACE_INITIAL_PASSWORD
export BACE_INITIAL_PASSWORD
bace-cli account-create --name ExamplePlayer
unset BACE_INITIAL_PASSWORD
```

Duplicate creation preserves the existing password and privileges. The
first account is an ordinary player. Automatic player-account creation is
on by default. To require pre-created accounts, add this section to
`server.toml` or edit the existing one.

```toml
[accounts]
allow_auto_creation = false
```

The default `[dat_distribution]` section sets `enabled = false`. Edit that
section to enable patching for older client DATs. The additional Portal
and Language metadata scan can take minutes. The game still verifies the
server's three archives with patching disabled.

<a id="content"></a>
## 📦 Content conversion and publication

Native authoring uses TOML. Runtime packs use versioned immutable `.bace` files. A single-template `binary` export is an interchange envelope.

```sh
out="$(mktemp -d)"
bace-cli convert \
  --input tests/fixtures/content/minimal.toml --from toml \
  --output "$out/weenie.bin" --to binary

bace-cli convert \
  --input "$out/weenie.bin" --from binary \
  --output "$out/weenie.toml" --to toml

bace-cli convert \
  --input /path/to/legacy-weenie.json --from ace-json \
  --output "$out/imported-weenie.toml" --to toml
```

### 🧙 SQL to TOML

Legacy SQL conversion uses a private MariaDB installation for disposable staging. The game server keeps content metadata in SQLite.

```sh
BACE_MARIADB_BASEDIR=/path/to/mariadb/usr \
  bace-cli import-sql --input /path/to/weenies.sql --output-directory /tmp/converted-weenies
```

The result is native TOML plus a source/count manifest. Unsupported SQL fails explicitly. Use `world-build` for the complete pinned world dump and `import-sql` for one or more weenies. Arbitrary MySQL SQL never runs against production SQLite.

See [legacy conversion boundaries](../crates/content/bace-import/README.md).

### 💾 SQLite publication

In a fresh shell, initialize the database with `bace-cli local-database` first if needed. These commands use the default SQLite file. If you choose another file, use the same `BACE_DATABASE_URL` for the worker and CLI.

```sh
bace-cli migrate
bace-server content-worker --config tests/fixtures/config/server.toml

# In another terminal with the same database environment:
bace-cli publish --input tests/fixtures/content/minimal.toml --format toml
bace-cli content-status
```

Candidates are immutable. The worker validates data, quarantines rejected batches, and publishes accepted catalog generations through bounded delivery. Publication does not itself spawn an object or start a world. Direct native SQL insertion follows the same durable publication journal.

<a id="assets"></a>
## 🗺️ User-supplied assets

```sh
bace-cli dat-inspect /path/to/client_cell_1.dat --fingerprint

# Example: inspect the portal XP-table record.
bace-cli dat-inspect /path/to/client_portal.dat --record 0x0E000018
```

`--output FILE` requires `--record HEX`. Keep extracted records, DAT
archives and player captures local.

The [DAT reader](../crates/assets/bace-dat/README.md) validates sector chains
and indexes, then reads adjacent sectors in batches. The runtime opens
and verifies all three archives concurrently. It prepares terrain, cell
and BSP collision geometry, motion tables, animations, skill and XP tables
and character-generation records. Missing required geometry blocks entry.
Full retail movement and collision coverage remains open.

<a id="validation"></a>
## 🧪 Build, tests, and compatibility oracles

Database integration tests use temporary SQLite files and journal directories.
See the [populated player benchmark](journal-v5.md) for release measurements.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo xtask check
```

With the corresponding local prerequisites, run these additional suites.

```sh
BACE_DAT_DIRECTORY=/path/to/DATS \
  cargo test -p bace-dat --test archive --test tables --test geometry -- \
  --ignored --skip sample_payload_reads --nocapture

BACE_DAT_DIRECTORY=/path/to/DATS \
  cargo test -p bace-runtime --test character_assets -- --ignored

BACE_MARIADB_BASEDIR=/path/to/mariadb/usr \
  cargo test -p bace-import --test mariadb -- --ignored

cargo test -p bace-dat-service --test zlib_oracle -- --ignored
```

The [manual DAT timing probe](login-performance.md#read-measurements) also needs `BACE_DAT_SAMPLE`, so the suite above skips it. The zlib check needs Python 3 with its system zlib module. Optional Studio/MariaDB checks are documented in the [Studio README](../crates/application/bace-content-studio/README.md). Run ignored checks explicitly to verify them. 🧾

### 🔌 LogOff and disconnect regressions

With approved DATs and an accepted full world pack, these tests check the
two different ways a player can leave. One verifies that the client can
select a character again on the same connection. The other verifies that
a failed session still releases its character after disconnect. Run each
in a separate process so the test world starts fresh.

```sh
export BACE_DAT_DIRECTORY="$PWD/data/dats"
export BACE_WORLD_MANIFEST=/path/to/accepted-generation.manifest
export BACE_TEST_PLAYER_STORAGE=journal  # unset for the SQLite test fixture
export RUST_MIN_STACK=16777216
cargo test -p bace-runtime --lib \
  character_logoff_refreshes_roster_and_reenters_on_the_same_udp_session -- --ignored
cargo test -p bace-runtime --lib \
  disconnected_failed_session_saves_and_releases_online_lease -- --ignored
```

### 🔬 Pinned ACE, independently compiled

Use Python 3 and .NET 10 to regenerate synthetic fixtures from pinned official source.

```sh
python3 tools/bace-compat/oracle/generate.py --dotnet dotnet
python3 tools/bace-compat/oracle/message_generate.py --dotnet dotnet
python3 tools/bace-compat/oracle/transport_generate.py --dotnet dotnet
python3 tools/bace-compat/oracle/dat_generate.py --dotnet dotnet
python3 crates/gameplay/bace-character/oracle/generate.py --dotnet dotnet
python3 crates/gameplay/bace-quests/oracle/generate.py --dotnet dotnet
cargo test -p bace-compat
```

The generators overwrite their corresponding synthetic fixtures and verify official source bytes. To verify source coverage, point the inventory check at a local checkout of the exact ACE pin.

```sh
python3 tools/bace-compat/oracle/network_inventory.py --check \
  --source /path/to/pinned-ACE-checkout
```

Only tested features have compatibility evidence. See the [oracle documentation](../tools/bace-compat/README.md), [pins](baselines.toml), and [validation record](validation.md). Official ACE defines packet layouts. The [reference policy](baselines.toml) identifies the retail and GDLE evidence used for combat, movement, doors, monsters, salvage and allegiance rewards.
