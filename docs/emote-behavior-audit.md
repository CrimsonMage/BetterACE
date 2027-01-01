# NPC emote behavior audit

ACE-World 0.9.295 contains 7,723 templates with 71,756 emote sets, 154,306
actions and 103 distinct action codes. Run the following with
`BACE_WORLD_MANIFEST` pointing at the approved generation to print all category
and action counts and test program admission.

```sh
cargo test -p bace-runtime --test emote_catalog -- --ignored --nocapture
```

The first run rejected WCIDs 31290, 48821 and 48822. ACE
`EmoteManager.GetEmoteSet` at lines 1547–1553 sorts qualifying thresholds.
The three templates use 100, 8 and 16. BetterACE preserves their order even
when thresholds exceed one. Negative and nonfinite values still fail admission.

Admission checks the native table limits and row structure. To verify gameplay,
trace each trigger to the simulation, confirm the state change or response,
then test delivery and persistence where applicable. Counts below describe the
authored surface. They do not measure how often the affected scripts run.

## Findings

| Authored path | Observations and evidence |
|---|---|
| 27 HearChat and 88 ReceiveTalkDirect sets | Connected to accepted speech and direct tells. The simulation test `accepted_speech_and_direct_tell_select_only_the_matching_npc_set` exercises case, matching and selection. The speaker must be in local range for HearChat. |
| 453 InqYesNo actions | Previously reached a missing service. One live question per player, an authenticated token, a 30-second deadline and a check on the original NPC incarnation now guard the test branch. Duplicate prompts take TestFailure. Timeout closes the prompt and reports expiry. Late answers are rejected. |
| 174 InqFellowQuest, 1 UpdateFellowQuest, 65 StampFellowQuest and 27 LockFellow | See [the simulation report](../crates/simulation/bace-simulation/README.md#npc-audiences-and-fellowship-actions) and the lock packet tests. |
| Act, World, Admin, FellowTell, FellowBroadcast | The simulation audience and runtime channel tests cover the five routes. Live playback remains open. |
| 631 AwardSkillXP, 179 AwardSkillPoints, 57 AwardLevelProportionalSkillXP, 16 InflictVitaePenalty | [NPC skill awards](npc-skill-awards.md) now test clipped XP, skill transitions and receipts. Vitae tests cover penalty, removal, rejected and stale receipts and spell 666 in the saved registry. |
| 280 Activate and 187 Activation sets | [Admitted links](interaction-emotes.md) and [compound flags](compound-emotes.md) cover Generate, Talk, Use and Emote with cooldowns. Unadmitted targets and spell traps remain open. |
| 53 CreateTreasure | [Loot tests](../crates/gameplay/bace-loot/README.md) cover all authored terms and three receipt-backed grants over UDP with SQLite. |
| 4 barber starts | [Paid barber service](barber-services.md) tested from prompt through one-shot finish and saved appearance in private UDP. |
| 61 Portal sets | [Portal emotes](portal-emotes.md) tested over UDP for denial, successful Use and the post-teleport trigger. |
| 36 Homesick sets | Simulation checks a single cue targeting the former enemy at the home leash. |
| 14,233 HeartBeat, 754 Generation sets | Simulation checks idle intervals, motion state and fresh creature and world item births. [Ordinary static placements have no Generation trigger](#idle-and-birth-triggers). |
| 50 PickUp, 5 Drop, 95 Wield, 56 UnWield | [Inventory receipts](interaction-emotes.md) cover ground, storage, hooks, delayed Academy popups, Color Puzzle, equipment quests and [equipment motion](equipment-force-motion.md). [Item speech](item-speech.md) has separate eligibility checks. |
| 5 door Use sets | Successful activation gates local text. Front-side door and chest Talk goes privately to the user. Reset and contact motion do not replay the text. |

The [category and action matrix](emote-category-matrix.md) maps each route to its owner. The catalog test does
not establish every branch, delayed action, checkpoint or retail interaction.

## References and regression boundaries

- ACE 47edade3 `WorldObjects/Player.cs` OnTalk, `Network/GameAction/Actions/GameActionTalkDirect.cs`
  and `WorldObjects/Managers/EmoteManager.cs` define the category and text filters.
- ACE `WorldObjects/Managers/ConfirmationManager.cs`, `Entity/Confirmation.cs`
  and `ACE.Entity/Enum/ConfirmationType.cs` define the prompt lifecycle.
  BetterACE expires the server token even if the client never responds to
  ConfirmationDone. Expiry cannot authorize a quest branch. The simulation test
  `npc_question_is_bound_to_one_player_and_restarts_the_keyed_branch_once`
  covers both replies, wrong player, wrong token, replay and expiry.
- The session and replication `social_actions` suites check type 7 routing,
  request and dismissal bytes, event sequence and replacement sessions.
  A disconnected player loses the prompt. No prompt is persisted as a reward.

## Idle and birth triggers

ACE 47edade3 `WorldObject_Tick.InitializeHeartbeats`, `WorldObject.GetCurrentMotionState`
and `EmoteManager.HeartBeat` provide the five-second default, positive interval,
stance and substate filters. The existing source pass uses 30 Hz simulation time
and spreads the initial checks over five seconds by actor ID. Inactive regions,
dead actors, players, awake creatures, returning creatures and unfinished work
cannot start idle scripts. Missed intervals do not accumulate.

Pinned ACE `Entity/GeneratorProfile.cs` lines 274–299 assigns the generator
before choosing the spawn path. Specific, Scatter and Default call
`EnterWorld` at lines 349, 388 and 425. Contain and Shop bypass it.
`WorldObjects/WorldObject.cs` lines 718–730 requires a successful placement
and a generator reference before calling `OnGeneration`. Ordinary static
placements therefore stay silent. `WorldObjects/Managers/EmoteManager.cs`
lines 1933–1935 supplies category 9 without a target.

BetterACE arms the trigger once for a newly admitted creature or world
item. It checks the script's template against the root before spawning
and skips failed placements even in a partially successful batch.
The trigger waits for recovery. Restoring a checkpoint cancels it.
This does not promise exactly-once delivery across a crash.

In ACE-World v0.9.295, all 58 portal templates with Generation sets
appear in generator profiles. Arena 2 portal 34517 is the child of
generator 71704 in row 23726. Its set 86999 contains action 192741,
a LocalBroadcast (`EmoteManager.cs` lines 848–852).
The simulation `kernel::generator_mixed` tests use this action to check
the text, source, missing target and local channel on both item admission
paths. They also check stale templates, failed placements, mixed creature
and item batches, static admission and checkpoint suppression. The
`kernel::npc::monster_emotes` fixtures check motion mismatch, the default
and one-second cadences, disabling the timer, player and awake exclusion
and recovery holds. Live portal activation, subsequent actions in other
scripts and client playback remain unverified.

## Generated creature retirement

A death script can still need the creature's position and the killer's
unreserved quest registry. For a generated creature with native loot, the
simulation waits for script work to finish before the initial shared loot
stage. This keeps the body present while the script runs. The owner rechecks
that the script is idle before swapping the body for committed world roots.
Only the successful correlated completion releases the registration. The
runtime matches the admitted program and content generation, then releases
the coordinator binding once pending notifications and work drain. A region
can stay loaded throughout. Neither a generic item detach nor a rejected
death receipt grants this permission.

The simulation fixture `generated_script_lives_until_death_work_and_exact_corpse_receipt_finish`
uses delayed speech, no corpse, a wrong receipt, a successful retry and
a duplicate. This path does not handle static respawn, explicit DeleteSelf
archives or recovery of interrupted post-death script work. A script held
on a missing service or failed save can delay its loot stage.

The runtime test
`scripted_golem_releases_its_definition_after_the_death_message` adds one
delayed Death line to a private Academy fixture. It checks delivery, corpse
placement, runtime release and logout. Both that fixture and the ordinary
golem case exposed a shutdown stall when a different NPC was mid-motion.
The world now cancels unfinished nonplayer interactions on dormancy. The
simulation also drains the exact Ready callback after normal completion.
Neither path bypasses pending durable work to unload a region.

## Optional NPC gestures

ACE `47edade3` EmoteManager.cs line 879 checks motion availability.
Holtburg NPCs requested actions 0x10000051 and 0x10000053 from standing
in noncombat with no corresponding link. BetterACE advances an unlinked
self gesture through its durable skipped-motion completion. A missing
asset, invalid style or cycle, required stop or target motion still fails
closed. The regression `missing_npc_gesture_link_can_skip_but_required_assets_cannot`
checks that boundary. The paid barber UDP test also reached orderly
shutdown with these ambient scripts active.
