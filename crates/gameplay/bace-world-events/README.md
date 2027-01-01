# bace-world-events

Scheduled and content-controlled world events.

Status: foundation; complete subsystem compatibility is not claimed.

Implementation belongs in named modules. Crate roots remain declaration-only.

`Events` now implements bounded explicit-time state transitions from pinned
`ACE.Server/Managers/EventManager.cs`: Enabled/Disabled/Off/On, strict start/end
time comparisons, case-insensitive names with `@` suffix removal, and the special
read-only `EventIsPKWorld` query. Native NPC StartEvent/StopEvent/InqEvent call
this owner. Generator availability and enablement consult the catalog even for
the special PK-world query, whose started value comes from the server policy.

At startup BetterACE reads the accepted pack's event rows (namespace 18)
within a bounded scan. NPC actions and generator status checks use the same
simulation-owned state. Events start from the accepted definitions after
restart. Runtime overrides are transient. Live replacement of the event catalog
in an already running simulation is unsupported.

Compatibility sources at ACEmulator/ACE
`47edade3bd3f6044b676d4eb877c4965c7eda62b` include
`Source/ACE.Entity/Enum/GameEventState.cs`,
`Source/ACE.Server/Managers/EventManager.cs` and
`Source/ACE.Server/WorldObjects/WorldObject_Generators.cs`.
`bace-runtime/src/region_activation/startup/events.rs` exercises an actual pack
reopen, all six GeneratorTimeType values, strict start/end checks, staged
activation, catalog identity validation and delayed spawn delivery. Timed
destruction waits for an already issued spawn receipt so host work remains
correlated. Missing event definitions preserve ACE's unchanged generator
status. The approved full-pack check requires `BACE_WORLD_MANIFEST`.
