# Emote category and action matrix

ACE-World 0.9.295 has **33 populated categories**, 71,756 emote sets on 7,723
templates and 154,306 actions with 103 distinct numeric codes. Five of ACE's 38 non-invalid categories
have no rows. The [catalog audit](emote-behavior-audit.md) gives the
reproduction command. These are counts of authored rows, including repeated
and conditional branches. They do not indicate invocation frequency.

Reference ACE `47edade3`, `Source/ACE.Entity/Enum/EmoteCategory.cs` and
`EmoteType.cs`. ACE paths below are relative to
`Source/ACE.Server/WorldObjects`, with EM denoting
`Managers/EmoteManager.cs`. BetterACE paths beginning with `kernel/`,
`npc/` or `pve/` are in `bace-simulation/src`. The native interpreter
is in `bace-emotes/src`. Runtime paths begin at `bace-runtime/src`.

## Category entry points

“Routed” means a live source produces the trigger. “Branch” means a running
script can select the category by key. Neither status guarantees all actions
in the selected set can finish. “Partial” identifies a narrower path.
“In progress” describes inspected work awaiting integration.

| ID | Category | Sets | Status and evidence |
|---:|---|---:|---|
| 1 | Refuse | 2,794 | Routed by `npc/handin.rs` before Give, retaining the player's item |
| 2 | Vendor | 6,156 | Routed by `kernel/vendor_lazy/emotes.rs` and `native.rs`. ACE `Vendor.cs` 248–265, 284–357 and EM 1512–1554, 1763–1770. See [vendor interactions](#vendor-interactions). |
| 3 | Death | 1,303 | Partial. ACE `Creature_Death.cs` 123 and EM 1998–2008. Accepted combat deaths select the last attacker or active combat pet owner. BetterACE preserves existing busy work. Generator cleanup is a separate path. |
| 4 | Portal | 61 | Partial in `kernel/portals/traversal.rs`. Distinct from category 7 on the same portal. |
| 5 | HeartBeat | 14,233 | Routed in `npc/pulse.rs`, with motion, interval and idle checks. Includes 25 pet sets and 59 vendor sets. |
| 6 | Give | 10,259 | Routed by `npc/handin.rs` and `kernel/npc/handin.rs` on a matching gift |
| 7 | Use | 3,358 | Partial. NPC approach, door prompts, [item use](item-use-triggers.md), [gem signals](signal-gems.md), [Facility Hub gem](facility-hub-gem.md) and hidden hooks follow object-specific paths. |
| 8 | Activation | 187 | Partial. [Compound responses](compound-emotes.md) require admitted targets and supported response flags. |
| 9 | Generation | 754 | [Fresh generator world roots](emote-behavior-audit.md#idle-and-birth-triggers) include creatures and ground items. Static placements without generators, contained items and shop stock do not trigger Generation. Arena 2 broadcast checked in simulation. |
| 10 | PickUp | 50 | [Committed acquisition](interaction-emotes.md) covers private broadcasts, flag edits, seven Academy popups and the eight Color Puzzle choices. Direct ground wield runs Wield before PickUp. External container wield remains unsupported. |
| 11 | Drop | 5 | [Ground, storage and hooks](interaction-emotes.md) include the four Memory Game scripts. See [item speech](item-speech.md) for the test sword. ACE Player_Inventory.cs 1076 and 1447, EM 1953–1956. |
| 12 | QuestSuccess | 8,161 | Branch via `native_queries.rs` and quest updates in `npc/host.rs` |
| 13 | QuestFailure | 8,128 | Branch via the same query and update paths |
| 14 | Taunt | 156 | Routed for attacks admitted by the physical or spell owner. ACE `Monster_Combat.cs` 266 and EM 1978–1981. |
| 15 | WoundedTaunt | 89 | Routed by `pve/retaliation.rs` for survived positive damage, with health bounds |
| 16 | KillTaunt | 243 | Routed by `kernel/player_death/preparation.rs` on a new player death with a monster attacker. ACE `Player_Death.cs` 45 and EM 2013–2016. |
| 17 | NewEnemy | 121 | Routed on target change or wake by `pve/monster_emotes.rs` |
| 18 | Scream | 247 | Routed before NewEnemy on wake, including [appraisal](creature-assessment.md) |
| 19 | Homesick | 36 | Routed by the leash transition in `pve.rs` |
| 20 | ReceiveCritical | 150 | Routed after WoundedTaunt when the accepted damage carries a critical flag |
| 21 | ResistSpell | 253 | Partial. `magic/resist_notices.rs` and `kernel/npc/monster_emotes.rs` cover direct resist notices. Projectile coverage unverified. |
| 22 | TestSuccess | 4,530 | Branch via `native_queries.rs` and `kernel/npc/prompts.rs` |
| 23 | TestFailure | 3,759 | Branch via the same query and confirmation paths |
| 24 | HearChat | 27 | Routed from accepted local speech in `kernel/social/emotes.rs` |
| 25 | Wield | 95 | [Quest and message receipts](interaction-emotes.md), [ForceMotion](equipment-force-motion.md) and [equipment branches](item-speech.md). |
| 26 | UnWield | 56 | Same equipment receipts including removal and displaced equipment. |
| 27 | EventSuccess | 470 | Branch from InqEvent in `native_queries.rs` |
| 28 | EventFailure | 341 | Branch from the same event lookup |
| 29 | TestNoQuality | 8 | Branch if a missing property has a matching fallback |
| 30 | QuestNoFellow | 94 | Branch from fellowship quest query or update without membership |
| 31 | TestNoFellow | 0 | Interpreter fallback for InqFellowNum |
| 32 | GotoSet | 4,838 | Branch from action 67 in `native_actions.rs` |
| 33 | NumFellowsSuccess | 0 | InqFellowNum branch, no authored rows |
| 34 | NumFellowsFailure | 0 | InqFellowNum branch, no authored rows |
| 35 | NumCharacterTitlesSuccess | 0 | InqNumCharacterTitles branch, no authored rows |
| 36 | NumCharacterTitlesFailure | 0 | InqNumCharacterTitles branch, no authored rows |
| 37 | ReceiveLocalSignal | 706 | Routed for admitted recipients in `npc/signals.rs`. Non-NPC recipient coverage remains partial. |
| 38 | ReceiveTalkDirect | 88 | Routed from a directed tell in `kernel/social/emotes.rs` |

## Vendor interactions

Filtering category 2 by `vendor_type` yields 896 Open, 896 Close, 817 Sell,
936 Buy and 2,611 vendor HeartBeat sets. Open runs on accepted shop access.
Buy and Sell describe the player's action and require the committed trade
receipt. Close checks the most recent visitor's binding and cylinder distance
every 45 ticks (1.5 seconds). Disconnect and shop removal retire the check.
At most 64 checks run per tick, retaining later deadlines during a burst.

Each invocation draws a separate vendor HeartBeat, even if the first draw
misses. The scheduler admits both selected chains together, preserving their
individual delays. A busy source skips the pair to preserve its existing
customer and pending operations. Ordinary category 5 remains independent.

The 6,256 actions in these sets use existing interpreter paths for Tell
(3,496), Motion (2,646), InqIntStat (73), InqQuest (15), TurnToTarget (11),
StampQuest (8), Act (3), DirectBroadcast (2) and PopUp (2). Animation assets,
query data and durable quest completion still gate the corresponding actions.

`bace-emotes/tests/vendor.rs` covers subtype selection, timing, misses and
capacity. `kernel/vendor_lazy/emotes/tests.rs` covers the last visitor, Close,
cleanup and delayed stock receipts. Authenticated UDP tests in
`game_runtime/vendors/tests/commerce.rs` exercise Pyreal and alternate-currency
shops. The latter uses private Tell and DirectBroadcast rows to check Open,
Buy, Sell, denied purchase, reopening and vendor HeartBeat. Retail animation,
rotation back to home and every authored quest branch remain unverified.

## Action execution

Each observed ID appears once below. `native_actions.rs` and
`native_queries.rs` decode the rows. A named operation still needs a live
owner. See `npc/host.rs`, `game_runtime/npc/effects.rs` and the specific
owners below. Counts include actions inside categories whose entry points
are missing.

| Codes | Rows | Route or remaining gap |
|---|---:|---|
| 0 | 1 | Invalid, an explicit no-op in `source_noop` |
| 1, 8, 10, 13, 16–18, 25, 26, 64, 65, 68 | 46,137 | `kernel/npc/audience.rs` and `game_runtime/npc/notifications.rs` route speech, broadcasts, log, popup and group text |
| 7, 9 | 197 | Script and sound through the notification owner |
| 4–6, 11, 12, 52, 57, 87 | 37,390 | `kernel/npc/movement.rs` and `motion.rs`. Requires prepared movement and animation data. |
| 14, 19 | 2,052 | Normal and instant casts via `kernel/npc/casting.rs` |
| 15, 72, 116, 117 | 936 | Activation, Generate, OpenMe and CloseMe via `kernel/npc/generators.rs` and `doors.rs`. Depends on links and object type. |
| 23, 24, 88 | 3,311 | Start/stop event and local signal via `npc/host.rs` and `npc/signals.rs` |
| 3, 74 | 16,512 | Give and TakeItems through `kernel/npc/inventory.rs` and the player inventory receipt |
| 56 | 53 | CreateTreasure via bace-loot and the inventory receipt. ACE EM 248 onward. Approved-pack generation and UDP delivery tested. |
| 2, 49, 62, 112, 113 | 4,006 | XP and luminance through `npc/host.rs` and `npc/queued_experience.rs`. XP sharing depends on the reward kind. |
| 27–29, 34, 47, 48, 50, 110, 9001 | 7,017 | Spell, skill, title, credit, Vitae and enlightenment services in `kernel/npc/`. See [skill award limits](npc-skill-awards.md). |
| 20–22, 30–33, 70, 79–86, 102, 103, 106, 107 | 23,527 | Target and source quest checks, mutations, solve counts and bits |
| 58, 60, 61, 66 | 267 | Fellowship quest checks, updates, stamps and locks |
| 35–46, 51, 76, 89, 114 | 4,252 | Property, event, inventory and pack queries through `native_queries.rs` |
| 53–55, 69, 115 | 230 | Property changes. Direct character title/count edits are blocked by `npc/host.rs`. |
| 63, 99 | 263 | Sanctuary and targeted teleport through the character and portal owners |
| 67, 75 | 7,475 | Keyed Goto and confirmation responses |
| 73 | 13 | [Passive pet owner spells](passive-pet-spells.md). All 12 trade golem devices plus Mouf. Active ownership comes from the pet record. Mouf requires the owner in range. |
| 77, 78 | 645 | DeleteSelf and KillSelf via `kernel/npc/deletion.rs` and `death.rs`. Killing a script source does not establish category 3 delivery. |
| 101 | 4 | [StartBarber](barber-services.md). Private authenticated window and one-shot FinishBarber after the MMD receipt. EM 1281–1285. |
| 119 | 18 | AddContract through `npc/host.rs` and the player's tracker receipt |

The focused tests `awareness_cue_cannot_follow_a_reused_target_alias`,
`survived_damage_uses_health_bounds_before_critical_fallback` and
`direct_spell_emote_requires_a_real_resist_and_the_original_caster_body`
exercise monster cue boundaries. The `native_npc` integration tests cover
receipt replay and output pressure. No claim of exhaustive script execution
or retail-client playback follows from the catalog counts.

## Death and attack cue safety

Ordinary attack cues require two live bodies. Death requires a dead source
and can run without an attacker. KillTaunt requires a live monster and the
defeated player's original body. An alias alone cannot establish either role.
The simulation tests in `kernel/npc/monster_emotes/tests.rs` cover range,
dead actors, lost attackers, stale source incarnations and replaced targets.
These tests exercise trigger selection. Delayed branches can still depend
on retained actor state and successful service receipts.
