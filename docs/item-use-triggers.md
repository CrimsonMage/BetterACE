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
Run the catalog test in a separate process from the UDP test. Both
install the startup index used to resolve visible clothing setups.

## Activation-only contract items

The four Ancient Tablets (44293–44296) and two Frozen Fortress attunement
shards (51341 and 51370) have ActivationResponse.Emote alone. Their only
Activation row adds the contract, stamps access and deletes the source,
with shared cooldown 100 for two seconds. No Gem.ActOnUse follows.
See `WorldObject_Use.cs` lines 96–125, `Managers/EmoteManager.cs`
lines 103–108 and 313–324, and `Managers/ContractManager.cs` lines
119–160.

A single actor revision and item receipt publish the membership, quest,
cooldown and deletion. The private tracker uses the committed quest
state. BetterACE rejects a full registry before spending the item, even
though ACE can continue to DeleteSelf when AddContract fails.

The `redeem_items` tests check full lists, rollback, replay and shared
cooldown on another object. The ignored `approved_attunement_activation_rows`
checks all six approved scripts and rejects reordered or mismatched ones.
The ignored `authenticated_attunement_activation_stamps_once` checks the
private tracker and durable character and item rows. Run authenticated
fixtures in separate processes for the process-wide startup catalogs.

## Gem Use programs

The 16 player-origin signals are documented in [Signal gems](signal-gems.md).
The [Facility Hub portal gem](facility-hub-gem.md) (49563) has unlimited
uses. It checks Arcane Lore and level, then casts spell 5175 through the
portal service. The same save records the landing, cooldown group 221 and
first completion of `FaciltyHubFound_1111`. The UDP tests cover a player at
each side of the level threshold. Retail visual playback and unrelated
receiver quests remain unverified.
