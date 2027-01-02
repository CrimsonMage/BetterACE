# Ordinary chests and lockpicks

The server owns the view of each placed chest. It checks the character,
account, session, action sequence, distance, line of sight, current lock and
active viewer. The unlocker has a ten-second priority window before the first
open. A close during withdrawal revokes the view immediately and waits for
the existing inventory receipt. Close, disconnect, loss of range and timed
reset invalidate the previous generation. The reset relocks an originally
locked chest and asks its generator to regenerate. An interval below 15 seconds
uses 120 seconds. Regenerate-on-close schedules an earlier reset.

A placed chest has a static container and no independent inventory item.
An intact generated object can cross the first-save boundary into the
viewer's pack. Deposits and partial transfers against this transient root
are denied to avoid orphaning durable items or making part of a stack durable
without the rest of its state. Automatic walk-to-use and dynamic chest
spawns remain outside this path.

A type 23 lockpick uses trained or specialized Lockpick, the owned tool's
integer and floating modifiers and the visible target's authored resistance.
Missing resistance or a value of 9999 or above rejects the use without spending
a charge. A failed contest spends one charge. Only a successful contest earns
skill-use credit and unlocks the target. The lock and charge are held until
the same inventory receipt completes. Unlocking leaves the object closed.
Enchanted target resistance is outside this scope.

## Quest timers on placed chests

Unlocking a chest and opening it are separate actions. The lock and unlocker
priority checks precede the player's quest timer check. A successful open
starts the timer on the first solve and advances it on each eligible repeat.
Closing the panel or looting an item does not advance it. Two different
chests with the same quest name share a timer for each player.

The reference is ACE `47edade3` under `Source/ACE.Server` in
`WorldObjects/Chest.cs` lines 96–166, `WorldObjects/Managers/EmoteManager.cs`
lines 2021–2042 and `Managers/QuestManager.cs` lines 172–215, 266–291,
484–500 and 558–578. `PropertyString.Quest` is 33. Property 37
(`QuestRestriction`) has separate checks for portals and item pickups.
Neither `Chest.Unlock` nor `Chest.CheckUseRequirements` uses it as a
prerequisite for opening a chest.

The Patches v0.9.295 source has 146 chest templates with a quest name.
143 use a 20-hour interval and three use six days. None has a maximum
solve count or a QuestSuccess or QuestFailure emote. BetterACE refuses
the open if a required definition or registry is unavailable or a custom
chest needs one of those emote branches. This avoids opening a chest
without completing the authored quest work.

The simulation uses its explicit server epoch and tick to evaluate the
existing quest registry. The first successful open adds an entry to an
empty registry. The player revision advances and runtime marks the player
dirty. Only the names touched by chest opens are tracked for this session,
bounded by the 4,096-entry registry limit. Each snapshot reads current
values from the quest owner so later scripted updates or erasures take
precedence. The final detach snapshot retains the timer before the registry
is released. Player admission restores the same saved rows on re-entry.

Opening the view alone uses the ordinary save cadence and can be lost if
the server crashes before a save. The inventory operation that makes loot
durable includes the captured timer in its player baseline. A pending
routine write blocks a conflicting inventory save. An earlier snapshot
cannot clear a newer dirty notice, and a stale player revision fails
`freeze_progression`. Closing a chest or rejecting a withdrawal leaves
the timer for that successful open in force.

## Evidence

The source pin is official ACE `47edade3bd3f6044b676d4eb877c4965c7eda62b`.
Relevant methods under `Source/ACE.Server/WorldObjects` include
`Chest.CheckUseRequirements`, `Chest.Open`, `Chest.Close`, `Chest.Reset`,
`Container.SendInventory`, `LockHelper.Unlock` and
`UnlockerHelper.GetEffectiveLockpickSkill`, `UseUnlocker` and
`ConsumeUnlocker` in `Lock.cs`. The default priority window comes from
`Managers/PropertyManager.cs`. The GDLEnhanced comparison at `353cbab5`
uses `Source/Chest.cpp`, `Source/Container.cpp` and `Source/Lockpick.cpp`.

- `bace-simulation` tests in `kernel/region_items/tests.rs` cover admission,
  lock reservation, exclusion, the 300-tick boundary, withdrawal, stale views,
  deferred close and relock.
- `kernel/healing_kits/keys/tests.rs` checks rounding, training, resistance,
  failure, rollback, final-charge removal and exact skill-use credit.
- `bace-runtime` tests under `game_runtime/doors` check the private close
  payload and the distinction between a use and a stop-viewing notification.
  The opt-in `skeleton_key_privilege_is_the_authored_flag_not_the_name` test
  reads keys and lockpicks from the approved pack.
- `kernel/region_items/tests/chest_quests.rs` checks lock priority, two
  players, the exact cooldown boundary, maximum solves, missing definitions,
  stale detach revisions, the final snapshot and later scripted changes.
- Runtime `player_saves/chest_quests.rs` checks first and repeat save rows,
  preserving unrelated stamps and the original spelling of existing names.
  `game_runtime/doors/tests.rs` checks issuer-only Broadcast text, the
  zero-item inventory error (0x043E or 0x043F) and one UseDone. The time
  format follows ACE `Source/ACE.Common/Extensions/TimeSpanExtensions.cs`.
  Its opt-in catalog test checks the timer distribution and shared quest
  on templates 80365 and 80397 using `BACE_WORLD_MANIFEST`.

A full chest open, loot, logout and relog over UDP and retail-client
playback remain unverified.

## Authored slot limits

Pinned ACE `WorldObject_Properties.cs` exposes ItemCapacity and ContainerCapacity
as nullable bytes. `Chest.cs` supplies defaults only for missing values.
Holtburg's gambler chest (WCID 9460) has -1 in both fields, meaning 255 slots
each. BetterACE applies this to placed and generated chests. The pack test
`holtburg_gambler_chest_has_the_authored_byte_capacities` checks the actual
template. The nearby chess replay also checks that the region drains on logout.
