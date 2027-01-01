# bace-interactions

Doors, locks, switches, portals, lifestones and books.

Status: foundation; complete interaction gameplay is not implemented.

Implementation belongs in named modules. Crate roots remain declaration-only.

`DoorAuthority` now implements GDLE-led door control from
`353cbab52ef7da2b7063bc3e3f008461d8531693`: nonautonomous opening/closing motion,
server/action counters, action-busy admission, captured initial lock state,
authoritative-use admission and collision-triggered NPC opening. Commanded state,
interpreted motion and collision solidity are separate. The asset-provided
ethereal hook tests authoritative occupancy; an occupied closing door stays
ethereal and retries on each physics update. Inputs must come from the simulation
owner, never client-reported contact or pose.

Sources: GDLE `Source/Door.cpp`, `Source/Monster.cpp` (`DoCollision`),
`Source/PhatSDK/PhysicsObj.cpp` (`set_ethereal`, `UpdateObjectInternal`) and
`Source/PhatSDK/AnimHooks.cpp` (`EtherealHook::Execute`). AGPL-3.0-only, GDLE
contributors. `oracle/gdle_door.py` verifies the pinned checkout and compiles
verbatim `set_ethereal` against synthetic collision/cell adapters;
`tests/fixtures/gdle-solidity.csv` covers all 16 loaded-cell overlap/ethereality
combinations. These are state transitions, not packet or full door-geometry
qualification. Generation-fenced stale hooks, fail-closed missing geometry and
restoration of initially open content are explicit BetterACE hardening beyond
the GDLE implementation's initially-closed assumption. Divergences #17/#28 require
physical integration validation; no new packet structure is inferred here.

`bace-simulation/tests/doors.rs` now connects authenticated Use requests and
prepared animation hooks to synthetic dynamic colliders on the same world owner.
Real swept NPC contacts can trigger unlocked opening; client-reported contact
cannot. Three integration scenarios cover occupancy holds, real collider movement
blocking and full-outbox request/sequence retention. Source packet output and
world DAT admission remain separate qualification boundaries. Do not project
`is_closed()` directly into solidity or bypass unavailable geometry.

`SwitchAuthority` implements the action and reset gates from pinned GDLE
`Source/Switch.cpp::Activate` and `PlaySwitchMotion`. The simulation provides
the accepted tick, authored reset interval and prepared motion length. An
activation without an authored motion only advances the reset deadline. Typed
state stays with the world owner, which applies the linked activation in source
order.

World policy, recall/binding and player-death scalar rules derive from the pinned
ACE WorldManager/Landblock/Player source. `oracle/ace_world_policy` compiles unchanged
source extracts and freezes exact zone lists, vitae floors, item-loss counts, PK
classification and recall movement boundaries. `world_policy` consumes those
fixtures rather than duplicating the Rust calculation. Death possession selection
has its own compiled-source oracle and bounded immutable output; simulation owns
random identity, reservations, delayed presentation and exact durable adoption.

Ordinary and summoned portal access uses the authored restriction mask, level
bounds, PK timer, Vitae, account age and subscription, Advocate flag and current
quest-stamp eligibility supplied by simulation. Pinned ACE
`Portal.CheckUseRequirements` defines the restriction order and gate behavior.
`Portal_Properties.PortalRestrictions` supplies the unrestricted default for
an absent mask. A deliberately authored zero still means protected. Simulation
supplies the live quest and 3.5-second post-materialization gates.

## PKLite and PK altar use

The policy in `bindings` follows ACEmulator/ACE
`47edade3bd3f6044b676d4eb877c4965c7eda62b` in
`Source/ACE.Server/WorldObjects/Player.cs` (HandleActionEnterPkLite),
`PKModifier.cs` and `Player_Death.cs` (HandlePKDeathBroadcast).
Only a permanent NPK may enter PKLite. The server binds action 0x028F to the
authenticated player and waits for the completed avatar motion. An altar uses
its own authored motion and rechecks eligibility and reach on completion.
The NPK switch compares its authored interval with the time of the last PK
kill, saved as Float 46. Combat activity and PK respite use separate timers.

BetterACE rejects unexpected PKLite payload bytes and refuses a transition
into an occupied same-cell player collision shape. It never uses the optional
unchecked ACE position bump. Qualified paths include
`bace-simulation/tests/recall_destinations/pk.rs`, the simulation staff PK
death tests and `bace-runtime/src/game_runtime/recalls/bindings/tests/pk.rs`.
The two UDP cases require approved local DATs and the accepted world pack.

## Keys and locked objects

`plan_key_unlock` uses an accepted type-22 key and a live Door or Chest lock.
The input keeps the current Structure and Value separate from the cached
template because each successful use subtracts the original integer
Value / MaxStructure. Missing Structure and UnlimitedUse keys remain
unchanged. A last charge consumes one item. Invalid counters and a zero
template divisor reject without destroying an item. Open, already unlocked,
incompatible and non-lock targets do not spend uses. A successful plan clears
Locked only. Opening the door or accessing chest contents is a separate use.

The policy follows ACEmulator/ACE at
`47edade3bd3f6044b676d4eb877c4965c7eda62b`, in
`Source/ACE.Server/WorldObjects/Key.cs`, `Lock.cs`, `Door.cs`, `Chest.cs` and
`WorldObject.cs`. The stock LockCode and KeyCode values are ASCII. The
Sonic Screwdriver's special literal is case sensitive. BetterACE explicitly
allows the rare Shimmering Skeleton Key's OpensAnyLock flag on doors and
chests without a code, where ACE rejects absent codes before checking the
flag. The ordinary Skeleton Key still requires DecrepitTowerKey. Grand and
Exquisite Casino keyrings are keys with 25 uses. Type-44 crafting tools with
keyring names are outside this policy.

`python3 oracle/keys.py --source /path/to/ACE` compiles the pinned C#
LockHelper, ConsumeUnlocker and StructureUnitValue methods against synthetic
property and network adapters. The resulting cases in
`tests/fixtures/ace_keys.txt` are exercised by `tests/keys.rs`, including the
intentional missing-code difference. The runtime's approved-pack test
`accepted_key_codes_match_door_chest_and_casino_templates` checks actual
templates and same-code matches. The simulation owns range, inventory and
the lock reservation through the durable player and item receipt. Door and
chest lock changes remain transient. These checks do not qualify retail
client playback or chest inventory access.
