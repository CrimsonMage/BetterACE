# Inventory emotes on direct Use

The reference is ACEmulator/ACE 47edade3 under
`Source/ACE.Server/WorldObjects`. A direct Use on inventory goes through
`Player_Use.cs` lines 176–240, then `WorldObject_Use.cs` lines 84–124.
Using a source **on another item** has a separate crafting route.

## Umbral Crucible halves

The accepted ACE-World 0.9.295 pack has one immediate Sound in the
Use category of each Umbral Crucible half (71273 and 71297). The
`SourceContainedTargetContained` flag also allows the recipe path.
`Managers/EmoteManager.cs` lines 1241–1244 send sound 1 from the item
identifier. `WorldObject_Networking.cs` lines 1413–1443 route a contained
object's broadcast through the carrier when the object has no physics.
`CraftTool.cs` lines 55–58 leave the item intact.

BetterACE checks the active session, ownership, placement, trading state
and item revision. The item sound goes to the owner and observers before
private UseDone. No charge, timer or inventory operation is created.
The `signal_gems` simulation tests reject stale and repeated requests.
With `BACE_WORLD_MANIFEST`, the ignored runtime test
`approved_crucible_halves_are_sound_only_and_other_tools_do_not_match`
checks both halves and excludes tools with other effects.

## Pickup and drop review

None of the accepted templates with PickUp, Drop, Wield or UnWield
scripts has MaxStackSize above one. In ACE `Player_Inventory.cs` lines
1076, 1091, 1447 and 1626 invoke those pickup and drop triggers.
The separate split handlers beginning at line 2243 do not. Keep splits
free of extra quest or speech triggers. Combined pickup and wield and
the emote test sword (6385) remain separate cases.

## Additional Use programs

The 16 player-origin signals are documented in
[Signal gems](signal-gems.md). Further programs include the 12 stamped
Silveran ingots, the holiday Present, Colored and Rotten Eggs, the Facility
Hub portal gem (49563), four Ancient Tablets (44293–44296) and two Frozen
Fortress attunement shards (51341 and 51370). Contract, quest and removal
actions need an atomic operation. This audit does not verify a retail
client session or every receiver quest.
