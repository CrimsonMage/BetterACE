# Facility Hub Portal Gem

Use an owned Facility Hub Portal Gem at level 10 or higher with at least
10 current Arcane Lore. The gem stays in inventory. A successful use
starts the 30-second shared cooldown and records the discovery quest
once. Using it again after the cooldown still sends the player to the hub.

## Verified content

The accepted ACE-World v0.9.295 pack and local retail DATs agree on the
spell identity. The quest key intentionally retains the spelling in the pack.

| Source | Decoded evidence |
| --- | --- |
| Template 49563, namespace 1 | Gem, type 38. UnlimitedUse (bool 63) is true. ItemDifficulty (int 109) and UseRequiresLevel (int 369) are both 10. SharedCooldown (int 280) is 221 and CooldownDuration (float 167) is 30 seconds. |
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
   204–209, 289–295 and 327–337 check the item, trade, Arcane Lore, level and shared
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
5. `WorldObject_Magic.cs` lines 347–365 and
   `../Entity/SpellFormula.cs` lines 15–23 and 293–313 supply the target
   script and its scale. Formula component 3 is copper, giving scale 0.4.
   `Player_Location.cs` lines 772–780 send the gem user the private Magic
   message “You have been teleported.”

## BetterACE execution and hardening

The runtime attaches the authenticated Use sequence to the inventory
object and its saved revision. One bounded job resolves the current gem
program and spell against the accepted pack and DAT. The normal region
request service prepares the destination. The binding motion service
provides the DAT Sanctuary action and any transition to peace mode. This
path issues no stone sound and changes neither the player's bind point
nor the last portal.

A combat user enters peace for Sanctuary. Restoration waits for the
destination and client acknowledgments for that exact teleport. The
normal combat driver rechecks the character binding, body incarnation,
physical profile revision, equipment and DAT style before changing mode.

`Player_Inventory.cs` lines 1927–1943 allow the bow and arrows to be
equipped in either order and compare their AmmoType values when present.
An unloaded bow has no launch specification. The combat owner also
rejects a stale launch request if the bow has no ammunition. On character
entry the cold worker reads the equipped projectile's saved setup and
scale to prepare its collision shape. The base combatant takes its
required melee timing from the avatar's HandCombat data when a launcher
is equipped. The physical profile retains the launcher style and its
own shoot and reload motions. A player with a launcher equipped cannot
start a melee attack.

The retail BowCombat shoot recovery uses animation `0x0300045a` from
frame 1 to frame 0 at −30 fps. Pinned ACE
`Physics/Animation/AnimSequenceNode.cs` lines 96–112 clamps the high
frame to the low frame, giving one inclusive frame. The missile recovery
timer counts that frame as 1/30 second. Missing animations, invalid
frame indices and missing projectile shapes still stop preparation.

Missile restoration requires a launcher in the equipped weapon slot.
Bow, crossbow and atlatl also require equipped ammunition, following
`Player_Combat.cs` lines 824–868. A thrown weapon needs no separate
ammunition. The player stays in peace if the required equipment is absent.
Death, recent PK combat, stale travel or cancellation discard the
pending return. Mode updates are private and the normal motion stream
carries the style change to observers.

Simulation checks the entered session, ownership, item revision, trade
state, activation requirements, life, ground contact, busy state and
recent PK combat. It waits for both the timer and the action completion
callback. A stale motion or interrupted action cannot start a teleport.
Every tick records manual translation, jump requests and loss of ground
contact even if cancellation output is waiting behind a full batch. The
callback rechecks the gem, actor, accepted cell and movement epoch. A pose
delta alone cannot distinguish player movement from the authored DAT
transition. For example, animation `0x03000449` moves the avatar 9.25 cm
when leaving HandCombat. Geometry validation and transit use the portal
owner.

BetterACE defers the stamp and cooldown until the portal receipt arrives.
This differs from ACE's early OnUse and cooldown dispatch. A rejected
operation leaves the stamp, cooldown and gem unchanged. The portal save
includes the destination, conditional quest change and registry change
under one player revision. The gem is the cooldown caster. There is no
spell mana or component debit. Death after a durable commit retains the
paid effects and marks the actual position dirty again. A successful
cast publishes the target effect and hide script to the owner and known
observers. Travel feedback and UseDone stay private.

## Regression coverage

- Runtime `recalls::bindings::facility_hub` checks the approved item and
  spell, altered scripts, missing properties and the private response
  codes. The content test uses `BACE_WORLD_MANIFEST` and
  `BACE_DAT_DIRECTORY`.
- Simulation `kernel::recalls::facility_hub` covers stale sessions and
  revisions, a trade hold, interrupted motion and a due timer without a
  callback. The interruption tests include manual movement, a jump,
  cancellation beyond the 32-event limit, disconnect and a superseding
  server teleport. `kernel::portals::gem_receipt` covers rollback, retry, replay
  and death after durable acceptance.
- `bace-runtime/tests/portal_saves.rs` checks recovery of the quest and
  cooldown, repeat use after expiry, unrelated registry entries, stale
  quest changes and incomplete receipts.
- The authenticated UDP fixtures in
  `game_runtime/tests/entered/facility_hub.rs` exercise the level boundary,
  destination, retained gem, shared cooldown, quest stamp and user
  feedback. The melee, magic and missile cases verify peace mode for
  Sanctuary and a return to the original stance after materialization.
  The missile fixture creates an Aluvian trained in Missile Weapons,
  then wields the Training Shortbow and 250 Arrows from pinned ACE
  `starterGear.json` lines 987–1004. It verifies BowCombat, both
  persisted equipment slots and the unchanged ammunition count, then
  logs off and re-enters the Hub with both items still equipped.
  These fixtures use a protocol client.
  A stock-client visual check remains outstanding.
