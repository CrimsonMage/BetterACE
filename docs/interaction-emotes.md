# Object interaction emotes

The baseline is ACEmulator/ACE `47edade3`, under
`Source/ACE.Server/WorldObjects`. The control paths are
`Managers/EmoteManager.cs` (Activate, DirectBroadcast, LocalBroadcast,
OnUse, OnActivation, OnPickup, OnDrop, OnWield and OnUnwield),
`WorldObject_Use.cs` (OnActivate), `WorldObject_Properties.cs` (Active and
ActivationResponse), `Door.cs` (SetLinkProperties), `Player_Inventory.cs`
and `WorldObject_Equipment.cs`. The system chat fixture follows ACE
`Network/GameMessages/Messages/GameMessageSystemChat.cs` and
`ACE.Entity/Enum/ChatMessageType.cs`. Door motion and lock handling retain
the existing GDLE baseline at `353cbab5`.

## Activate

The runtime routes native action 15 through the existing bounded NPC
service. The simulation validates the exact pending proposal and resolves
IID 16 from the admitted source. The link is per instance. Actors can
share a compiled program. If the link is absent, only a current generator
member can address its owner. Generated creatures must still match the
owner's incarnation and content revision. A stale explicit link never
falls through to the generator.

Supported same-block destinations include remote doors through ordinary
lock and motion checks, active Generate responders through the generator
owner, and registered scripts through the target's Use or Activation
category. [Compound response checks](compound-emotes.md) also cover
Generate, Talk, Use and Emote in combination. Spell traps, unloaded
targets, archived sources and creating new world
placements from otherwise unadmitted link rows remain unsupported.
Door motion hooks still control solidity.

## Door and inventory text

Successful door activations project the immediate, unconditional Use
LocalBroadcast to observers. Front-side door prompts and chest Talk use
the private route on accepted opens. Resets, contact motion, scripted state and
physics hooks do not replay this text. This is deliberately narrower
than ACE's pre-use notification on failed attempts.

Committed external pickup and equipment changes use authoritative
before/after placements and the current owner's matching item revision.
Only the owner receives immediate DirectBroadcast messages. The
selection uses the ordinary cumulative emote thresholds and a stream
scoped to the world epoch, operation, item and category so a projection
retry cannot change the draw. The full text is budgeted before updating
reliable counters. Slot-only changes and internal bag movement do not
replay a pickup.

The accepted pack surveyed during implementation contains five doors
with Use LocalBroadcast and 114 immediate item broadcast sets over
15 templates. The four prism chest Activation sets have a CastSpell
response without Emote. They are not ordinary Use broadcasts. General delayed item
scripts and text substitutions remain unsupported here. See `house-finder-and-activation.md` for hidden hooks.

## Drop and pickup quests

ACE `Player_Inventory.cs` invokes `OnDrop` for a transfer to an external
container (1076) and a successful ground drop (1447). It calls `OnPickup`
in the opposite direction (1091). BetterACE checks the same ownership
boundary from the inspected roots and rechecks the result against the
saved item and its placement. A slot change or a move inside one's own bag
cannot trigger these quests. Partial stack operations use other paths.

The admitted actions are immediate StampQuest and EraseQuest, including
ordered lists. The quest registry previews the named keys with the original
capacity and revision. Inventory and all edits share one character revision
and one SQLite placement transaction. Rejected receipts leave the live
registry unchanged. Conditional, delayed or unsupported scripts never
apply a prefix.

ACE-World 0.9.295 includes the Memory Game axe, mace, spear and sword
(29613, 29616, 29619 and 29620), which stamp on deposit and erase on
pickup. Augmentation gem 29295 also erases on pickup. The 22 Silveran
tokens stamp PlayerReceivedSilveranToken and erase CanPickupSilveranToken.
The Color Puzzle card (29649) erases seven old flags and selects one
of eight `pick_riddle` continuations. ACE EmoteManager Goto uses category
32 with the named quest. The retained draw selects the same TextDirect
and StampQuest pair during preparation, save validation and publication.
Only a committed pickup can send the clue. The private UDP test
`color_puzzle_pickup_commits_the_riddle_shown_to_the_player` checks all
eight authored thresholds and compares the received clue with SQLite.

Seven Academy item scripts contain a single delayed PopUp. A bounded queue
tracks the acquiring session and binding after inventory publication.
`academy_pickup_popup_follows_committed_placement_once` checks the delay
and delivery count. [Item speech](item-speech.md) describes the separate
Say and Goto handler for the test sword.

## Checks

* Simulation admission and switch tests exercise exact proposals, remote
  door hooks, block rejection, stale or missing links, parent occupancy,
  response selection, and inactive targets.
* Runtime tests check fixed system chat bytes, item placement transitions,
  probability boundaries, and rejection of partial scripts. With an
  accepted `BACE_WORLD_MANIFEST`, run
  `cargo test -p bace-runtime --lib game_runtime::doors::emotes -- --include-ignored`
  for the five authored doors, four chests, coin and mask fixtures.

* `cargo test -p bace-simulation --test inventory_commands drop_stamp`
  checks rejected and repeated receipts plus a competing NPC quest stamp.
  With the accepted world and DATs, run
  `cargo test -p bace-runtime --lib memory_game_drop -- --ignored`
  for the authored rows and a private starter-slot UDP drop and pickup with
  SQLite verification. `authenticated_owned_storage_and_floor_hook` repeats
  the quest changes on a private purse in house storage and on a hook.

These tests do not establish live retail-client playback or coverage of
all world placements.

## Equipment quest flags

ACE `WorldObject_Equipment.cs` lines 185–192 invokes Wield and UnWield.
BetterACE collects those transitions from the full equipment proposal,
including items displaced to make room. Unwield runs before Wield. A
change between slots with the same equipped state is ignored. For a
single immediate StampQuest or EraseQuest the cold candidate records
the outcome of the operation-scoped probability draw. Simulation checks
the ID, template, direction and ordering. The placement save checks the
instance script again. The equipment change owns the character revision
for every accepted flag edit.

`wield_and_unwield_commit_exact_quest_with_equipment` checks 22 pairs
including the 3% and 10% thresholds on four fishing rods. It applies
the Tusker Mask scripts to an isolated wand, then verifies SQLite on
wield, unwield and immediate re-wield. [Equipment motions](equipment-force-motion.md)
and [test sword chains](item-speech.md) have separate admission checks.

## Picking up directly into an equipment slot

For an item lying on the ground, `GetAndWieldItem` follows ACE
`47edade3` in `Player_Inventory.cs` lines 1536–1630, 1840–1854 and
`Creature_Equipment.cs` line 334. On successful equip, Wield runs
first. ACE updates encumbrance, plays the pickup sound, then runs
PickUp and notifies the generator. The immediate action paths in
`Managers/EmoteManager.cs` lines 1623–1640 and 1668–1690 allow both
categories to complete in order.

BetterACE uses the accepted approach and pickup animation. A completed
motion allows a bounded equipment preparation, with a final simulation
check of actor epoch, source revision, world placement, cylinder reach
and clear path. Slot, burden and wield requirements still apply. The
item moves directly from world to equipped in one receipt. The same
transaction covers its registry and player effects. An unsaved generator
member uses the existing first-save placement check. Ground visibility
retires only on commit, followed by the equipped appearance and sounds.
A failed equip leaves the item in place.

In the accepted pack, 6385, 21373, 27435 and 51854–51859 have both
categories. Coin 27435 has two Wield messages and two PickUp messages.
The masks draw each category independently. A carried sword has no world
speaker, as described in [item speech](item-speech.md). Three additional
wearable pickups (13239–13241) use delayed Academy popups. Direct wield
from a chest, corpse or other external container, external stack splitting
into equipment, and general conditional OnQuest scripts are unsupported
by this route.

The simulation checks `ground_wield_approaches_and_requires_completed_motion_and_current_epoch`
and `ground_equipment_is_one_transfer_and_rejects_stale_or_overweight_requests`
cover an uncompleted approach, a teleport, stale receipts and burden.
The two-session UDP fixture `two_players_wield_ground_coin_without_bag_transfer`
checks placement, private message order, pickup sound and observer
visibility. The coin is normally attuned and bonded. Only this fixture
clears those two flags in its isolated pack so a second player can
acquire it. The companion test `two_players_wield_ground_training_wand`
uses the unmodified starter wand.
