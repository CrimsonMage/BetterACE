# 🚀 BetterACE — BetterACEmulator

> 🤖⚡ **An AI-assisted Rust emulator project powered by packet archaeology, strict ownership, and aggressively documented ✨vibes✨.**

BetterACE reimplements official ACEmulator/ACE in Rust, targeting the unmodified Asheron's Call client. The work spans legacy networking, authoritative simulation, SQLite persistence, native TOML content, and immutable `.bace` packs.

[![🦀 Rust](https://img.shields.io/badge/Rust-1.96.1-orange?logo=rust)](rust-toolchain.toml)
[![CI](https://github.com/CrimsonMage/BetterACE/actions/workflows/ci.yml/badge.svg)](https://github.com/CrimsonMage/BetterACE/actions/workflows/ci.yml)
[![📜 License](https://img.shields.io/badge/license-AGPL--3.0--only-blue)](LICENSE)
[![🤖 README energy](https://img.shields.io/badge/README%20energy-AI%20%2B%20emoji-purple)](#ai-disclaimer)
[![🏰 Status](https://img.shields.io/badge/MMO-not%20yet%20MMOing-lightgrey)](#status)

> 🚧 **You can enter the world. We're still testing how much of it you can play.**
>
> BetterACE has exercised character creation, entry, movement, combat, saves and return to the roster with automated UDP clients and approved game data. A [local retail-client session](docs/implementation-status.md) reached Holtburg with Decal. Full two-client gameplay, recovery under sustained load and cross-platform hosting still need qualification.

The repository is **BetterACE**. Existing `bace-` executable/crate names, `BACE_*` environment variables, and `.bace` files keep their current spelling. 🧬

<a id="contents"></a>
## 📑 Navigation, because every AI README needs a control panel

- [🏁 BetterACE vs. ACE benchmarks](#benchmarks)
- [⚡ Quick start](#quick-start)
- [🧰 Current commands](#commands)
- [🎨 Content Studio](#content-studio)
- [🌍 First world setup](#first-world)
- [🖥️ Host console and accounts](#host-console)
- [📦 Content conversion and publication](#content)
- [🗺️ User-supplied assets](#assets)
- [🧪 Build, tests, and oracles](#validation)
- [📡 What actually works](#status)
- [🧭 Architecture and roadmap](#roadmap)
- [🤝 Contributing and license](#contributing)
- [🤖 Extremely important disclaimer](#ai-disclaimer)

<a id="benchmarks"></a>
## 🏁 BetterACE vs. ACE

**1,000 in. 1,000 ping replies. 1,000 back at the roster.** BetterACE cut
world entry time by **32%** and used **53% less memory** than the recorded
ACE run at that size. Both UDP sockets recorded zero drops. After shutdown
all 1,000 characters were offline and the database passed its integrity check.

The timing and memory tables show **BetterACE** / ACE. Each row uses the
fastest complete BetterACE world-entry run at that size, keeping all its
other measurements together. Times cover the entire group.

| Players | Auth + roster | World entry | LogOff | Mean CPU cores during hold |
| ---: | ---: | ---: | ---: | ---: |
| 250 | **8.23** / 10.59 s | **9.38** / 15.95 s | **11.30** / 126.93 s | **0.69** / 0.23 |
| 500 | **15.21** / 25.98 s | **13.52** / 36.72 s | **21.03** / 150.53 s | **0.94** / 0.42 |
| 1,000 | **30.33** / 36.63 s | **43.20** / 63.59 s | **50.40** / 150.56 s | **0.97** / 0.68 |

Linux loopback, two CPU cores for the game and database, pre-created
characters and a 15-second in-world hold. World entry runs from the last
selection to the last arrival. BetterACE used more CPU. ACE's six-second LogOff timer
applies to each departure wave and accounts for much of the logout gap.

### 🧠 Memory during the in-world hold

All sizes are in MiB for **BetterACE** / ACE, including the database.
RSS is resident RAM. Peak RSS is the highest sample during the hold.
The [footprint comparison](docs/login-performance.md#memory-breakdown)
uses mean proportional set size (PSS) plus proportional swap to account
for shared and swapped pages.

| Players | Mean RSS | Peak RSS | Mean swap | Mean footprint | Footprint saved |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 250 | **598** / 788 | **602** / 1,021 | **0.01** / 511 | **595** / 1,299 | **54.2%** |
| 500 | **414** / 1,373 | **427** / 1,383 | **226** / 14 | **638** / 1,368 | **53.4%** |
| 1,000 | **662** / 1,751 | **667** / 1,751 | **192** / 67 | **849** / 1,812 | **53.1%** |

### 💿 DAT reads

We compared the previous and optimized BetterACE readers over 40 paired
passes with matching payload checksums. The percentages measure median
read time saved after warm-up. We measured each reader's peak RSS in a
separate process. Cold startup also includes fingerprint verification.

| Archive | Read time saved | Previous peak RSS | New peak RSS |
| --- | ---: | ---: | ---: |
| Cell | 22.3% | 34.33 MiB | **16.28 MiB** |
| Portal | 18.3% | 6.15 MiB | **4.26 MiB** |
| Language | 9.7% | 2.92 MiB | **2.87 MiB** |

### 🔬 What the benchmarks cover

The 250-player result uses the build with login and logout changes. The
larger runs also include the compact DAT index. The ACE reference is
historical. Disk pressure caused slower runs and timeouts. For those results, the separate ready
barrier, the DAT read tests and the limits of this synthetic workload, see
[the full benchmark report](docs/login-performance.md). The 1,000-player
run used a raised session limit. The default configuration allows 512.

**🔌 What if a client vanishes?** LogOff keeps the account at the roster.
On disconnect or timeout the server detaches the character, finishes its
save, confirms Offline ownership and releases the session. A replacement
login waits for that work. The [disconnect tests](docs/login-performance.md#what-happens-on-disconnect)
cover this separately from the timed LogOff runs.

<a id="quick-start"></a>
## ⚡ Quick start — commands that actually do something

Rust **1.96.1** is pinned. Examples use Bash. SQLite is bundled for database workflows and tests. The GUI and offline JSON/TOML conversion can run without a game database. Python 3 and .NET 10 are used by the compatibility tooling.

```sh
git clone https://github.com/CrimsonMage/BetterACE.git
cd BetterACE

# Build the three user-facing executables once.
cargo build -p bace-server -p bace-cli -p bace-content-gui

# Use the built binaries directly in this shell.
export PATH="$PWD/target/debug:$PATH"

bace-cli --help
bace-server --help
bace-server check --config tests/fixtures/config/server.toml
bace-server exercise --ticks 300 --players 100 --bodies 1000
```

Content authors can then launch the editor.

```sh
bace-content-gui
```

Use `./target/debug/` before the executable name if you skip the `PATH` step.
Windows executables end in `.exe`. For a release build add `--release` and
use `target/release`. To run directly from Cargo, use
`cargo run -p bace-server -- <command>` or `cargo run -p bace-cli -- <command>`.

### 🦀 Toolchain reality check™

With rustup, run `rustup show active-toolchain` in the repository to check
the [pin and required components](rust-toolchain.toml). If you only need
the server and CLI, omit `-p bace-content-gui` to skip the desktop dependencies.

> ✨ Build once. Type less. The borrow checker still gets a vote.

<a id="commands"></a>
## 🧰 Current command spellbook

Use `--help` on an executable or subcommand for exact arguments. The host manages its child process internally.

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
| `bace-cli` | `rng-init --key-file FILE [--version N]` | Provisions a private randomness key on Unix and binds its fingerprint to SQLite. |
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

### 🎲 Roll some loot without summoning a server

```sh
bace-cli loot-sample --input tests/fixtures/loot/nested.toml --events 10000
```

Repeat `--table` and `--rare-profile` for multiple inputs to the build and
publication commands. The [loot and rares guide](docs/native-loot-and-rares.md)
explains the disabled example profile and the distinction between building,
queueing and activating content.

<a id="content-studio"></a>
## 🎨 Content Studio — the GUI has entered the chat

```sh
cargo run -p bace-content-gui
```

Or launch the built `bace-content-gui` executable directly. Here’s what you can do today.

- 📝 New/open/save/save-as, clone-as-new, bounded undo/redo, validation, and a TOML source view.
- 🧩 Forms for 21 property families, with pinned ACE property names and editable unknown numeric IDs.
- 📥 ACE/Lifestoned/GDLE JSON import and supported weenie SQL import through isolated MariaDB staging.
- 📤 Legacy JSON/SQL export bundles with a complete native companion and explicit conversion notes.
- 📦 A **Build** tab that compiles native TOML folders into immutable `.bace` files and a binary generation manifest.
- 🎭 Compile EmoteScript drafts, review diagnostics, apply with undo and export `.es` files.
- 🎲 Edit DeathTreasure TOML profiles, import or export JSON and export SQL. Use DAT-based helpers for skills and vitals, bulk armor edits and monster spell chances.
- 👗 Inspect DAT identifiers and preview models, palettes, textures and custom ClothingBases. Inspect a single animation frame with part swaps.
- 🗺️ Browse a loaded generation, edit recipe records, inspect terrain and placement markers in the offline world sandbox, review drafts and build a candidate generation.

Saves check for external edits and preserve dirty state on failure. The offline
builder writes a fresh folder. Activation and live publication are separate
steps. Full EmoteScript grammar coverage, animation playback and live visual
overrides remain open.

Linux UI flows have been exercised. Linux file dialogs need an XDG desktop
portal backend or Zenity. Windows and macOS validation remains outstanding.
Legacy SQL staging currently runs on Linux only.

See [Content Studio](crates/application/bace-content-studio/README.md) and its [coverage register](docs/content-studio-coverage.toml).

> 🪄 A real editor, real files, and a conspicuous absence of “save succeeded” when it did not.

<a id="first-world"></a>
## 🌍 First world setup

The quick start runs without game data. To host a world, use the
[default configuration](crates/foundation/bace-config/src/default_server.toml)
as a checklist. Run the commands below from the same working directory.

| Resource | Default | What to supply |
|---|---|---|
| 🗺️ Game data | `data/dats/` | The [approved](docs/baselines.toml) `client_portal.dat`, `client_cell_1.dat` and `client_local_English.dat` |
| 💾 Shard | `.local/betterace.sqlite3` | A local SQLite file initialized by the CLI |
| 🎲 Gameplay randomness | `state/random-key` | A private key bound to this database. Back it up with the database. |
| 📦 World | `.local/world-packs/` | An accepted generation with its immutable `.bace` files |
| 🔌 Game ports | `127.0.0.1:9000` and `:9001` | The configured UDP address and the next port |

For a fresh Linux installation with the three DATs in place, use a private
MariaDB installation to stage the [pinned world SQL](docs/baselines.toml).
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

Hosts can [review a native TOML content inbox](docs/content-inbox.md) there and
confirm one bounded `.bace` delta publication without restarting the host.

The [host console](docs/host-console.md) runs on loopback. Linux is the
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

### 🧙 SQL → TOML, with actual prerequisites

Legacy SQL conversion uses a private MariaDB installation for disposable staging. The game server uses SQLite.

```sh
BACE_MARIADB_BASEDIR=/path/to/mariadb/usr \
  bace-cli import-sql --input /path/to/weenies.sql --output-directory /tmp/converted-weenies
```

The result is native TOML plus a source/count manifest. Unsupported SQL fails explicitly. Use `world-build` for the complete pinned world dump and `import-sql` for one or more weenies. Arbitrary MySQL SQL never runs against production SQLite.

See [legacy conversion boundaries](crates/content/bace-import/README.md).

### 💾 SQLite publication

In a fresh shell, initialize the database with `bace-cli local-database` first if needed. The following commands use the default SQLite file. If you choose another file, use the same `BACE_DATABASE_URL` for the worker and CLI.

```sh
bace-cli migrate
bace-server content-worker --config tests/fixtures/config/server.toml

# In another terminal with the same database environment:
bace-cli publish --input tests/fixtures/content/minimal.toml --format toml
bace-cli content-status
```

Candidates are immutable. The worker validates data, quarantines rejected batches, and publishes accepted catalog generations through bounded delivery. Publication does not itself spawn an object or start a world. Direct native SQL insertion follows the same durable publication journal.

> 🤖 **Immutable candidates. Bounded queues. Explicit failures.** The infrastructure has read the architecture document.

<a id="assets"></a>
## 🗺️ User-supplied assets

```sh
bace-cli dat-inspect /path/to/client_cell_1.dat --fingerprint

# Example: inspect the portal XP-table record.
bace-cli dat-inspect /path/to/client_portal.dat --record 0x0E000018
```

`--output FILE` requires `--record HEX`. Keep extracted records, DAT
archives and player captures local.

The [DAT reader](crates/assets/bace-dat/README.md) validates sector chains
and indexes, then reads adjacent sectors in batches. The runtime opens
and verifies all three archives concurrently. It prepares terrain, cell
and BSP collision geometry, motion tables, animations, skill and XP tables
and character-generation records. Missing required geometry blocks entry.
Full retail movement and collision coverage remains open.

<a id="validation"></a>
## 🧪 Build, tests, and compatibility oracles

Database integration tests use isolated temporary SQLite files.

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

The [manual DAT timing probe](docs/login-performance.md#read-measurements) also needs `BACE_DAT_SAMPLE`, so the suite above skips it. The zlib check needs Python 3 with its system zlib module. Optional Studio/MariaDB checks are documented in the [Studio README](crates/application/bace-content-studio/README.md). An ignored check is not a passing check. 🧾

### 🔌 LogOff and disconnect regressions

With approved DATs and an accepted full world pack, these tests check the
two different ways a player can leave. One verifies that the client can
select a character again on the same connection. The other verifies that
a failed session still releases its character after disconnect. Run each
in a separate process so the test world starts fresh.

```sh
export BACE_DAT_DIRECTORY="$PWD/data/dats"
export BACE_WORLD_MANIFEST=/path/to/accepted-generation.manifest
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

Only tested features have compatibility evidence. See the [oracle documentation](tools/bace-compat/README.md), [pins](docs/baselines.toml), and [validation record](docs/validation.md). Official ACE defines packet layouts. The [reference policy](docs/baselines.toml) identifies the retail and GDLE evidence used for combat, movement, doors, monsters, salvage and allegiance rewards.

> 🏅 Golden vectors beat “the packet looked right to the AI.” Every time.

<a id="status"></a>
## 📡 What actually works — status without the confetti cannon

| Area | What runs today | What still needs proof or implementation |
|---|---|---|
| 🔌 Networking | Paired UDP, reliable delivery, authentication, DAT negotiation, optional patching and session replacement | Remaining payloads and broader retail-client replay |
| 🧙 Characters | Creation, selection, world entry, inventory loading, progression, [UI layout saves](docs/validation.md#retail-window-and-panel-layout) and same-session reentry | End-to-end qualification with two unmodified clients |
| 🧭 Movement | A single 30 Hz simulation owner, DAT-backed collision, authoritative corrections, portals and [recalls](docs/player-recalls.md) | More terrain, interior and prediction cases |
| ⚔️ Gameplay | Physical and spell combat, creature AI, loot, quests, crafting, fellowship, allegiance and housing paths | Remaining actions, recipes, NPC behaviors and [staff commands](docs/staff-command-matrix.md) |
| 💾 Storage | SQLite WAL, reserved save capacity, revision checks, atomic operations, immutable packs and reviewed live deltas | Sustained overload, restart and recovery qualification |
| 🎨 Authoring | Native editor, import/export, previews, offline sandbox and candidate packs | Full renderer and script coverage, more platform testing |
| 🖥️ Hosting | Authenticated local dashboard, supervised game child, readiness and drain reporting | Native Windows credentials and macOS validation |

### 🧪 What counts as evidence?

The [UDP workload](docs/login-performance.md) exercises real sockets with
automated clients. The [implementation log](docs/implementation-status.md)
records individual retail observations and subsystem tests. The
[network inventory](docs/network-coverage.toml), [action coverage](docs/action-coverage.toml),
[gameplay register](docs/gameplay-parity.toml) and [divergences](docs/divergences.toml)
track the remaining gaps.

After [first world setup](#first-world), you can run the game directly
without the dashboard. Stop any supervised game child for the same shard
first. Only one process can own a world.

```sh
cargo run -p bace-server -- serve
```

<a id="roadmap"></a>
## 🧭 Architecture and roadmap

- 🏗️ [Architecture and ownership](ARCHITECTURE.md)
- 🤖 [Contributor/agent MUST rules](AGENTS.md)
- 📏 [Dependency inventory](architecture.toml)
- 💾 [Persistence](docs/persistence.md)
- 📦 [Runtime pack format](docs/pack-format.md)
- 📥 [Reviewed content inbox](docs/content-inbox.md)
- 🖥️ [Host lifecycle](docs/host-console.md)
- ⚙️ [Physics precision and SIMD gates](docs/physics-math.md)

### 🎯 Next milestones

- 🧑‍🤝‍🧑 Run two unmodified clients through creation, outdoor and dungeon movement, combat, portal travel, visibility changes and reconnects.
- 🧯 Exercise repeated disconnects, stalled saves, restart recovery and long-running memory use with mixed gameplay.
- ⏱️ Repeat the ACE comparison on the same idle host with alternating runs. Measure cold startup separately from warm reads.
- 🛠️ Expand gameplay and authoring coverage, simplify common commands and validate the remaining platforms.

<a id="contributing"></a>
## 🤝 Contributing and license

Read the ownership rules before editing, keep crate roots thin, preserve upstream attribution, and run the relevant checks. Compatibility claims need source provenance and independent evidence. Never commit DAT assets, credentials, or player captures.

PR titles **and descriptions** should include emojis. The important part underneath the emojis is a concrete change, honest validation, and clear limitations. 🧪✨

BetterACE uses **AGPL-3.0-only**. All workspace crates inherit the root license. See [LICENSE](LICENSE) and the [third-party notices](docs/licenses/README.md).

<a id="ai-disclaimer"></a>
## 🤖✨ AI README disclaimer

This README contains AI-assisted prose, enthusiastic emoji, suspiciously organized tables, and an ongoing attempt to put the commands on a diet. Its jokes do not establish compatibility, performance, or platform support.

**The code handles the contracts. The tests handle the evidence. The README handles the ✨presentation✨.**

**The MMO is still responsible for eventually MMOing.** 🏰
