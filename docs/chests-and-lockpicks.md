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
without the rest of its state. Quest-gated opens and unlocks remain unsupported.
This path does not provide automatic walk-to-use or a general solution for
dynamic chest spawns.

A type 23 lockpick uses trained or specialized Lockpick, the owned tool's
integer and floating modifiers and the visible target's authored resistance.
Missing resistance or a value of 9999 or above rejects the use without spending
a charge. A failed contest spends one charge. Only a successful contest earns
skill-use credit and unlocks the target. The lock and charge are held until
the same inventory receipt completes. Unlocking leaves the object closed.
Enchanted target resistance is outside this scope.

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

These fixtures do not constitute retail-client playback.
