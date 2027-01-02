# Item timers and character restrictions

The [ACE reference](https://github.com/ACEmulator/ACE/tree/47edade3bd3f6044b676d4eb877c4965c7eda62b/Source/ACE.Server)
is pinned in [baselines.toml](baselines.toml). These properties already fit the
versioned item save. Hosts need no new columns.

| Property | Meaning |
|---|---|
| Int 98, CreationTimestamp | Creation time in UTC seconds. Restoring or transferring an existing item preserves its age. |
| Int 267, Lifespan | Lifetime in seconds from creation. Time offline counts. No property means no lifespan limit. |
| Int 268, RemainingLifespan | Computed for the current appraisal. A previous value cannot refresh the timer. |
| String 25, CraftsmanName | Public maker credit. The account name and raw character identifiers stay private. |
| IID 31, AllowedActivator | Character allowed to use the item. Appraisal flag 94 advertises the restriction. |
| IID 38, AllowedWielder | Character allowed to equip the item. Appraisal flag 85 advertises the restriction. |
| Int 280 and Float 167 | Shared cooldown group and duration. Bool 108 is the separate RareUsesTimer flag. |
| Float 44, TimeToRot | Ground decay, independent of carried time. An absolute lifespan takes precedence. |

## Behavior

The simulation checks the bound character ID. Changing the displayed name or
sharing an account grants no permission. Pinned ACE checks the wielder in
`WorldObjects/Player_Inventory.cs`. BetterACE also enforces AllowedActivator
for owned Use and UseWithTarget. Direct page reads, edits and inscriptions
also recheck permission so a guessed book ID cannot bypass Use. These extra
server checks are intentional.
`Network/Structure/AppraiseInfo.cs` derives the public flags while respecting
authored values. `Managers/RecipeManager.cs` supplies the crafting copy rules.

Splitting a stack preserves its creator, maker credit, character restrictions
and original lifetime. Merging stacks requires those values to match. Ordinary
untimed stacks can still merge across different creation dates.

`WorldObjects/WorldObject_Tick.cs` truncates the remaining seconds before
checking for zero. BetterACE schedules the corresponding deadline once per
timed online item. It checks the earliest deadline without scanning every
player. Busy items retry after five seconds. One equipment transaction retires
a worn item and its passive effects even when the pack is full. The server
sends the removal and dust notice only after the inventory change commits.
Session changes and stale revisions invalidate the request.

## Scope and tests

This covers online player inventory, including eligible items inside carried
packs. Expiry of containers and automatic retirement of ordinary dropped items
or items left in world storage remain unsupported. The [ground decay rules](../crates/gameplay/bace-inventory/src/lifespan.rs)
model ACE `WorldObject_Decay.cs` for future world removal. They distinguish
the five-minute default, -1 for never, active generators and open containers.
Corpse decay has its own lifecycle.

Run the focused checks without client assets.

```sh
cargo test -p bace-inventory --test lifespan
cargo test -p bace-simulation --test inventory_commands lifespan
cargo test -p bace-simulation --lib full_pack_equipment_expiry
cargo test -p bace-runtime --lib merging_cannot_refresh_rebind_or_erase_credit
```

The [runtime replay instructions](../crates/application/bace-runtime/README.md)
cover timed appraisal, denied actions and expiration using the approved assets.
Retail client wording and rendering still need a live check.
