# Creature assessment

The IdentifyObject action uses the pinned ACE `47edade3` implementation in
`Source/ACE.Server/WorldObjects/Player.cs`, lines 254–362. The reference for
health, attribute order and the success flag is
`Source/ACE.Server/Network/Structure/CreatureProfile.cs`. See also
`Network/Structure/AppraiseInfo.cs` and `Network/Enum/AttributeMask.cs`.
GDLE `353cbab5` adds attribute and distance adjustments in
`Source/WeenieObject.cpp`, `TryIdentify`. BetterACE uses the ACE skill contest.

A known player requires current Assess Person (19) and a known monster uses
Assess Creature (27). Difficulty is current Deception (20). The server reads
the target's AttemptToDeceiveOtherPlayers option and applies the ACE
self, cloak, resistance, and pet overrides. The optional non-retail
`assess_creature_mod` remains off. An explicit zero clears the selected
appraisal target without a packet. The simulation reuses a successful
creature result and suppresses rerolling failures for five seconds. The
cache checks physical body identity so a recycled 32-bit identifier cannot
inherit another creature's roll.

The simulation verifies the examiner binding and sequence, target scope,
and any target player binding. It queues the assessment in the bounded
Identify output lane shared with live weapon, shield and mana reads.
Runtime checks visibility and session identities again before output. The
public creature projection includes health on both results, plus attributes,
stamina, mana and attribute highlights on success when a live character or
NPC combat profile supplies those values. A failed player assessment sends a
squelch-aware Appraisal notice. An idle creature with the Appraise
tolerance bit acquires the examiner and queues Scream (18) before NewEnemy
(17), including on failure.

## Player assessment properties and colors

ACE `Network/Structure/AppraiseInfo.cs` lines 68–73 and 360–398 apply
character display options on both successful and failed inspections.
BetterACE reads the subject’s accepted options at assessment time,
including on self inspection. A peer receives the current level, the
displayed title and only the enabled fields below. The server omits a
field when its source is absent. The property keys and bits come from
`Source/ACE.Entity/Enum/CharacterOption.cs`, `CharacterOptions2.cs`
and `Properties/PropertyInt.cs` and `PropertyString.cs` at the pin.

| Display bit | Property | Source |
|---|---|---|
| 0x02 | DateOfBirth, String 43 | Saved character |
| 0x04 | ChessRank, Int 181 | Saved character |
| 0x08 | FakeFishingSkill, Int 192 | Saved character |
| 0x10 | NumDeaths, Int 43 | Death state |
| 0x20 | Age, Int 125 | Player time in seconds |
| 0x2000 | NumCharacterTitles, Int 262 | Title book |

ACE `WorldObjects/Entity/CreatureVital.cs` lines 125–193 compares
`GetMaxValue(true)` with `GetMaxValue(false)`. On successful player
assessments BetterACE compares accepted maxima to a second projection
without attribute and vital enchantments. Both include equipped health,
Enlightenment, Vitae, rounding and minimums. Depleted pools do not change
the colors. Health, Stamina and Mana use bits 0x40, 0x80 and 0x100.
Higher values are green and lower values are red. The two UInt16 masks
are omitted when all nine comparisons are equal. The unenchanted
attribute comparison also respects the minimum of one for zero-valued
NPC attributes in `WorldObjects/Entity/CreatureAttribute.cs` lines 135–170.

For combat NPCs admission and loadout preparation retain the three portal
DAT formulas from 0x0E000003. A successful assessment computes two maxima
for each vital following ACE `Entity/AttributeFormula.cs` lines 31–70 and
`CreatureVital.GetMaxValue`. Both add authored starting values and ranks.
The plain projection uses base attributes. The active projection uses
current attributes and applies the top-layer vital multipliers followed by
additive effects from `WorldObjects/Managers/EnchantmentManager.cs` lines
708–733. Both round and apply the ACE minimum. NPCs receive no player
gear health, Enlightenment or Vitae adjustment. These projections only
determine the colors. Spawn caps and the current and maximum numbers sent
to the client still come from authoritative combat state.

Static source-only NPCs retain authored properties. Separate friendly
alerts, complete armor and ratings, allegiance and fellowship fields
remain open. Item-only appraisals
retain the separate owned-item path. Stock-client display is unverified.

## Verification

* `bace-simulation/src/pve/appraisal.rs` checks pinned roll vectors, cache
  timing, Tolerance and one ordered wake. The vectors come from
  `oracle/appraisal_roll.py`.
* `bace-simulation/src/kernel/item_mana_query/assessment/tests.rs` exercises
  live skill selection, current vitals, option and squelch behavior, owner
  rejection, stale sequence rejection, recycled bodies, individual privacy
  bits and the ACE comparison with Vitae, Enlightenment, Endurance,
  debuffed Stamina and enhanced Mana. The NPC vector checks the same
  mask bits with depleted authored pools, indirect Health, direct Stamina
  and multiplicative plus additive Mana. Invalid formulas and overflows
  reject the projection.
* `bace-runtime/tests/monster_magic.rs` checks the pinned portal formulas
  at creature admission and again after loadout preparation.
* `bace-runtime/src/game_runtime/appraisal/creatures.rs` tests self and peer
  filtering and the ACE `CreatureProfile.Write` bytes for masks 0x1C2 and
  0x142, including the high byte of Mana.
* `bace-runtime/src/game_runtime/tests/entered/appraisal.rs` checks the
  0xC9 response, creature flag, adjacent item handling and wielding over UDP.
