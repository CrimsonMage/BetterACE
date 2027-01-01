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
NPC combat profile supplies those values. Peer titles retain the existing
number-of-titles privacy option. A failed player assessment sends a
squelch-aware Appraisal notice. An idle creature with the Appraise
tolerance bit acquires the examiner and queues Scream (18) before NewEnemy
(17), including on failure.

Static source-only NPCs retain authored properties. Separate friendly
alerts, complete armor/ratings, all player social fields and vital highlight
colors are outside this change. Item-only appraisals retain the separate
owned-item path. This is not a stock-client qualification.

## Verification

* `bace-simulation/src/pve/appraisal.rs` checks pinned roll vectors, cache
  timing, Tolerance and one ordered wake. The vectors come from
  `oracle/appraisal_roll.py`.
* `bace-simulation/src/kernel/item_mana_query/assessment/tests.rs` exercises
  live skill selection, current vitals, option and squelch behavior, owner
  rejection, stale sequence rejection and recycled bodies.
* `bace-runtime/src/game_runtime/tests/entered/appraisal.rs` checks the
  0xC9 response, creature flag, adjacent item handling and wielding over UDP.
