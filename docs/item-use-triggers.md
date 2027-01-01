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

## Single item rewards

The 12 stamped Silveran ingots (41718–41729) and holiday Present (36897)
select a Use row with Give followed by DeleteSelf. Present also has an
authored private DirectBroadcast. Colored and Rotten Eggs (80098 and
80099) use Goto to select an OpenEgg reward and take one unit through
normal gem consumption. See `Managers/EmoteManager.cs` lines 313–331
and 375–405, and `Gem.cs` lines 52–73 and 116–185. These items all
suppress the routine Give announcement.

BetterACE folds the selected immediate actions into one durable inventory
exchange. A failed grant leaves the original item in place. The exchange
checks the current session, ownership, source revision, use state, room
and burden. It builds the new item's appearance and properties through
the NPC Give materializer. Retries of the same pending operation retain
the chosen reward and ID. A fresh request after a definitive rejection
may roll again. The owner receives the text and inventory changes only
after a matching receipt.

The `redeem_items` tests cover overflow, rollback, retries, incomplete
receipts and replay. With `BACE_WORLD_MANIFEST` and `BACE_DAT_DIRECTORY`,
the ignored `approved_redeem_templates` test checks all 52 authored
outcomes and `authenticated_silveran_redeem_commits_once` exercises the
authenticated Use route and SQLite result using a private starter slot.

## Remaining Use programs

The 16 player-origin signals are documented in [Signal gems](signal-gems.md).
Four Ancient Tablets (44293–44296) and two Frozen Fortress attunement
shards (51341 and 51370) use ActivationResponse.Emote alone. Their
Activation rows require AddContract, StampQuest and DeleteSelf, plus
shared cooldown 100. They need a single character and inventory receipt,
including the private tracker update after commit. The Facility Hub
portal gem (49563) has unlimited uses. It needs a level check, cooldown
221, an inquiry and conditional stamp for `FaciltyHubFound_1111` and
spell 5175 through the authoritative portal transition. These programs
remain unsupported here. This audit does not verify a retail client
session or every receiver quest.
