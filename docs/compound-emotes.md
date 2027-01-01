# Compound activation responses

BetterACE uses the flags in ACE `47edade3`,
`Source/ACE.Entity/Enum/ActivationResponse.cs`. The order comes from
`Source/ACE.Server/WorldObjects/WorldObject_Use.cs` lines 71–140.
`Managers/EmoteManager.cs` lines 81–94 supply the explicit and generator
link activators. Lines 1559–1591 and 1916–1931 explain how a selected
Activation chain makes a second Use chain busy. A failed draw on
Activation can still select Use with the next draw. The server retains
the authored action delays.

A direct world Use still requires the admitted source and accepted range.
An explicit NPC link must stay in the source landblock. A generated
member without an explicit link must belong to the current generator.
Its activation uses the child as the target, so no player receives Talk.
New direct responses honor the Remote flag in Int16, preventing manual
activation of collision-only plates. Inactive sources cannot start effects.
A positive Float11 interval limits subsequent nondefault activations for
that source's lifetime, following `Switch.OnActivate`.

Before scheduling a script, the owner checks room for private String17
and prepares the generator transition against its existing capacity and
request fences. That transition is adopted before the first script row
can execute. The normal generator service still has to prepare and admit
each actual spawn. Talk goes through the existing Direct system chat
route. GDLE `353cbab5`, `Source/WeenieObject.cpp` lines 5603–5644, also
checks Generate and Talk as independent bits.

The 0.9.295 catalog includes a Generate, Use and Talk combination on
the Shadowy Statue of the Hopeslayer (34572), a Talk and Use combination
on the locked-door prop (34775), and Generate with Talk but no String17
on plate 70090. `npc_sources::tests` checks those records and altar 11556
when `BACE_WORLD_MANIFEST` is available. The simulation fixtures under
`kernel/npc/admission/tests/compound.rs` cover selection, retries,
generation, private delivery, inactive response paths and reset timing.

This does not supply player collision triggers for pressure plates, grant
access to unloaded placements, or implement Animate and CastSpell traps.
An unsupported flag or unavailable requirement owner prevents partial
activation. These tests exercise the simulation and approved templates.
Full retail playback, switch motion timing and restart persistence of
temporary reset timers remain unverified.
