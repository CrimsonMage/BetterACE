# Salvaging

Use the Ust (WCID 20646) on carried items. BetterACE accepts the authenticated
`CreateTinkeringTool` action (0x027D) and sends one `SalvageOperationsResult`
(0x02B4) for each resulting bag. An empty result acknowledges a request that
produced no bags. The first response lists unsuitable items once.

The [live route](../crates/application/bace-runtime/src/game_runtime/crafting/salvage.rs)
reads current skill values, augmentation rank, ownership and item revisions
from the accepted player snapshot. It prepares only the needed bags on a cold
worker. The simulation rechecks state, capacity and item revisions before
reserving the tool, sources and outputs. Only an adopted commit can produce
a successful inventory update. Removal, bag creation, placement, burden and
results share one owner-only ordered batch. When only a recovery timer ages,
the [crafting save](../crates/application/bace-runtime/src/crafting_service/freezing.rs)
retains the player's reserved revision. Any pending routine save keeps its
original deadline.

## Compatibility and limits

- [ACE Player_Crafting.cs](https://github.com/ACEmulator/ACE/blob/47edade3bd3f6044b676d4eb877c4965c7eda62b/Source/ACE.Server/WorldObjects/Player_Crafting.cs)
  defines the tool and 72 material classes. The [wire fixtures](../crates/network/bace-wire/tests/fixtures/crafting.tsv)
  cover the action, result and empty response.
- [GDLE Player.cpp](https://gitlab.com/Scribble/gdlenhanced/-/blob/353cbab52ef7da2b7063bc3e3f008461d8531693/Source/Player.cpp#L2389)
  governs the 195-divisor yield and skill selection under the [reference policy](baselines.toml).
  The [formula tests](../crates/gameplay/bace-crafting/tests/salvage.rs) use
  independent C++ vectors. Bags hold up to 100 units. Combined value caps at
  75,000 per material.
- Requests accept up to 300 item IDs. Duplicate IDs, a tool in the input list,
  missing output templates and mismatched materials fail before consumption.
  Unknown IDs are skipped without searching other players. Equipped, stacked,
  traded, retained and otherwise ineligible items remain intact. The player
  needs space for all output bags before the operation starts.

## Reproduce

Run the domain and runtime tests in the [benchmark guard](benchmark-guard.md)
on supported workstations. The final command needs the approved DATs and
`BACE_WORLD_MANIFEST` for a full Patches pack. Set `BACE_TEST_PLAYER_STORAGE=journal`
to exercise the player journal in the UDP test. The fixture uses SQLite by default.

```sh
cargo test -p bace-crafting --test salvage
cargo test -p bace-runtime --lib crafting
cargo test -p bace-runtime --lib salvage -- --ignored --nocapture --test-threads=1
```

The [UDP regression](../crates/application/bace-runtime/src/game_runtime/tests/entered/salvage.rs)
uses a new character, an Ust and two Rusted Maces (WCID 23321). It checks
oversized requests, a wrong tool, duplicate and unsuitable items, both maces
and their recombined iron bags. It waits for removals and creates on separate
queues and verifies durable units, value and workmanship. The separate pack check
loads every mapped material. Stock-client UI behavior remains unverified.
