# 🚀 BetterACE — BetterACEmulator

[![🦀 Rust](https://img.shields.io/badge/Rust-1.96.1-orange?logo=rust)](rust-toolchain.toml)
[![CI](https://github.com/CrimsonMage/BetterACE/actions/workflows/ci.yml/badge.svg)](https://github.com/CrimsonMage/BetterACE/actions/workflows/ci.yml)
[![📜 License](https://img.shields.io/badge/license-AGPL--3.0--only-blue)](LICENSE)

BetterACE reimplements [ACEmulator/ACE](https://github.com/ACEmulator/ACE) in Rust for the unmodified Asheron's Call client.

<a id="status"></a>
> 🚧 **In development.** A [retail client reached Holtburg](docs/implementation-status.md).
> Automated UDP clients exercise character creation, movement, combat, saves and return to the roster.
> Production capacity and long-running stability remain unverified.

[⚡ Quick start](#quick-start) · [💾 Database tests](#database-tests) · [🏁 ACE comparison](#benchmarks) · [🌍 Hosting](#first-world) · [🎨 Content Studio](#content-studio) · [🧪 Tests](#validation)

<a id="quick-start"></a>
## ⚡ Quick start

Install Rust with rustup. The repository pins [Rust 1.96.1](rust-toolchain.toml).
These Bash commands build the server and CLI and run a simulation without game data.

```sh
git clone https://github.com/CrimsonMage/BetterACE.git
cd BetterACE
cargo build -p bace-server -p bace-cli
export PATH="$PWD/target/debug:$PATH"
bace-server check --config tests/fixtures/config/server.toml
bace-server exercise --ticks 300 --players 100 --bodies 1000
```

<a id="commands"></a>
See the [command reference](docs/command-reference.md) or run `bace-server --help` and `bace-cli --help`.

<a id="database-tests"></a>
## 💾 Player storage and benchmarks

**CP05 is the default Rust player journal.** Autosaves skip unchanged revisions.
Use `player_storage = "sqlite"` to keep existing SQLite players. Switching stores does not migrate data.

> ⚠️ [Back up before upgrading CP05](docs/journal-v5.md#operator-limits). Older builds cannot read new records.
> Allow 120 MiB more per shard at default settings.

On SATA with 4,000 synthetic accounts and 30,000 characters, CP05 read 500 characters in
**5.27 ms** vs SQLite’s **18.37 ms**. Startup with lease recovery took **347 ms** vs **534 ms**.

### ⚡ 500 changed players · 32 durable commits

| Paired test | CP05 ms ↓ | SQL ms ↓ | CP05 wins |
| --- | ---: | ---: | ---: |
| NVMe · PostgreSQL | **57.85** | 80.37 | 7/8 |
| NVMe · MariaDB | **58.27** | 234.92 | 8/8 |
| NVMe · MySQL | **63.50** | 896.26 | 3/4 |
| NVMe · SQLite | **76.00** | 419.18 | 4/4 |
| SATA · SQLite | **123.50** | 305.32 | 8/8 |

Each row shows paired medians on a shared machine. SQL services used simpler tables.
MySQL hit redo log pressure during setup. SQLite grouping is test-only.

[📊 Reads and restart](docs/journal-v5.md) · [Save latency and raw results](docs/journal-groups.md) · [Run locally](crates/storage/bace-db-sqlite/benchmarks/README.md#grouped-cp05-saves) · [Read API design](docs/storage-api-design.md)

<a id="benchmarks"></a>
## 🏁 BetterACE vs. ACE

**BetterACE journal / historical ACE with MariaDB** · [15-second loopback hold](docs/login-performance.md)

| Players | Group entry | Group LogOff | Mean footprint incl. DB |
| ---: | ---: | ---: | ---: |
| 250 | 15.31 / 15.95 s | 11.52 / 126.93 s | 617 / 1,299 MiB |
| 500 | 14.58 / 36.72 s | 24.25 / 150.53 s | 732 / 1,368 MiB |
| 1,000 | 24.63 / 63.59 s | 60.25 / 150.56 s | 911 / 1,812 MiB |

### 🌐 1,000 clients · 60 seconds · 224 landblocks

**1,000/1,000 saved and logged off.** Occupancy ranged from 971 to 1,000
during 250 roster round trips. The server shut down cleanly.

| Server only | Minimum | Mean | Maximum |
| --- | ---: | ---: | ---: |
| RAM, MiB RSS | 2,556 | 2,565 | 2,574 |
| CPU, cores | 1.01 | 1.10 | 1.34 |

9,743 player writes · 3,940 messages · 29 kill notices · 7 loot receipts

[Run details](docs/mixed-minute.md) · [300 samples](docs/mixed-minute.csv) ·
19 of 27 corpse opens unconfirmed · 10,240 players untested

<a id="first-world"></a>
## 🌍 Host a world

1. 🗺️ Supply the [approved DAT files](docs/baselines.toml) in `data/dats/`.
2. 📦 Follow [first world setup](docs/command-reference.md#first-world) to initialize SQLite, create the private RNG key and activate a world pack. Building from legacy SQL requires Linux and private MariaDB staging.
3. 🔐 [Provision a host password](docs/command-reference.md#host-console), then run `bace-server`. The [host console](docs/host-console.md) opens at `http://127.0.0.1:8080` by default. Host and player accounts are separate.

The first launch without an explicit configuration creates [`server.toml`](crates/foundation/bace-config/src/default_server.toml).
Back up the database, RNG key and accepted packs together. Linux is the tested
host platform. Windows credential provisioning is unsupported and macOS remains unverified.

<a id="content-studio"></a>
## 🎨 Content Studio

```sh
cargo run -p bace-content-gui
```

[Content Studio](crates/application/bace-content-studio/README.md) edits native
TOML, imports legacy templates, previews assets and builds immutable `.bace` packs.
See [conversion and publication](docs/command-reference.md#content),
[reviewing live changes](docs/content-inbox.md) and [pack performance](docs/pack-performance.md).

<a id="validation"></a>
## 🧪 Build and test

On a shared Linux machine, the [🛡️ benchmark guard](docs/benchmark-guard.md) checks memory pressure and prevents overlapping guarded runs.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo xtask check
```

[🔬 Asset and compatibility tests](docs/command-reference.md#validation) · [📡 Network coverage](docs/network-coverage.toml) · [⚔️ Gameplay gaps](docs/gameplay-gap-tracker.md)

<a id="contributing"></a>
## 🤝 Contributing and license

Read the [architecture](ARCHITECTURE.md) and [contributor rules](AGENTS.md).
Include emoji in PR titles and descriptions, describe what you tested and
preserve upstream attribution. Keep DATs, credentials and player captures private.

📜 [AGPL-3.0-only](LICENSE) · [Third-party notices](docs/licenses/README.md)
