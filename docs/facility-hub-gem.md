# Facility Hub Portal Gem

**Direct Use is unsupported in the reviewed BetterACE revision `314b002`.**
Receiving the gem from an NPC and using it are separate operations. The
gem needs a delayed item action and a durable teleport with two player
state changes.

## Verified content

The accepted ACE-World v0.9.295 pack and local retail DATs agree on the
spell identity. The quest key intentionally retains the spelling in the pack.

| Source | Decoded evidence |
| --- | --- |
| Template 49563, namespace 1 | Gem, type 38. UnlimitedUse (bool 63) is true. UseRequiresLevel (int 369) is 10. SharedCooldown (int 280) is 221 and CooldownDuration (float 167) is 30 seconds. |
| Template data IDs | UseUserAnimation (27) is Sanctuary `0x10000057`. Spell (28) is 5175. |
| Template emote rows 86072 and 86073 | Use (7) runs InqQuest (21). QuestFailure (13) runs StampQuest (22). Both name `FaciltyHubFound_1111`, with probability 1 and zero action delay. |
| Quest 2746, namespace 23 | `FaciltyHubFound_1111` has a solve limit of one and minimum interval zero. |
| Spell 5175, namespace 38 | Facility Hub Recall sends to cell `0x8a020212` at `[58.6391, -89.9231, 6.005]` with rotation `[0.995004, 0, 0, -0.099833]` in WXYZ order. |
| Retail SpellTable | Spell 5175 is Facility Hub Recall, meta type 8, target effect 16. ACE names it `PortalSendHubNPE`. |
| Retail EnvCell and Environment | Cell `0x8a020212` references structure 0 in environment `0x0d000103`. The structure decoded with 20 physics polygons. |

## ACE sequence

Sources below are relative to `Source/ACE.Server/WorldObjects` in
[the pinned ACE revision](https://github.com/ACEmulator/ACE/tree/47edade3bd3f6044b676d4eb877c4965c7eda62b/Source/ACE.Server/WorldObjects).

1. `Player_Use.cs` lines 176–240 and `WorldObject_Use.cs` lines 84–124,
   289–295 and 327–337 check the item, trade state, level and shared
   cooldown. ACE starts the cooldown and dispatches OnUse before ActOnUse.
   `Managers/EnchantmentManager.cs` lines 284–311 records the item as caster
   and sends the player an enchantment update.
2. `Managers/EmoteManager.cs` lines 621–634, 1266–1279 and 1916–1919
   select QuestSuccess when the player has the quest and cannot solve
   again. The missing stamp takes QuestFailure. Once stamped, the solve
   limit prevents another stamp. Later uses after cooldown still cast.
3. `Gem.cs` lines 52–184 and `Player_Use.cs` lines 268–313 check busy,
   teleport and jumping state and play the full Sanctuary motion. The
   callback checks life and inventory again before casting with the gem
   as item caster. UnlimitedUse leaves the gem intact.
4. `WorldObject_Magic.cs` lines 1315–1348 reject an active PK timer.
   On success ACE hides the player, adjusts the dungeon position,
   teleports and sends the magic travel message. The two-second delay
   there is commented out. The item motion still takes time.

## Remaining BetterACE work

- Route an owned gem through authenticated Use. The runtime's
  `game_runtime/portals/traversal.rs` recognizes world portals and summons.
  The signal gem handler emits a signal. Neither owns this spell callback.
  Prepare the item, spell, motion and destination region through bounded
  work tied to the current session. Handle region completion and failure
  in `game_runtime/world.rs`. Validate the destination against loaded
  geometry before reserving transit.
- In simulation, check ownership, item revision, trade, level, cooldown,
  grounded state and action availability. Revalidate the binding, item,
  life and PK eligibility at motion completion. Preserve cancellation and
  stance restoration. The binding motion code in `kernel/recalls` currently
  expects a registered world object. The emote crate's `ItemQuestProgram`
  handles pickup, drop and equipment transitions without this Use inquiry.
- Extend `PortalServiceTicket`, `portal_service/freezing.rs` and
  `portal_saves.rs` to commit the conditional quest change, cooldown and
  destination in one revision-checked operation. Registry reservation in
  `kernel/portals/preparation.rs` alone does not save a new cooldown.
  Define how death during the post-commit interval in
  `kernel/portals/completion.rs` reconciles the durable and live outcomes.
  Adopt each change once on the matching receipt and resolve uncertain
  commits before retrying. Withholding both state changes on rejected
  activation would be deliberate BetterACE hardening relative to ACE's
  early cooldown and OnUse dispatch.

## Verification boundary

Read-only probes used the pack lookup and world-record decoders and the
retail SpellTable, EnvCell and Environment decoders. They verified the
records above. They did not exercise collision acceptance, a live gem use,
client feedback or restart recovery.

Regression coverage should include levels 9 and 10, a second gem sharing
group 221, repeat use after expiry, an existing stamp, movement interruption,
trade or item transfer during animation, PK combat, missing destination
assets, death, replay, rollback and restart. Check the retained item,
single quest solve, remaining cooldown, accepted landing, enchantment
update, travel message and exactly one UseDone.
