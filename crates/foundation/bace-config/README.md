# bace-config

Status: implemented.

TOML configuration loading and validation.

`ServerConfig::load_or_create_default(path)` creates a commented, valid
`server.toml` on first run and returns whether it created the file. It publishes
the complete template without replacing an existing file. The generated file
names conventional local paths (`data/dats`, `.local/world-packs`, and
`state/random-key`); gameplay readiness remains closed until approved assets,
an accepted world pack, and the private RNG key are actually provisioned.
`world_name` defaults to `BetterACE` for the authenticated `ServerName` login
message. It accepts 1–128 printable ASCII characters to keep the wire encoding
bounded and valid. Existing configuration files without this key retain the
default.

`ServerConfig::resolve_database_url()` uses a nonempty URL from the named
environment variable first and then `database_url` from TOML. The first-run
template uses `sqlite://.local/betterace.sqlite3`. Relative database paths are
resolved from the process working directory.

See root ARCHITECTURE.md and AGENTS.md for MUST rules.


Optional TOML `[accounts]`, `[network]` and `[dat_distribution]` sections preserve
existing config compatibility. `accounts.allow_auto_creation` defaults true;
`dat_distribution.enabled` defaults false and is explicit in new templates.
Enable it only to patch older client DATs; startup scans the approved Portal
and Language archives to prepare transfer metadata and can take minutes.
Enabling it requires `dat_directory`.
Network settings bound worker/queue/admission budgets and authentication/session
timeouts. Enabling a setting does not bypass runtime readiness or asset validation.

`random_key_file` names the provisioned private gameplay RNG key. The default is
unset; runtime refuses random gameplay admission until the file is loaded and its
fingerprint is bound to the database. Provisioning is an explicit tooling action.

`treasure_table_set_id` defaults to 1 (pinned ACE) and selects an accepted
namespace-52 `.bace` table set for the game child at startup. A missing selected
record blocks startup; changing the selection requires a child restart.

`content_inbox_directory` defaults to `state/content-inbox` and names native
TOML staged for authenticated host review. Files there are never imported on
startup or by a filesystem watcher. `pack_directory` and a working SQLite
URL are required before a review can compare against the accepted generation.

`[world]` settings are restart-only immutable policy inputs. Default zone sets are
the pinned ACE 37 no-relog, 19 no-death-drop and 12 no-kill-XP landblocks; explicit
empty lists replace defaults. `world.example.toml` documents six startup preload
entries, including Hebian-To enabled and Holtburg disabled. Preload requests cold
preparation once; permanent residency additionally prevents inactivity unload.
`ace_world_zones` compares all defaults with the compiled-original ACE fixture.
`world.death.creatures_drop_createlist_wield` is an explicit restart-only ACE
treasure-selection option. It defaults to false; both original-oracle branches
can be selected without inferring the value from a live item placement.
`[chat_api]` is separately disabled by default and accepts only a loopback listener;
bot credentials remain in a separate private file.

`[chat_policy]` carries restart-only ACE channel gates, separately from
`[chat_api]` bot authorization. Defaults match `PropertyManager`: all disable,
echo and age flags false, `inform_reject=true`, numeric age/level thresholds zero.
Negative numeric thresholds and unknown keys are rejected.

The top-level `player_storage` defaults to `"journal"` even if omitted.
Set it to `"sqlite"` to open SQLite player records. The
[stores](../../../docs/journal-v5.md) are independent. There is no automatic
migration or fallback. Unknown values fail validation.

The [storage API](../../../docs/storage-api-design.md) defaults to disabled.
An enabled service requires loopback, an independent client file and at
least one resource. It does not change the player storage selection.

The optional [player command settings](../../../docs/player-commands.md#host-settings) default to disabled in existing and new configurations.

The [player command settings](../../../docs/player-commands.md) gate quest
information, character options, version output and bug report links.
All four default to disabled. In `[world]`, `chess_ai_delay_seconds` sets the
wait for a computer opponent when the second seat is empty. Zero disables it.
