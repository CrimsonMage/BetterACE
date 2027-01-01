# bace-ai

Awareness, behavior, navigation intent and combat pets.

Status: foundation; complete subsystem behavior is not implemented.

Implementation belongs in named modules. Crate roots remain declaration-only.

The bounded `Awareness` query implements the eligibility filters in pinned `Monster_Awareness.GetAttackTargets`: authoritative distance, separate chase/visual ranges, attackability, teleport state, faction/retaliation, locked targets and monster-only tolerance. Inputs are read projections, never client-selected accepted state. Output capacity is checked before publication. The simulation owns target choice, retaliation and movement requests.

Source: ACEmulator/ACE `47edade3bd3f6044b676d4eb877c4965c7eda62b`, `Source/ACE.Server/WorldObjects/Monster_Awareness.cs`, AGPL-3.0-only, ACE contributors. Tests cover authority boundaries; no full AI parity claim.

Monster authority now also follows pinned GDLE `MonsterAI.cpp`/`MonsterAI.h`:
home is established from authoritative grounded physics, chase/home bounds gate
pursuit, home return uses legal motion, and timeout recovery requests an explicit
validated server teleport. `MonsterLeash` preserves the default 100 m chase,
150 m home range, 5 m arrival threshold and 30-second return timeout (900 ticks
at the required 30 Hz). Simulation uses GDLE's next-attack delay of 2 seconds plus
selected power. Full navigation, monster-only combat, immunity and motion selection remain open.

The simulation follows GDLE 353cbab5 `Source/MonsterAI.cpp` and
`PhatSDK/GameEnums.h` for target choice. Exact tactic values 0x10, 0x20
and 0x40 prefer the lowest level, highest level and closest eligible actor.
Other values use damage contributions with a keyed random fallback.
Current targets must still qualify. ACE 47edade3 `Creature_Combat.SameFaction`
supplies the faction intersection. Active combat pets can provoke and be
targeted. Visibility across cells requires a shared frame and a visibility
link. Attacks retain their existing geometry checks. The simulation
`pve::retaliation::tests` fixtures exercise tactics, loss of eligibility,
pet damage, random draws and the single previous-target Homesick cue
from ACE `Monster_Navigation.cs` and `EmoteManager.OnHomeSick`.

## Native monster spell selection

Pinned GDLE `353cbab52ef7da2b7063bc3e3f008461d8531693` supplies the combat
baseline in `Source/PhatSDK/Qualities.cpp`, `Source/MonsterAI.cpp` and
`Source/SpellcastingManager.cpp`. The native book stores likelihood plus two.
Each eligible entry gets an independent inclusive roll in the accepted book
order. The first match starts Float80's delay even when CreatureBeginCast
rejects the request. Refreshing equipment preserves the running cooldown.
`tests/pets_magic.rs` checks the source vectors and storage boundaries.

The shared static and generated NPC loader resolves spell rows, projectile
shapes and the current style's CastSpell motion before admission. Autonomous
casts use that motion and Bool6's base mana policy. Player formula and
component ownership stay separate. Native admission supports up to 64 combined
spell and proc dependencies and requires verified motion links. Authoritative
book order within BetterACE is preserved. Iteration order across different
upstream container implementations and retail-client visuals are unverified.

The ACE-World v0.9.295 audit in `bace-runtime/tests/monster_magic.rs`
prepares 1,136 of 1,140 eligible creature spell IDs. Avalanche (1836),
Dark Vortex (3931) and Flame Chain (4096) declare contradictory projectile
counts and dimensions. Incantation of Nether Streak (5370) declares a
projectile enchantment without its duration or stat payload. The cold loader
retains these unsupported entries and reasons without granting another spell
their probability. Missing mandatory pack rows or required equipment procs
still reject admission.
