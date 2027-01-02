# bace-simulation

AttributeTransferDevice (63) prepares Int189/190 and all equipped
WieldRequirement slots from accepted item snapshots. Authenticated Use quotes
official confirmation type 3; Yes rechecks current ownership, item revision,
activation requirements, each equipped revision, character bounds and sequence.
The character proposal and one-item inventory take remain reserved until the
same durable operation's exact receipt is submitted. A forged or premature
receipt cannot release either owner. `tests/attribute_transfer.rs` exercises the
bounded owner and combined receipt; it is a synthetic owner test, not a client
playback claim. Int119 Active=0 returns before requirements or consumption after
the authenticated accepted item-revision check; stale/replayed Use is rejected.
Generic activation effects beyond plain requirements remain held.

Status: foundation.

Hosted kernels budget spell-registry residency for their bounded live inventory
rows plus 4,096 actor and non-inventory rows. The hosted limit allows each
registered starter item to carry an independent registry. Registry rows and
empty entry storage are allocated on demand, and caster, per-registry entry,
command, and outcome bounds still apply. The synthetic hosted capacity fixture
admits 14,000 items with distinct registries across 1,000 starter trees.
Item-progression metadata uses the same resident row budget as inventory.
The inventory fixture registers the corresponding 14,000 metadata rows and
checks the separate 4,096-event bound for item-progression output.

Fellowship recruitment reads the latest accepted character options in the
same session. Pinned ACE `Player_Fellowship`, `Fellowship` and
`CharacterOptions1` define the recruit preference checks. The allegiance
commit publishes both participants' profiles and oath feedback after the
durable receipt. Confirmation text supplies the initiating character's name
to the pinned ACE confirmation types, which the client formats into a prompt.

ManaStone single-target `UseWithTarget` now holds source/target item revisions
with the current equipment-mana owner. Exact durable inventory receipt adopts
both; a rejected or forged receipt leaves current mana unchanged. The focused
owner test covers that fence. Self-target equipped-item distribution and
extraction that would destroy equipped gear are not admitted by this live path.

Out-of-range player `Use` of a world NPC now binds a bounded server-owned
MoveToObject goal. Each poll checks accepted cylinder distance and collision;
only arrival starts the NPC's category-7 source emote. The 450-tick timeout,
disconnect cleanup, and sweep-backed movement keep the client pose untrusted.
Source order follows pinned ACE `Player_Use.HandleActionUseItem` and
`Player_Move.CreateMoveToChain`; exact retail animation and timing remain
unverified. The synthetic `native_npc` test exercises separated arrival and
delayed activation.

Manual `MoveToState` can supersede an active door or NPC approach using the
body's admitted locomotion style, even after the approach has cleared its
previous manual drive. Pinned ACE `GameActionMoveToState.Handle` cancels the
player's active move-to chain on this input. The simulation regression starts
a door approach and checks that the next manual command resumes movement and
completes the old Use without activating the door.
Door approaches follow pinned ACE `Creature.MoveToObject` and
`SetWalkRunThreshold`. The authored Use radius is the forward stopping distance.
The actor walks for approaches starting below 7.5 m and charges for longer ones.
Indexed retail da50a013 `MoveToManager.cpp:946–996,1093–1137` queues the turn
before forward travel. The server waits for the swept body to finish turning
so a short approach cannot finish and cancel the client's walk mid-turn.
The existing range, collision, interruption and Use checks still apply. Switches
and other world Use chains keep the GDLE `CUseEventData::MoveToUse` parameters.

A validated jump also ends a door or NPC Use approach and retains the original
Use completion. Pinned ACE `GameActionJump.Handle` stops both MoveTo chains.
Pinned GDLE `ClientEvents.cpp::MOVEMENT_JUMP` runs collision and updates contact
and velocity from the report. BetterACE computes the jump from the accepted body
and stamina, then releases the move and turn controllers. The
`authorized_jump_cancels_door_approach_and_its_turn_once` regression verifies
that a stale jump preserves the goal and a valid jump restores the admitted Ready
motion, stops the turn and completes the Use exactly once. Source commits are in
`docs/baselines.toml`.

Authenticated manual movement applies client yaw before rotating the local
drive into world space. Between yaw samples it continues the admitted DAT
turn modifier alongside forward motion, as GDLE's `CMotionInterp::apply_raw_movement`
and `apply_interpreted_movement` do. A released turn retains the client's yaw.
Active server-owned approaches use their own turn control. The player-admission
regression checks continuous motion, turn release, stale sequences, stale
teleport epochs and nonfinite headings.

Cold region admission retains physical qualities for nonattackable stationary
Creatures even when they have no attack motion program. Such profiles may enter
the physical owner without registering an empty motion chain; attackable
profiles still require prepared motions. Generated births use the same inert
profile rule after equipment refresh. The approved e74e region regression
exercises the complete simulation-owner admission path for the source event
controller and linked sign. Pinned ACE `Creature.SetEphemeralValues` supplies
missing zero-valued creature attributes/vitals rather than rejecting them.

Default Shop Buy now has a simulation-owned reservation after accepted vendor
stock is lazy-loaded. It quotes pinned source terms, selects coin stacks in ACE
inventory order, and holds one inventory proposal behind source, stock and
marker fences. The exact joint receipt confirms it; a definite rejection
releases it. Generic inventory retry, rejection and confirmation cannot bypass
this owner. A character revision hold now fences the matching player snapshot
until the same exact joint receipt or definite rejection. Runtime Buy remains
unsupported while joined capture, fresh grant preparation, baseline adoption
and retained output are incomplete. Focused synthetic owner tests establish
this boundary without a client playback claim.

`StaffAction::Audit` admits a bounded Audit chat event through the social owner
after live Sentinel authorization. It records the authenticated sender and
current Audit subscribers, then emits one correlated staff outcome. In-game
delivery uses the existing retained social output pump; the external Audit
publisher now retains a full queue admission before assigning a feed sequence
and surfaces a closed publisher as a recoverable error. The synthetic
Audit-event test verifies the owner handoff and source channel identity.

Developer `@whoami` now reads the issuing actor's bound GUID under Developer
authority and emits its pinned one-line private response. `@myiid` remains a
separate Envoy format; owner tests check both source lines and privilege gates.

Developer `@gps` reads the issuing actor's accepted cell, position and yaw from
the world owner and emits the pinned one-line private location response. The
simulation's yaw-only pose supplies zero quaternion X/Y components; this does
not establish broader arbitrary-rotation parity or stock-client playback.

Nonpermanent landblocks enter dormant state after 30 seconds without accepted
activity and begin save-before-unload after five minutes. Both deadlines use the
30 Hz simulation clock; permanent and keep-alive regions retain their normal
residency rules. Pinned immutable content readers are released when their last
region or in-flight preparation owner drops them.

Bounded pure command queue and explicit fixed-step synthetic kernel. No I/O or wall clock in tick execution. Complete gameplay orchestration is deferred.

`Kernel` now owns registered `CharacterProgression` aggregates alongside the same
world/physics owner. Registration requires an existing world actor and unique
actor/account/session identities; failed registration returns the aggregate so
dirty state is not lost. Session IDs must encode a connection generation, not a
recycled legacy slot. `take_character` transfers owned state back to a lifecycle
adapter; it does not acknowledge a database save or authorize an early logout.

`Command::RaiseProgression` carries authenticated action correlation. Every step
rechecks the actor/account/session binding and serial action sequence before
calling the character domain. Sequence wrap uses the half-range rule; authenticated
domain rejections consume their sequence, while invalid ownership/replay does not.
This is an intentional hardening over pinned ACE's unchecked GameAction sequence.

Correlated `ProgressionOutcome` values enter a bounded, reusable outbox. When it
fills, the next progression command stays queued without consuming its sequence
or mutating character state. FIFO order is preserved and physics ticks continue.
The adapter must drain `take_progression_outcome` before submitting indefinitely;
`progression_backpressured`, pending-outcome and queued-command counts expose
pressure. Limits are explicit through `with_gameplay_limits`; `new` retains the
existing interface and uses the command capacity for outcomes, with at most 4,096
registered characters. No accepted pose/physics state is duplicated.

Integration tests cover identity replacement, stale requests, sequence wrap,
unchanged rejected state, registration limits and full-outbox backpressure.
Character expenditure itself has independent pinned ACE golden fixtures in
`bace-character`. A runtime UDP progression path and bounded result delivery are tested. Frozen save DTO composition,
complete lifecycle drains and actual stock-client gameplay remain separate work.

See root ARCHITECTURE.md and AGENTS.md for MUST rules.

`Command::Combat` now shares authenticated binding and serial request authorization with progression. Bounded correlated outcomes retain queued commands under backpressure; bounded damage/death and completion events retain scheduled attacks until output capacity exists. Prepared melee profiles drive delayed hooks against world-owned health, rechecking accepted range and synthetic geometry at impact. Logout cancels pending attacks. Tests exercise this end-to-end synthetic path; full damage formulas, corpse loot, rewards, NPC decisions and real stock-client AC combat remain separate integration work.

The bounded synthetic population path now connects prepared NPC admission,
awareness/chase/home return, hook-timed attacks, authoritative damage/death,
ACE create-list selection, contributor reward proposals, corpse publication,
fresh-ID respawn and empty-corpse decay. `tests/pve.rs` follows that whole loop.
Existing bodies are transferred to corpses without a duplicate mutable physics
owner. Nonempty corpses retain their valuables until confirmed item transfers;
durable expiration/destruction of remaining valuables is not implemented.

A death proposal reserves online progression/logout and exposes exact expected
before/after XP/revision values. `confirm_death_committed` only accepts the same
credit projection after the adapter has durably committed corpse/items/rewards.
Native shared rewards reserve the player after the trusted simulation admits
the staged corpse and loot forest. The second proposal keeps the same death
identity, accepted pose and loot. The canonical killer notice captures the
accepted damage blow and killer incarnation before any corpse or loot work,
following pinned ACE `Creature.GetDeathMessage` and GDLE `OnDealtDamage`.
Errors retain pending state and retry the same proposal. The u64 operation field
is local correlation: runtime MUST scope it with a durable world generation/lease
or globally unique operation ID before submission. Full EarnXP/loot-table behavior
and production operation orchestration remain separate work. Report-only worker
shutdown must retain/recover the whole Kernel whenever `has_pve_state()` is true.

`Command::UseDoor` binds authenticated Use to `DoorAuthority` and a bounded
outcome/event channel. Prepared hook timing drives dynamic collider solidity;
accepted player/NPC occupancy defers closing and retries on the physics cadence.
Only actual swept NPC contacts can automatically open unlocked doors. `tests/doors.rs`
covers the complete synthetic path and full-outbox sequence retention. Runtime
must retain/recover all state whenever `has_door_state()` or `has_queued_door()` is
true. NPC/door tests use synthetic geometry and cannot establish stock-client
playability or authentic DAT movement. Every currently admitted synthetic Body is
a collision participant; actual content ethereal/parented flags are not yet an
admitted authentic-world path.

Authored switches and buttons that lead to an admitted door share the
`UseDoor` command and its single private completion. The accepted pose must
reach the initiating switch's use radius. The trusted link then reaches the
door's existing lock and animation checks. The door's authored animation hook
still determines collision. GDLE `CWeenieObject::EnsureLink`,
`CSwitchWeenie::Activate` and `CBaseDoor::Activate` supply the link and
activation rules. The switch tests cover cooldown, a locked destination,
collision changes on animation ticks and an invalid link cycle. Pressure plate
automation and other switch effects require separate integration.

Monster awareness and surviving combat damage publish bounded cues to the
existing native NPC emote owner. The ACE `Monster_Awareness.WakeUp` order
gives Scream the first chance and then NewEnemy. A later target change
can select NewEnemy again. Accepted damage includes the health fraction for
WoundedTaunt and the accepted critical flag for ReceiveCritical. Pinned ACE
`EmoteManager.GetEmoteSet` defines the authored chance and range filters.
`ExecuteEmoteSet` declines an already busy source. The simulation fences both
participants by physical body identity and never delays the fight for an emote.
Direct creature spell resistance emits ResistSpell when the accepted defense
roll succeeds and the mana charge completes. Attack, kill, death and projectile
resistance emotes require their own verified dispatch paths.

Review regressions in `tests/pve.rs` cover an older valuable corpse followed by a
later empty corpse, cross-cell home return with identical local coordinates,
reserved spawn IDs competing with manual NPC/door admissions, and impossible
timer profiles. Corpse maintenance selects the earliest eligible due ticket
without discarding valuables or changing their original deadlines. Home retains
both CellId and position; absent cross-cell navigation waits for the explicit,
validated home teleport rather than comparing coordinates in unrelated cells.
Queued spawn IDs and pending generator IDs remain reserved across subsystem
admissions until their owning transition completes. Blueprint/return timers are
bounded to `u32::MAX` ticks (over four years at 30 Hz), with checked deadline
arithmetic retained. This is explicit invalid-content hardening.

Skill transitions now use immutable proposals reserved by the character owner.
The exact correlated durable receipt adopts the proposal; rollback and uncertain
commit keep their distinct meanings. Skill devices are registered from trusted
Int185/186 alteration properties or Int215/Int64#3 augmentation properties.
The stat-device route handles innate attributes, shared family counts, pack
and carrying capacity and standalone ranks. It preflights the same live
sources as NPC grants and adopts them after the exact inventory receipt.
`tests/skill_devices.rs` checks that rejected purchases retain the gem and XP,
replayed receipts fail and a second Quick Learner purchase hits its rank cap.
The player heartbeat uses accepted locomotion, authored Float3–5 rates,
base Strength and Endurance, and each pool’s active regeneration spells.
Health and stamina recover at 2× while crouching or kneeling, 2.5× while
sitting and 3× while lying down. Mana keeps its normal stance rate. While
sleeping, Faster Regeneration (Int237) further multiplies all three rates
by 2 or 3 for one or two ranks. The heartbeat stages fractional carry and
all changes together, defers on reservations or public health backpressure,
and retries private updates per pool. See ACE 47edade3
`Creature_Vitals.VitalHeartBeat` and `tests/player_admission/stamina_recovery.rs`.
BetterACE extends the crouch and sit bonuses to the corresponding stationary
KneelState and Sit variants. A one-shot emote grants no bonus.

Retail source `da50a01324b658ff3b9bbc0ccc69094671865cff`, indexed world
physics pack 08, corroborates this distinction. `CMotionInterp::DoMotion`
(0x00528D20) checks the noncombat style. `RawMotionState::ApplyMotion`
(0x0051EB60) retains a forward command and `Pack` uses bit 2 for it.
`CMotionInterp::jump_charge_is_allowed` (0x00527A50) and ACE
`MotionInterp.motion_allows_jump` forbid jumping from Crouch, Sitting and
Sleeping. An accepted Ready clears that restriction. The extended kneeling
and seated variants fall outside that command range. See
`tests/player_admission/rest.rs` and runtime `game_runtime/tests/entered/rest.rs`.

Confirmation rechecks inventory ownership/revision, costs and all four authored
wield requirements. Missing or stale wield projections fail closed. Device use
reserves one combined character/inventory proposal and both enchantment registries;
it cannot acknowledge the skill and device consumption independently. Quoted
confirmations are bounded and expire in simulation ticks. Legacy wield-skill
conversion belongs to the prepared content adapter, never client input.
For source `SharedCooldown` and positive `CooldownDuration`, the confirmed
skill-device ticket now retains the exact player registry before revision and
after entries. The registry and its enchantment output change only after the
combined skill/item durable receipt. Active shared groups, missing registries,
and foreign item ownership reject; a cooldown-only profile reads that exact
registry without requiring unrelated combat-value projections. Other activation
response flags and emotes remain held.

Optional `PreparedCharacterSkillInputs` connect authoritative character ranks,
training class, attribute init/ranks and prepared modifiers to accepted combat
and caster projections. Valuable transitions preflight the proposed projection
before submission; accepted ordinary skill XP and durable class transitions
refresh the views. Prepared skill/attribute enchantment modifiers and equipment
must be re-prepared by their authoritative owner when those inputs change.
Registration validates the complete supplied skill set and rejects partial updates.

The current noncritical scalar melee pipeline consumes specialized melee defense,
front shield caps, attacker/defender Recklessness, and Sneak Attack using accepted
body headings. Combat event identity combines an explicitly supplied world epoch
and a checked server ordinal. Independent keyed per-hook forks drive Sneak Attack
and Dirty Fighting. Dirty Fighting queues the official trained/specialized spell
IDs; a bounded queue retains effects during registry/output pressure and blocks
logout until magic atomically admits the prepared spells. Magic projectiles use
the corresponding specialized defense and prepared shield absorption projection.
No actor task, wall clock, I/O or additional mutable character owner is introduced.

Read-only accepted projection APIs expose Healing's skill/difficulty bonus,
all three defense ratings and the physical shield cap. Source-prepared
kit use requires trained or specialized Healing and an injured target pool.
Pinned ACE 47edade3 `Healer.DoHealing` uses the missing amount measured at
motion start, the Healing skill and kit bonus, the combat-mode penalty, and
the critical roll. On a successful check the simulation pays stamina before
applying the recipient's healing rating. A stamina kit combines debit and
restoration only when both affect the same character. A failed check spends a finite charge. Interrupted motions spend none.
One exact durable receipt covers the selected vital, stamina, finite kit
Structure and Value, and any Healing proficiency progress. UnlimitedUse
holds the item without a new item revision.

For another player, `Player_Use.HandleActionUseWithTarget` and
`Player_Move.CreateMoveToChain` supply the approach and use-radius rules.
The healer may aid an NPK player or one with the same PK status. The
simulation keeps the captured session binding, checks the accepted cylinder
distance and takes the missing-vital sample when SkillHealOther starts.
BetterACE also rechecks proximity and PK compatibility at completion.
A rejected operation releases both players' reservations and preserves the kit.
See `kernel/healing_kits/patient/tests.rs`. Retail motion playback remains
unverified.

Pinned ACE `Scroll.ActOnUse` and `Player_Skills.CanReadScroll` define the
noncombat Reading motion, additional one-second delay and school check.
At powers 50 through 299 the reader needs training and current skill at
least power minus 50. The owner checks live skill and the known book before
proposing a single-unit decrement. A duplicate, interruption, missing skill
projection or rejected save leaves learning and consumption unapplied.
A successful receipt updates both the live caster and character UI. See
`healing_kits/scroll.rs` and `kernel/healing_kits/scroll.rs` for boundary,
interruption, receipt and duplicate tests.

ACE `Food.ApplyConsumable` and `BoostVital` use the accepted stack and
verified Eat or Drink motion. A signed boost selects Health, Stamina or Mana
from Int89. Pool changes, the source stack and prepared DID28 spell effects
share the receipt. Negative health changes publish environmental damage.
A food with no supported effect is rejected before consumption.
`kernel/healing_kits` tests cover pool caps, costs, failed skills, interruption,
rejection, unlimited kits, proficiency, spell effects and lethal damage.
The approved runtime tests use a separate process per UDP entry fixture
because the treasure table is installed once at startup.

The missile-weapon attack pipeline remains
unsupported; these projections alone do not report missile damage success.
Full physical weapon/armor/critical calculations also remain separate from the
prepared scalar melee path. These boundaries are not a stock-client parity claim.

`tests/skill_devices.rs` checks exact combined receipts, rollback, confirmation
identity/content changes, the five skill augmentations and each wield requirement
slot. `tests/skill_combat.rs` proves accepted strikes change after committed
specialization, source defense/shield caps obey accepted front/behind geometry,
ordinary skill XP refreshes consumers, and healer/missile projections preserve
training classes. Independent scalar evidence is in bace-character's 117-row
skill fixture and bace-combat's 302-row specialization fixture, generated from
verbatim official ACE at the pin in docs/baselines.toml, including
SkillAlterationDevice/Player_Skills, CreatureSkill, Creature_Rating,
Creature_Combat, Player_Combat, SkillFormula, Healer and SpellProjectile.

## Native gameplay integration additions

Native NPC action execution now uses bounded owner proposals and exact completion
receipts. `tests/native_npc.rs` observes real property, quest, XP and luminance
state, branch-dependent speech, malformed receipt rejection and notification
backpressure. Give-category entry requires the source-defined accepted input
consumption stage; it does not combine every authored action into one transaction. Delegated services remain pending/unsupported until their actual
owner can complete them; numeric interpretation alone is not gameplay completion.

Prepared NPC scripts now register during actual actor admission, with the same
immutable identity handed to runtime. A distinct World admission hold prevents
interaction/targeting while gravity can settle; exact definition binding and
recovery readiness release it. Source journal inventory holds are separate from
region/death reservations and retain full registry images until an exact receipt.
Source metadata can be discarded at shutdown only after actors, VM work, durable
stages and all outward evidence drain.

Native death loot uses a frozen event ID, key version, graph/content-generation
hashes, immutable policy and complete generated item mutations. Ordinary graph
rolls never read or advance a character's rare stream. Eligible rare outcomes,
including failures, reserve the credited character's exact before/after state
with the XP proposal. A single post-revision covers both, including zero-XP rare
checks. Respawns require a fresh supplied event context; queued IDs can receive
that context without losing their reservation. The old injected f32 queue is an
explicit synthetic fixture path and is refused after native RNG configuration.
Native failures remain observable through `native_loot_failure()`.

`OwnedCharacterState` lifecycle transfer retains rare state (and installed UI
state). The progression-only transfer refuses instead of dropping/reseeding it.
Runtime's native-loot regressions verify frozen hashes/mutations, top-damager
attribution despite another player's final blow, unchanged other-player rare
state, retries and receipt-gated advancement. Missing native profiles/states do
not trigger a fallback to shared randomness.

Housing payments use `prepare_housing_payment` to bind the admitted house ticket
to exact-ID inventory consumption. `confirm_housing_payment` validates both
receipts before mutating either owner. Standalone paid-house confirmation is
rejected. `tests/housing_payment.rs` covers wrong receipts, joint adoption and
confirmed rollback. The caller must commit house/player/payment rows together;
this local confirmation API does not pretend to be a database commit. Nonzero
currency change requires a prepared combined take/grant operation and is refused
by this narrower exact-payment entry point.

Magic and inventory have their own bounded state/outcome/ticket channels on this
same kernel owner. Accepted resource changes are prevalidated as a complete
batch, projectiles have world-owned physics state, and magic damage enters the
same death/loot path. Other subsystem reservations block conflicting progression,
UI, logout and valuable operations. Synthetic-scene integration remains distinct
from authentic-world/stock-client readiness and from unimplemented service paths.

Generic inventory proposals freeze registries for their exact participants,
including siblings whose container slots compact, and the owning character.
Housing payment and skill-device composites join their existing reservations
without releasing another owner's locks. Removed item registries retire only
after the matching durable tombstone receipt; rollback retains the complete item
and applies owed active time after release. Other owners' items continue aging.
`tests/inventory_magic.rs`, `tests/housing_registry.rs` and the device registry
regression exercise these cases across a ten-second pending receipt.

Dirty Fighting's current-skill additive is composed from the live registry at
refresh, so prepared skill additives must exclude that separately owned effect.
The cached aggregate/registry revisions skip unchanged projections; bounded
reused scratch detects registry changes, and timer-only revisions with identical
Dirty Fighting modifiers advance the marker without rebuilding skill values.
Busy casts retain the prior marker until the owner can refresh safely.

The fixed tick currently resolves combat before the magic heartbeat. A strike on
an expiry boundary uses the preceding projection; expiry is visible by the end
of that completed tick. `tests/skill_registry_refresh.rs` checks that boundary,
current-only modifiers, and rejection of premature public registry release.

Accepted player positions and vital pools now produce immutable save projections
on this same world owner. Registration seeds the baseline without creating a
mutation. Later changes retain the original dirty age through repeated updates,
failed saves and valuable-operation reservations. A matching old completion
cannot clear a newer accepted state. Cast-recovery revision adoption also waits
for aggregate reservations to finish; logout transfers recovery and portal links
with the complete player state. Actual runtime scheduling and stock-client
lifecycle composition remain separate gates.

Each player spell gesture stops the prior drive. A fresh movement command
can interrupt the visible pose during a gesture with no authored displacement.
The world keeps the gesture cursor and completion token. A subsequent gesture
stops the new drive again. Jumping stays blocked until the cast ends.
See GDLE 353cbab5 `SpellcastingManager.cpp:335–360`,
`ClientEvents.cpp:3905–4045` and `tests/player_admission/magic_locomotion.rs`.
The cast driver uses accepted world observations for facing, displacement
and release eligibility. Only synthetic tests use duration-based completion.

Generators use the existing world, population and inventory owners. Their domain
machine is `bace-spawning`; the kernel validates exact incarnation/revision keys,
reserves dynamic IDs and atomically adopts physical placement with membership.
Inventory acquisitions reserve generated descendants before persistence; resets
and unloads retain lifecycle effects while those operations are pending. Durable
world remnants and mixed sibling compaction use explicit retirement proposals.
Vendor contributions refer to retained stock IDs after source-style merges, with
precise withdrawal and identity reservation. Bounded generator command outcomes
make adapter acceptance separate from gameplay success.

Native NoShareExperience now uses a two-stage durable continuation. Admission
freezes the source-scaled amount in a workflow-only journal entry, then detaches
the recipient work and lets immediate emote rows run. The recipient prepares its
actual XP/level/credit proposal afterward from current owner state. Both Ready
queue recovery and adopted-recipient recovery remain blocked until loaded-owner
readiness is acknowledged. `tests/native_npc.rs` compares zero-delay query and
intervening-property ordering against the compiled official ACE queue fixture,
checks explicit unsupported shared rewards, and rejects duplicate receipts.
Current gates require empty equipped inventory, no vitae, non-Olthoi, and already
full vitals when leveling; missing sharing/item/vitae/allegiance and vital-restoration
stages are not simulated as success. See bace-emotes for source and harness scope.

Player death and command recalls have dedicated bounded owners. A death holds the
player and complete owned inventory before cold preparation; an immutable ticket
contains loss selection, corpse placement, post-purge registry, vitae metadata,
respawn position and recalculated vital maxima. Only an exact atomic receipt starts
the source animation and delayed return. The durable checkpoint is deliberately the
final alive state: a crash after commitment restores the committed item loss and
alive player rather than replaying selection or restoring zero health. Pending
receipts and temporarily blocked stages remain retained; `player_death_blocked`
exposes the last retry obstruction. Death item RNG is keyed by world epoch,
operation and character. Both corpse paths return the original prepared command
on rejection. Inventory and registry failures preserve their reason. A competing
vital reservation and a full health notification queue are distinguished from
an invalid respawn. Lost equipped-item auras and gear health are excluded from
respawn maxima. Shared XP composes item-set registry changes before Vitae recovery
and preflights their combined output budget.
Olthoi's separate death selection leaves player possessions in place and admits
generated container descendants with source parent and final slot order in the
same inventory proposal. The corpse's direct-child roster contains roots only;
descendants remain owned by those roots through expiry and spill.
Bool29 NoCorpse uses a separate player checkpoint and world-drop transaction.
Its freshly generated treasure must form a bounded source-ordered forest rooted
in the copied world drops. Admission rejects actor-contained, orphaned,
cyclic/out-of-order and unrooted fresh rows before the exact inventory hold;
the connected owner test follows a valid generated container and child through
receipt and WorldDrops adoption. Multiple selected equipped output remains open.
Corpse consent grants belong to the online recipient's transient simulation
state. Authenticated add/revoke/list/clear/remove commands use the source
one-hour expiry and the 20-person list bound documented in pinned ACE; grants retain the granter's name for
offline display/removal and are discarded on recipient logout. Corpse Inspect
derives the permit from that owner at an explicit adapter-supplied wall time;
only a committed Open consumes it and records the durable one-corpse permittee.
Open and close adopt the authoritative viewer and inventory container view
together. Inventory takes recheck that viewer. A permit or looted checkpoint
also adopts the exact durable revision used by later inventory and corpse expiry.
New Open is rejected once the exact expiry ticket is reserved or Destroying
begins; an attached viewer may still Close. Close adoption checks the exact
actor/account/session binding without a new range test, so stale sessions
cannot detach another viewer. Protection expiry/dispel and PK
respite events freeze the current entered binding before runtime publication,
so a later login generation cannot receive the old death notice. Only source
restored PK status values 4/64 currently have canonical delivery.

Command recalls read current housing/allegiance permissions, prepare destination
geometry before debiting mana, and recheck source movement/permissions at completion.
They reuse the durable portal owner and authenticated ready/materialization gate.
Binding updates use the same atomic player/allegiance saves. Cold DAT animation
preparation and event-to-client projection are adapter responsibilities; the typed
`Started` event alone is not a stock-client animation compatibility claim.

Prepared command recalls now admit verified DAT chains to the existing world
motion owner under a dedicated recall token. Revision, action, stance and resource
checks precede admission and mana debit. Animation completion is independent of
the source timer, so Marketplace can stage at phase 420 while its longer action
is unfinished. Cancellation and actor epoch changes retire pending recalls;
callbacks remain bounded and drained after durable staging. Three synthetic
authority regressions cover stale/wrong programs, cancellation, the fourteen-second
boundary and read-only destination inspection without RNG advancement. Pinned ACE
`Player_Location`/`MotionTable` timing vectors and actual-DAT cold-chain tests live
in `bace-runtime`; these owner tests alone do not prove output parity. Full live
command ingress, combat stance transitions and canonical recall output remain
adapter integration work.

World residency retains epoch-fenced preparation, activity, dormancy and draining
states. Activity uses registered character bodies and deduplicates landblocks
before waking regions. Players in one landblock share the same preparation
and residency epoch. Dormancy stops physics/NPC thinking while generators
remain scheduled.

Consecutive visibility requests share read-only target data up to the existing
64-outcome limit or available queue space. Any intervening command ends the
group, so a teleport takes effect even between two reads in the same tick.

Unload acknowledgement requires actual owner cleanup; emitting `Unload` alone
never authorizes discarding unsaved world items. The region-residency integration
tests cover timers, bounded backpressure and stale epochs. Scalar policy provenance
and compiled-original fixtures live in `bace-interactions/oracle/ace_world_policy`;
player-death owner tests cover exact receipts, reservations, lost equipment and
protection/PK heartbeats.

Item XP rewards now join the same reserved inventory/player operation as earned
XP. Prepared item identity, accepted equipment order, XP curve and DAT set tiers
are explicit; unknown equipped metadata rejects preparation. Set level crossings
prepare exact registry candidates, and only the matching durable receipt adopts
XP, item revisions and set effects. Vitae composition applies after the item set
candidate. Rejections release the exact reservations; uncertain writes retain
unchanged accepted state. Item XP publication and logout ownership are bounded.
Focused tests cover receipt mismatch, rollback, nonlevelable equipment and set
spell replacement. This does not claim a completed login/equipment host adapter.

Complete resident admission now joins prepared static/encounter roots with durable
world-item forests, all item registries and explicit corpse deadlines. It stages
only the bounded incoming inventory graph, validates every owner before adopting
geometry, and returns the whole input on rejection. Initial generators can run
only after that single transition. Dormant regions stop active bodies/NPC thinking;
draining regions stop generators, retire projectile owners and await exact captured
world-tree saves. The final `Unloaded` event follows actual geometry/owner eviction,
so runtime asset/source caches remain available until teardown finishes.

Generated forest admission validates bounded ancestry and exact request GUIDs before
world mutation. Failed placement discards only the failed root and its descendants;
only roots contribute generator membership. `oracle/generator_spawn.py` compiles the
unchanged pinned ACE `GeneratorProfile.Spawn` object loop with controlled placement
results; `tests/generated_inventory/trees.rs` compares retained roots with its golden
fixture and tests malformed-tree rejection. Direct correlated request refreshes
preserve RNG and allocated identities without consuming another shared request slot.
Generated retirement captures accepted world poses and bounded live enchantment rows
before durable destruction; surviving container siblings retain their current rows.

Generated mixed creature/item roots now enter through one source-ordered bounded
transition. It preflights only incoming immutable inventory graphs, rolls back
fresh bodies/combat/loot contexts on non-placement errors, and reports complete
accepted root trees in one receipt. A placement failure omits that root and its
children while preserving other successful roots. Multiple creature roots retain
distinct death-event identities. Synthetic regression tests cover success,
rollback/retry and partial placement; they do not qualify actual DAT or clients.

Both static and generated ACE creature admission consume the source monster-state
predicate: non-attackable creatures with no targeting tactic do not acquire combat
targets. This preserves passive Vendor actors without inventing hostility; their
stock owner remains separate from physical/creature ownership. The unchanged
pinned `Creature.SetMonsterState` method supplies six golden cases in
`tests/fixtures/creature_combat_ai.csv`, generated alongside the runtime factory
oracle. GamePiece actors, Shop creatures and specialized/mixed Contain creature
forests remain explicitly unsupported; ordinary single Contain construction is
described below.

An accepted hostile impact wakes an eligible idle or returning monster against
the exact player attacker. The Academy Golem, Wasp and Thrungus templates use
Tolerance 0x40, so they wait for a provocation and ignore bystanders. The
10-second extended pursuit and zero-damage physical evade wake follow pinned
GDLE `MonsterAI.h`, `MonsterAIManager::HandleAggro`, `UpdateMeleeModeAttack` and
`CMonsterWeenie::OnEvadeAttack`. The population retains the authoritative chase,
home and geometry limits. The retaliation regression exercises the accepted
combat outcome, exact-target counterattack, and stale-incarnation rejection.

Final player detach stops automatically repeating combat through the same
physical cancellation owner as the authenticated CancelAttack action. Pinned
GDLE `Player.cpp::BeginLogout` changes to NonCombat and stops movement before
logout. Pinned ACE `Player.cs::LogOut_Final` presents the logout motion in
NonCombat, and `Player_Combat.cs::HandleActionChangeCombatMode_Inner` cancels
attacks on mode changes. BetterACE final detach stops repeats without adding a
stance animation. The existing PK timer, accepted contact receipts and durable
launch fences still have to clear before the player leaves. The approved-DAT
Golem replay detaches the repeating player through a normal disconnect after
both attack notices.

An accepted stance change cancels the player's active attack through the same
bounded completion path as CancelAttack. The simulation releases the attack's
approach and queues one terminal event behind existing attack notifications.
It keeps the authoritative attack recovery deadline and waits for pending
physical proc and ammunition receipts. Pinned ACE
`Player_Combat.HandleActionChangeCombatMode_Inner` calls the cancellation path
before changing stance, and `Player_Melee.OnAttackDone` supplies the
`AttackDone(ActionCancelled)` payload. Pinned GDLE
`CMonsterWeenie::ChangeCombatMode` issues the stance motion with the default
`cancel_moveto` flag. `CAttackEventData::HandleMoveToDone` and
`AttackManager::OnAttackCancelled` stop the failed approach and notify the
active attacker. The simulation regressions cover a moving approach, an
authored swing interrupted before its hit, and full output capacity. The
original ACE `GameEventAttackDone` serializer supplies the wire fixture.

Staff text teleports require the current issuer binding, privileges and
teleport epoch. Explicit coordinates require Developer access. Sentinel
moves read the online subject or issuer pose or the subject's saved slot 27
on the world owner. They use ordinary portal landing validation. A bring
or return reserves both participants and changes the return link only
after a matching placement receipt. The recipient notice and Audit chat
also wait for that receipt. See `tests/staff/teleports.rs` and pinned ACE
`AdminCommands.HandleTeleto`, `HandleTeleToMe` and `HandleTeleReturn`.

Staff startup effects are admitted atomically to a dedicated direct-effect index.
They retain cold source aura/set classification and do not occupy native player
casting IDs. The immutable player snapshot now includes the current registered
staff binding/privileges for runtime account/shard authorization. Tests reject
partial staff catalogs and prove native casting definitions remain independently
admissible after direct staff effects are installed.

Pinned `AdminCommands.HandleHeal` restores a selected player only. Missing
landblock targets and selected nonplayers emit its source Broadcast chat from
the bounded staff event owner; no nonplayer vital mutation occurs. A copied
accepted visibility name supplies the nonplayer text, while the current world
still decides target scope and type. The staff integration regression checks both
rejections and the player vital path.

Pinned `DeveloperCommands.HandleMyLoc` has a distinct read-only staff action.
The owner reads accepted world cell, origin, and yaw and emits the source
landblock, LOC, and physics lines in order. The live world stores yaw rather
than an arbitrary full quaternion, so this is an authoritative yaw projection,
not a claim of universal source position formatting. `@targetloc` remains a
separate selected-target route. Its selected form emits pinned
`HandleTargetLoc`'s four lines from accepted world pose, with the same yaw-only
qualification. Explicit-GUID and unloaded/global object resolution remain
unsupported.

Native cold casting programs are admitted per actor with an exact live binding
and captured character revision. Shared effect/flag/target metadata must agree
for the same spell ID; components and verified gesture chains remain actor-owned.
Once an ID uses this admission, both player and server-origin casts reject a
missing actor program rather than using another account's global program. Atomic
rejection and two-account isolation are covered by the actor_program regression.
Portal completion retains the exact attempt on driver/recovery failure and records
release once; a retry cannot change its accepted result or replay the portal effect.


Portal tickets now hold every character participant under a distinct operation
namespace until exact rejection or committed effect adoption. UI, XP and routine
captures cannot advance their before revisions during a save. The bounded
`PortalResolution` command/outcome lane distinguishes admission from owner
acceptance. Extended-save regressions verify both successful and rejected recalls
release casting recovery and permit another cast. Magic completion remains held
across registry timer debt; retry cannot repeat a teleport or lose its attempt.
These are durability regressions around the pinned ACE portal source behavior,
not client qualification.

Authored portal roots enter and retire with their accepted region. They have
ethereal anchor bodies and share traversal with summoned gateways. The owner
tests accepted motion for portal contact, authenticates explicit Use, checks
current access and waits for verified destination geometry. Accepted traversal
uses the durable portal service and the authenticated materialization handshake.
Recallable portals save the original WCID and destination with the player's
position. Source checks follow pinned ACE `Portal.cs` with GDLE's signed
authored Use radius. Portal emote choreography and source-specific dungeon
coordinate adjustments remain unsupported.

Equipment effects are frozen companions to the exact inventory operation: ordered
set deltas, item mana activation, source spell filtering, item XP membership and
intermediate vital clamps are prepared without mutating accepted state. Inventory
owns their final ordered publication; generic magic output does not duplicate it.
The pinned activation and equipment-set methods have 48 and 28 independently
compiled C# vectors in `oracle/equipment_activation.py` and `oracle/equipment_sets.py`.

The equipment mana owner implements pinned `Player_Tick.ManaConsumersTick`, including
float accumulator arithmetic, the player's cached heartbeat interval, rating-based
burn reduction, one low-mana warning, and the two-second depletion removal. Its
1,080 compiled C# vectors cover exact float bits and warning/depletion boundaries.
Initial heartbeat phase uses the source 0–5 second spread with BetterACE's keyed
per-session purpose stream. Valuable holds retain due work and transient fractions;
output pressure leaves the whole heartbeat unchanged. Queues and metadata are
bounded, and recurring work reuses scratch buffers. Biota mana and IsAffecting are
saved at the accepted item revision; source transient accumulator/warning/action
state stays with the live owner and is reset only on cold reconstruction.

Durability hardening: ACE does not persist its delayed depletion action. A cold
zero-mana, non-affecting item with a matching known item-cast enchantment schedules
an immediate exact-caster cleanup before entry capture. It preserves unrelated
casters/spells and does not replay messages or sounds. Normal pending depletion
allows routine and correlated valuable snapshots, retaining the live obligation;
logout waits for removal and retained notices. This prevents a delayed action from
being silently lost or blocking its own valuable-operation capture.

A bounded constructed-Creature owner now retains ordinary Creature/Cow (factory types
10/15) Contain roots before world entry. Inventory owns the complete carried/equipped
graph; Magic owns the same delayed 0.1-second item spells and registries. Immutable
NPC preparation and child identities are bounded to 128 roots/4,096 total items.
Trusted transient promotion validates the root revision, full graph, reservations,
geometry and physical profile, then moves that same identity into the existing NPC
owner. Placement failure preserves construction. Exact registry rows and the
remaining spell deadline survive promotion; they are not recreated.

First valuable transfer of constructed Creature/Cow roots now uses a dedicated
world-fenced graph promotion receipt and subtype-aware V4 construction companion;
ordinary item placement cannot create a fresh constructed creature. Nested
creature-valued Contain trees retain each creature as a distinct cold simulation
owner with its exact equipment order, enchantments and death roster. Promotion
still waits if source slot compaction needs a separate companion. Generator teardown
removes the retained construction; a detach-only unload stays visibly blocked
instead of serializing an incomplete generic item.

Promotion through authenticated live Move now waits for accepted approach/motion/range,
rechecks the current open source-container generation, reserves the complete
transient subtree and adopts only the exact committed graph receipt. Generic
inventory proposals still reject constructed roots. Acquired player-owned
constructed roots lack a completed logout/cold-login owner handoff. Specialized
Creature subtypes, Shop commerce, nested generators and DAT-backed composed recursive admission
remain unsupported or unqualified as documented in the runtime README.
Multiple mixed Creature/Cow and item Contain roots now preflight and adopt one
complete forest with one source-ordered receipt; rejected roots leave the whole
occurrence and immutable inputs available for retry. `oracle/generator_destinations.py` compiles the unchanged ACE
Spawn_Container/Spawn_Shop methods into 12 subtype-dispatch cases; inventory acceptance
is stubbed and is not a claim of complete container/vendor parity. The constructed
owner tests cover delayed effects, failed/exact promotion, graph rejection, durable
transfer gates and teardown. Existing physical aura-consumption limitations remain.

Health/item-mana queries now update accepted ephemeral selection fields on the
simulation owner. Source zero clears, missing-target behavior, current/adjacent
loaded outdoor landblock scope, optional item mana and selected health callbacks
are represented explicitly. Health changes retain the original subscribed
binding and accepted pool through output pressure. `oracle/target_query` runs the
original Player query and Creature subscription/callback methods: 84 query cases,
42 admitted-positive-health cases compared by the owner, and two original
intermediate callback outputs. Zero-health-maximum objects remain inadmissible;
the wire oracle separately preserves source IEEE-754 payloads. Selected-command coverage remains partial.

The NPC population owner now freezes authored Tolerance Int67 at admission.
An Idle creature that permits Appraise wake can preview then adopt one
examiner-targeted wake, retaining source Scream and NewEnemy obligations in
order and the examiner target across the next AI scan. Focused owner tests
cover tolerance exclusion, single wake and target retention. Live Identify uses this wake and the bounded monster emote queue.
Friendly alerts remain separate work.
The prepared appraisal evaluator now follows pinned `Player.Examine` and
`SkillCheck.GetSkillChance` for AssessCreature/AssessPerson versus Deception,
including the modified untrained creature skill, one draw, resistance and final
Pet/CombatPet override. `oracle/appraisal_roll.py` checks exact pinned source
hashes and operation order and emits 16 source-derived fixed vectors; set
`BACE_ACE_SOURCE` when the pinned ACE checkout is not beside BetterACE. No C#
runtime was executed. The [live assessment owner](../../../docs/creature-assessment.md)
connects the evaluator to Identify ingress and rechecks peer binding, live
attributes and body identity before publishing a public response.

Targeted caster use checks the authenticated binding, sequence, combat mode,
source template and revision, activation requirements, ownership and wield
state. An item attempt retains the target combatant incarnation and the
server's Mana Conversion quote. At gesture release the item owner rechecks
the balance and reserves the exact revision for the magic placement. The
effect waits for that receipt. See `kernel/item_activation/tests.rs` and
pinned ACE `Player_Magic.CalculateManaUsage`, `GetCastingPreCheckStatus`
and `DoCastSpell_Inner`.

Creature-origin mana is charged once before its first motion when AIUsesMana
permits it; otherwise neither phase charges. The pinned GDLE
`SpellcastingManager.cpp` `CreatureBeginCast` (2949–2998) and `LaunchSpellEffect`
(858–930), commit `353cbab52ef7da2b7063bc3e3f008461d8531693`, charge a
player-owned noninstant emote twice because the release branch checks actual
`AsPlayer()` rather than cast origin. There is no `IsCreatureCast` guard at that
pin. BetterACE intentionally restricts release mana conversion, fizzle and costs
to `CastOrigin::Player`; Monster and noninstant Emote casts retain their single
up-front base cost when enabled, including when that empties the pool. Pinned
GDLE also charges a player-emote at release when AIUsesMana disables admission
cost; the explicit-origin policy intentionally removes that charge too. The
oracle records this case; connected owner comparisons cover enabled mana. This correction is
recorded as `gdle-player-emote-double-mana` in `docs/divergences.toml`.
`oracle/creature_mana.py` compiles the original admission method and release
resource prefix into 1,512 discrepancy vectors; the callback regression compares
the normal-NPC and player-emote boundary rows. It stubs spell validity, skill,
components and generated mana cost; it does not qualify those formulas or full
spell effects. `tests/magic_callbacks.rs` separately exercises accepted bodies
and authoritative motion callbacks for NPCs, player emotes and ordinary player
casts. Client testing remains deferred.

Ordinary region/generated removal now retires an idle NPC script only after its
actual body removal and after source continuations, journals, held inventory and
outward NPC evidence drain. Detached DeleteSelf archives remain owned separately.
New Use/hand-in/signal admissions respect a source inventory hold, so a pending
unload cannot acquire a new script obligation after freezing its item forest.

NPC Motion completes the authored row once. The following Ready transition
has its own callback. The simulation keeps the actor and exact motion tokens
until late visual hooks and the return finish, including cancellation if the
region goes dormant. This leaves other interactions under their own owners.
The native NPC movement test checks retirement after the return callback.

[ACE Creature.Die](https://github.com/ACEmulator/ACE/blob/47edade3bd3f6044b676d4eb877c4965c7eda62b/Source/ACE.Server/WorldObjects/Creature_Death.cs#L114-L137)
stops movement, starts Dead and then invokes death emotes. An earlier action
can still deliver its completion while BetterACE processes death. The NPC
service requires the retained callback and proposal before adopting the row.
If death already owns the transition, it leaves Dead in place. The world
regression `late_npc_completion_preserves_the_death_chain_and_rejects_stale_owners`
checks the callback with a synthetic motion sequence.

### Kill and NPC reward ownership

Pinned ACE `Creature_Death.OnDeath_GrantXP` applies the same damage fraction to
Int146 XP and Int332 luminance, rounding each separately. The shared reward
path applies the highest-power TrinketXPRaising modifier and the kill-only
Int234 bonus before splitting either reward. The rates are the default 1.0.
Sources are `Player_Xp.GetXPAndLuminanceModifier`,
`EnchantmentManager.GetXPBonus`, `Player_Luminance` and
`Fellowship.SplitLuminance/WithinRange` at the revision in
`docs/baselines.toml`. Luminance divides by the full fellowship count before
eligibility. With the default radar policy, the server checks accepted cell
visibility and the source player's 25m indoor or 75m outdoor range. This
approximates ACE's visible-object list and excludes client camera claims.

XP shares feed the pinned GDLE allegiance ledger. Luminance never passes to
patrons. A single reserved ticket joins the source, fellows, patrons, loot and
luminance before adoption. The legacy synthetic path without a social level
table remains XP-only. The owner tests under `kernel/allegiances/tests/rewards.rs`
exercise mixed damage, fellowship shares, direct and indirect pass-up, zero-XP
kills, suppressed rewards and tampered receipts. NPC SetInt64Stat, AwardLuminance,
SpendLuminance and InqInt64Stat read or mutate the progression balance via
exact receipts. The source is pinned ACE `EmoteManager.cs`. See
`tests/native_npc/luminance.rs` for the entitlement and spend sequence.


Pinned ACE DeveloperCommands.HandleAddTitle and HandleAddAllTitles target
the issuing Developer. `kernel/staff_spells/titles.rs` checks reservation
isolation between title and spell books, duplicate grants, invalid IDs,
forged receipts, rollback and a single aggregate revision for all titles.

`magic/physical_proc_tests.rs` checks that spell duration uses the caster's
Int238 for player enchantments and fellowship buffs, excludes equipment,
weapon procs and projectile DoTs and leaves definitions unchanged. The
same test module checks Int338 at melee, missile and magic surge thresholds.
Sources are ACE EnchantmentManager.Add and BuildEntry, and Aetheria.CalcProcRate.
BetterACE retains its existing GDLE slot probabilities and duplicate handling
and adds the ACE luminance increment for each equipped sigil.

Pinned ACE `Spell.TryBurnComponents` samples each formula entry with the
spell's loss, component destruction modifier and capped power-to-skill ratio.
`Player_Magic.TryBurnComponents` keeps safe burning separate from requiring
components. Optional casts spend only owned, eligible stacks. Required casts
reserve all formula entries, including repetitions, even on zero burns.
`kernel/magic_components_tests.rs` covers failed reservations, protected
components, partial optional stock and duplicate receipts. Only an actual
reserved debit enters the runtime save queue. The simulation applies the
mana and stack changes together on a matching receipt.

### NPC audiences and fellowship actions

At ACE 47edade3, see `WorldObjects/Managers/EmoteManager.cs` for Act, World,
Admin, FellowTell, FellowBroadcast, LockFellow and the fellowship quest actions.
The simulation resolves the audience when draining a notification. Runtime
delivery checks the admitted session, with bounded fanout across polls. See
`kernel/allegiances/tests/rewards.rs` for recipient filters and group actions,
and runtime `game_runtime/npc/notifications.rs` for message vectors.

StampFellowQuest and UpdateFellowQuest change the current group's transient
registry. InqFellowQuest reads that same registry for every member. The registry
expires with the group. Repeated locks update the named sequence and timestamp,
close recruitment and clear prior departures. Lock refreshes coalesce by group
under pressure. See ACE `Entity/Fellowship.cs` and
`Network/Structure/FellowshipLockData.cs`. BetterACE announces ten minutes to
match the enforced 600-second rejoin window. The upstream text says fifteen.
The replication test `whole_fellowship_batch_preserves_event_sequence_on_pressure`
checks the channel event and roster bytes together. Live retail replay is pending.

`kernel/idle_stop.rs` retains one bounded trace per recently moving
player. Only admitted manual movement can start a trace. Reconciliation
uses the character binding, cell and teleport epoch. It waits through the
release of a slide and abandons an idle countdown when another action
takes over. See `tests/player_admission/idle_stop.rs`.

## Inventory expiry

ACE `47edade3` checks inventory and worn lifespans in `Container_Tick.cs` and
`Creature_Tick.cs`. A trusted UTC deadline and the stored item revision enter
the inventory command lane. The owner rechecks the live character binding
and placement. A spent stack and its reindexed neighbors wait for one exact
receipt. The equipment transaction removes a worn stack and its effects in
one receipt, even with a full pack. Other gear remains reserved until commit
or rejection. Busy items and active devices retain their holds. Carried bags
must be empty. The [ground transaction](../../../docs/ground-items.md#ground-decay)
reserves a dropped tree against pickup and region unload before retirement.

See `tests/inventory_commands/lifespan.rs` for stale proposals, rejection,
retries and slot changes. The full-pack test in
`src/inventory/equipment_operation/tests.rs` checks rollback and exact receipts.
The opt-in runtime test
`equipped_lifespan_expires_wand_and_retires_passive_spell` uses a private
starter wand fixture with Strength Self I and an explicit UTC clock. It
checks removal in one item revision with no transient placement event.

## Item activation

- [Contract and item creation gems](../../../docs/item-use-triggers.md)
  reserve the source and resulting changes until the save completes.
  `tests/redeem_items.rs` covers failed receipts and duplicate requests.
- [Equipment recipes](../../../docs/equipment-recipes.md) reserve the target
  and tool. The motion owner drains the return to Ready even on logout.
- [Mounted items](../../../docs/house-finder-and-activation.md#mounted-emotes)
  check the visitor and hook before selecting the quest or skill branch.
  An instant cast claims one outcome and releases its temporary caster
  after completion so the region can unload.
