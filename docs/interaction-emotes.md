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
category. These are independent single-response cases. Compound flags,
spell traps, unloaded targets, archived sources, and creating new world
placements from otherwise unadmitted link rows remain unsupported.
Door motion hooks still control solidity.

## Door and inventory text

Successful door activations project the immediate, unconditional Use
LocalBroadcast to observers. Resets, contact motion, scripted state and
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
response without Emote. They are not ordinary Use broadcasts. Delayed item
scripts, text substitutions and combined pickup and wield triggers in one
operation remain unsupported here. See `house-finder-and-activation.md` for hidden hooks.

## Ground drops

ACE `Player_Inventory.cs` invokes `OnDrop` after a successful
`TryDropItem` (line 1447). BetterACE recognizes the four unconditional
category 11 StampQuest sets on the Memory Game axe, mace, spear and sword
(29613, 29616, 29619 and 29620). The cold worker binds the single action
to the carried item. Simulation rechecks identity after approach and
prepares the quest change using the existing quest definition and clock.
Ground placement and the player save commit together. Only a matching
inventory receipt adopts both changes. Failure, rejection, a repeated
receipt, moving into a bag and dropping a split stack do not grant credit.

The separate transfer to external storage in ACE at line 1076 remains
unsupported for Drop emotes. Pickup quest erasure, delayed actions,
conditional sets and the test sword's combined Say and Goto (6385) also
remain unsupported. No approved DAT contract monitors these four flags.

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
  for the four source rows and a private starter-slot UDP drop with
  SQLite verification.

These tests do not establish live retail-client playback or coverage of
all world placements.
