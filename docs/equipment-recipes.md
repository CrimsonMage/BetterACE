# Equipment recipes

An owned tool can upgrade a single unequipped item through `UseWithTarget`.
The original item keeps its GUID, creation time and unrelated properties.
The server verifies the tool’s target mask and recipe requirements, reserves
both items and publishes the update after the inventory transaction commits.

| Recipe IDs in Patches v0.9.295 | Effect |
| --- | --- |
| 3977, 9069 | Ivory clears attunement, records the craftsman and restricts wielding to that character. |
| 4426, 9070, 8003 | Leather retains an item. Sandstone removes retention. |
| 6798, 6799 | Apply or remove a left-hand tether. |
| 8527–8528, 8751–8755 | Slayer stones and Lucky White Rabbit’s Foot. |
| 8934, 9125, 9127–9129, 9131–9132 | Force gems, weapon augmentations and amplifications. |
| 9231–9233 | Armor augmentations. |

The ordinary recipes consume one unit. Eternal Ivory and Eternal Leather
survive use. These recipes have no difficulty, new product or skill award.
Equipment with a stack limit above one, equipped targets, external objects,
tailoring and unreviewed property changes are outside this path.

## Evidence

[ACE 47edade3](https://github.com/ACEmulator/ACE/tree/47edade3bd3f6044b676d4eb877c4965c7eda62b/Source/ACE.Server)
defines the target check in `WorldObjects/Player_Use.cs` and the recipe
lookup, chance, modification order, actor copies and update in
`Managers/RecipeManager.cs`. Exact cookbook pairs take precedence.
`Managers/RecipeManager_New.cs` supplies fallback rules for ivory, retention,
slayer stones, tethers and the rabbit’s foot. The scripts for retention and
the rabbit’s foot use the existing compiled ACE mutation vectors.

The full-pack test distinguishes 10,506 compatible pairs from 123 pairs
with missing templates and 45 clothing targets for armor-only tools.
These counts measure preparation. Each actual item still has to meet the
authored requirements. The authenticated UDP test exercises a Stormwood axe,
a duplicate upgrade, Eternal Ivory, Eternal Leather and Sandstone. It reads
the saved item after the response and checks that the duplicate leaves the
weapon and the second tool intact. Reusing a spent gem must produce
`UseDone(0)` on queue 9 under `Player_Use.HandleActionUseWithTarget` and
`Network/GameEvent/Events/GameEventUseDone.cs`. Invalid zero or identical
IDs also end the action without a mutation. BetterACE omits the additional
self-target warning. The simulation test requests logout during ClapHands
and checks the return to Ready releases the actor after rollback.

With the [runtime test environment](../crates/application/bace-runtime/README.md)
configured, run the following tests under the [benchmark guard](benchmark-guard.md)
on Linux workstations.

```sh
cargo test -p bace-crafting --test native_recipe equipment_recipe
cargo test -p bace-simulation --test crafting equipment_recipe
cargo test -p bace-runtime --lib equipment_recipe -- --ignored --test-threads=1
```
