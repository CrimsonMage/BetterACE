# Implementation status

This file records verified capability, not the architecture's intended outcome.

| Milestone | Status |
|---|---|
| A: workspace and governance | Implemented: inventoried workspace, thin roots, dependency/size checks and CI |
| B: protocol, assets, storage and content foundations | In progress |
| C: two stock clients in an authoritative world | Not implemented |
| D: full failure/performance acceptance | Not verified |

The crate inventory uses `scaffolded`, `foundation`, and `implemented` to distinguish declared ownership, partial working foundations, and a completed stated crate scope. Protocol compatibility is assessed separately; no whole-server parity is claimed.

## Entered player actions

The [action ledger](action-coverage.toml) tracks every GameActionType and the
source of each registered ACE handler. The [gameplay tracker](gameplay-gap-tracker.md)
separates observed behavior from remaining work.

* [Player commands](player-commands.md) include both chat prefixes and optional
  character settings. [Chess](chess.md) supports human or computer opponents.
* [Housing](housing-containers.md) supports guest and storage permissions,
  mounting items and selected hidden hook uses, including read-only book pages.
* [Salvaging](salvage.md) and removing a known spell use durable transactions.
  Allegiance chat boots send the reason only to the affected online character
  after the permission change commits.
* Age and birth replies are private. The server accepts the four-byte target
  documented in the [client fixtures](../crates/network/bace-wire/tests/age_query.rs).
  The pinned ACE handlers read an unused String16L instead. Birth timestamps
  display in UTC for consistency with the saved date. ACE uses host local time.
  Saves without a usable timestamp fall back to the saved date when available.

## Combat modifiers

BetterACE uses ACE Armor Rending and Cleaving percentages inside GDLE's
armor calculation. See the [armor review](shield-and-armor-review.md)
for the skill thresholds, item text and proposed Shield changes. The
[probability curves](combat-probabilities.md) cover diminishing returns
above 99.9% evasion, spell resistance and component conservation.

## SQLite storage

Fresh BetterACE installations initialize a local SQLite database by default.
The production adapter uses WAL, full synchronous commits, a reserved save
writer, and a file lock backed by a durable world-execution epoch. Existing
PostgreSQL operators supply their own data conversion. The PostgreSQL results
in earlier implementation checkpoints record validation of that former backend.

Physical and spell projectiles can reuse exclusive 32-bit aliases after a
three-hour quarantine and exposed-session drain. Each new flight gets a
fresh transient GUID and persisted client instance sequence. Durable aliases
remain pinned. The synthetic lifecycle tests cover repeated reuse, stale
work, pressure and restart. They do not establish unlimited shard lifetime.

## Recipe, combat and player-state checks

The pinned release has 44,755 cookbook records for 44,745 distinct pairs.
The runtime catalog uses the first mapping by primary key and checks all
recipe joins. The live adapter handles tinkering, imbues and 315 Fletching
recipes that produce ammunition. The two oversized barbed bundles use four
stacks each so that every stack fits the template and can reload. See
`tests/crafting/ammunition.rs` and runtime `tests/crafting_saves.rs`.
Other result creation remains unsupported.
The Prismatic wield checks use the resulting item's own skill requirements.
Deadly Prismatic arrows, quarrels and atlatl darts require specialized
Fletching, 375 base Fletching and 300 base Missile Weapons. See the runtime
catalog test `complete_recipe_tables` and simulation `reservation_tests`.

The runtime `drain_spells` test joins all 149 transfer definitions with the
approved DAT. The native path uses GDLE `DoTransferSpell` with signed loss,
player natural resistance and live enchanted qualities. Simulation
`magic_drains` exercises player and monster casts. Physical combat uses
the equipped weapon's speed, attack, defense and damage variance. A bounded
`ItemManaQueryOutcome` supplies the item revision and both item and wielder
modifiers for owned weapon appraisal. See `bace-combat/tests/physical_refresh.rs`
and `bace-runtime/src/game_runtime/appraisal/weapon.rs`.

Staff can grant titles to themselves with `@addtitle` and `@addalltitles`.
Earned titles can be selected or cleared. Forged selections cannot grant a
title. Kill XP, patron pass-up and eligible luminance share a committed
reward operation. `ExperienceEvent.available_luminance` can advance even
when XP is capped. Fellowship luminance range uses accepted cell visibility
and the earner’s radar distance. Pending entry, dormancy and portal transit
exclude peers after division by the full fellowship size. See simulation `kernel/allegiances/tests/rewards.rs`,
`tests/native_npc/luminance.rs` and runtime `game_runtime/progression/tests/titles.rs`.

The staff commands `@grantxp` and `@grantluminance` require a durable receipt
and use an online target. Neither grant passes up to a patron. Locked and
full luminance accounts reject a grant. See pinned ACE
`DeveloperCommands.HandleGrantLuminance` and the simulation staff reward tests.

Developer commands `@pk` and `@pktimer` act on the authenticated character.
PKLite is temporary. A PK death uses a committed respite before return to PK.
Pinned ACE `AdminCommands.HandlePk` and `DeveloperCommands.HandlePKTimer`
supply command behavior. See `staff_game_dispatch.rs` and simulation
`kernel/player_death/staff_pk/tests.rs`. Player-initiated EnterPKLite and PK
altars use authoritative motion and committed changes. Pinned ACE
`GameActionEnterPkLite`, `Player.HandleActionEnterPkLite` and `PKModifier.ActOnUse`
supply the behavior. BetterACE rejects obstructed altar repositioning.
See `game_runtime/recalls/bindings/tests/pk.rs` for UDP entry and altar 854.

### Recovery, casting and spawning

ACE `Creature_Vitals.VitalHeartBeat` supplies the recovery rates. Health and
stamina recover at twice the standing rate while crouching or kneeling, 2.5
times while sitting and three times while lying down. BetterACE includes
the sustained KneelState and Sit variants. Only the server's accepted rest
cycle counts. The one-shot kneel emote gives no bonus. Faster Regeneration
adds a sleeping multiplier of two or three at ranks one or two, including
mana. See `bace-character/tests/vital_regeneration.rs`, simulation
`tests/player_admission/stamina_recovery.rs` and runtime
`game_runtime/tests/entered/rest.rs`.

The indexed retail `CMotionInterp` and `RawMotionState` in pack 08
confirm the command and jump restrictions. A direct jump from crouch,
sit or sleep leaves stamina and pose unchanged. A player in those poses
has 40%, 30% or 20% of normal physical defense respectively. Peace mode
disables weapon modifiers and shield absorption. A physical shield covers
the forward half including both sides. A spell shield checks the incoming
projectile's bearing in melee mode. See simulation `tests/physical/shield.rs`
and `src/magic/damage_refresh_tests.rs`.

The client sends a target, attack height and power with a melee request.
The server owns hand choice. See indexed `ClientCombatSystem.cpp` in
pack 09 and `CM_Combat.cpp` in pack 07. A targeted item activation uses
`CM_Inventory::Event_UseWithTargetEvent`, a different action from a spellbook
cast. ACE `Player_Magic` charges the activating item's mana even when the
caster has enough personal mana. BetterACE supports targeted caster items
when both the source and native spell specify a creature target and verified
motion assets are present. Release requires the exact inventory and mana
receipt. Incompatible target masks and unpreparable spells fail before
payment. See simulation `kernel/item_activation/tests.rs` and runtime
`tests/item_activation.rs` and `tests/magic_saves.rs`. Learned spells,
item procs and passive equipment mana ticks have separate payment rules.

The accepted release covers 41 XP augmentation device types and 95
luminance increments across 11 properties. The pack has no purchases for
Int337, Int341 or Int345. See runtime `game_runtime/skill_devices/tests`
and simulation `tests/native_npc/luminance.rs`.

The mana-cost fixtures cover 144 compiled ACE cases. Monster selection
retains authored probabilities, including the chance of an unsupported
cast. Runtime `tests/monster_magic.rs` prepares all 1,140 eligible
monster spell IDs. Spells 1836, 3931 and 4096 use the authored projectile
limit in ACE traversal order. Spell 5370 uses ACE’s zero-duration enchantment.
Component debits use the caster's own available inventory. Optional
component policy can still burn held stock. See simulation
`tests/magic_extended.rs` and runtime `game_runtime/magic/resources.rs`
for the reservation, saved count checks and consumption notice.

Movement corrections use pinned GDLEnhanced distance thresholds while
server physics validates the path. Jump extent must be finite and in
[0, 1]. The server computes takeoff speed and tests for contact, even when
indexed retail `JumpPack` or `AutonomousPositionPack` fields disagree.
On a grounded server body, a vertical discrepancy exceeding two metres
plus the horizontal discrepancy also requests a correction. This BetterACE
rule preserves room for slope prediction and leaves airborne comparisons
on the ordinary distance thresholds. See runtime `game_runtime/movement/tests.rs`.
These tolerances only affect delivery of a correction. Each comparison
starts from the server's accepted pose. Walking off a ledge also starts
a fall, even with no jump request. The physics regression in
`tests/geometry_movement.rs` keeps reporting the height of the upper
platform until the body lands four metres below it.
The authenticated UDP regression processes 21 successive height reports
in 10 cm increments. Each carries a different heading that must appear in
the accepted view. The player stays on the floor throughout.

A local retail client with Decal reached Holtburg through
`@sudo telepoi Holtburg`. A reported walkable position at Z 98.005
triggered a correction to the accepted floor at Z 94.005, confirmed by
client readback. Two timed runs from the same point gave about 12.5 m
of server travel normally and 12.1 m with a client speed multiplier of
1.5. The latter client displayed 19.7 m. These are manual observations
with keyboard and tick timing variation. Horizontal prediction can
remain visibly ahead inside the correction thresholds.

After three quiet seconds the server can [reconcile a grounded stop](player-physics.md#idle-stop-reconciliation)
if the drift is at least 0.5 m and below 5 m and recent manual movement
explains it. Physics checks the entire path and each step on the same
level floor. Reports alone cannot start or repeat a correction.

Casting checks displacement across cell boundaries. Running into a cast
stops the run. Fresh movement can interrupt the visible pose during a
rootless gesture. Each new gesture stops the drive. The server still
checks the six-metre displacement limit and blocks jumps during casting.
Translation cancels a pending attack. Turning alone keeps its target.
See simulation `tests/player_admission/{flight,attack_locomotion,magic_locomotion}.rs`
and runtime `game_runtime/tests/entered/flight.rs`. Full horizontal
rings sweep adjoining sectors from the caster through the advancing front,
with obstruction checks and one hit per target incarnation per cast.
See the [casting sources and tests](../crates/gameplay/bace-magic/README.md#casting-across-cells-and-ordered-turns) and
simulation `tests/magic_motion.rs` and `tests/magic_rings.rs`.

The staff teleport worker resolves named destinations from the accepted
pack. Pinned ACE `AdminCommands.HandleTeleportPoi` uses the POI template's
destination. The approved pack maps Holtburg through row 72 to WCID
42820, cell `0xA9B40019`. The UDP tests in `game_runtime/staff/tests.rs`
check durable placement, release from portal space and ground contact.
Successful staff travel adds a private type 0 message and an Audit channel
4 broadcast after placement. This extends ACE feedback to self travel.
The simulation tests in `tests/staff/teleports.rs` cover pre-commit silence
and recipient filtering. See pinned `PlayerManager` and
`GameEventChannelBroadcast` for Audit routing and wire layout.

Dungeon travel follows `DeveloperCommands.HandleTeleDungeonBlock` and
`HandleTeleDungeonName`. As the pack has no dungeon-name index, BetterACE
searches portals in WCID order on a blocking worker with row and byte limits.

In a private retail session both `@sudo teleloc` and `@sudo telepoi Holtburg`
displayed a green confirmation and a pink Audit broadcast. `@sudo banlist`
returned the empty-list message. See the [command audit](staff-command-matrix.md)
for per-command evidence and unavailable routes.

A private retail test used a corpse with ten normal arrows and a split
of nine into the main bag. With Decal active the server rejected 16
additional requests as busy and four for invalid counts. After logout
and a new login the saved stacks still held nine and one. This checks
one specific sequence on a test fixture with modified loot.

In the same isolated world a second loot fixture supplied a Strength Other I
scroll. Taking it from the corpse and using it in the main pack opened the
spellbook with the learned spell. The saved player had spell 1 and the
scroll had a removed placement. The authenticated scroll tests cover reentry.

### Keys and stored keys

ACE `Key.HandleActionUseOnTarget` and `UnlockerHelper` govern type 22 keys.
BetterACE extends Bool 62 to locked doors and chests without codes. WCID
30258 has that flag and one use. WCID 25972 has three uses and requires
DecrepitTowerKey. The casino keyrings are multi-use type 22 keys. The
simulation holds the target while the item operation is pending. A failed
unlock preserves the key. Successful use decrements finite Structure and
Value or removes the spent item. The public Locked update uses the target's
property sequence. Lock state is transient and follows region activation.

Three isolated UDP sessions with the approved pack verified a single
public unlock and removal of the spent key. The Shimmering Skeleton Key
unlocked an uncoded Academy door with a fixture lock and the authored
Holtburg Pathwarden chest. The matching Pathwarden Key also unlocked that
chest. Run the cases in `game_runtime/tests/entered/healing/keys.rs`
individually because the game installs treasure tables once per process.

Chest support is limited to admitted physical roots. Unlocking leaves the
chest closed. Opening, looting, linked child chests and spawned child chests
require further work. See [the data audit](world-object-data-audit.md)
for the distinction between pack data and admission.

Storage rings are type 44 tools. ACE-World 0.9.295 supplies paired recipes
for 11 rings. Insertion spends one Structure and one matching key, with a
limit of 24 stored keys. Extraction uses tool 9295 and decrements NumKeys
without restoring wear. A ring at zero Structure can still yield its keys.
See `game_runtime/crafting/catalog/tests.rs` and simulation
`tests/crafting/keyrings.rs`.

Runtime `region_activation/startup/events.rs` loads 700 events from the
accepted release for generators and NPC actions. Generator tests cover
ordinary, real-time, day, night and event schedules, including pending
spawns when an event ends. Stock-client playback remains unverified.

## DDD login integration — 2026-10-09

The live authenticated roster path now queues CharacterList and ServerName in
one reliable UI batch, then DDD_Interrogation after that prefix is admitted.
A matching client iteration
response receives DDD_EndDDD; its reliable admission gates world entry.
Pinned ACE's `DDDHandler.DDD_EndDDD` ignores a client EndDDD when no BeginDDD
was sent. The stock-client echo after a matching interrogation now follows that
path without a boot or a second EndDDD response.
For region e74e, accepted content includes a placed nonattackable NPC with a
ready-only motion table and two invalid creature templates reached only by
future generator references. Pinned ACE's `Creature.IsNPC` and
`Monster.SetMonsterState` classify the placed NPC as noncombatant. Cold
preparation now admits it as a stationary collidable actor using its authored
ready animation; indirect invalid templates remain unavailable and fail at
spawn. The actual-DAT e74e replay checks that no placed root is held by an
NPC physical profile error. Full retail world-entry parity remains unverified.
The same approved e74e replay resolves source rows with a landblock-header
outdoor cell hint through the pinned GDLE-style outdoor coordinate mapping and
retains signed `-1` inventory capacity as zero usable slots. One authored
stationary portal is embedded in its supporting terrain; its initial placement
uses a bounded exception while its verified collision shape remains active.
Responses before interrogation admission remain retained. Missing or newer DAT iterations receive an
explicit AccountBoot while patching stays disabled by default. Opt-in patching
prepares exact Portal/Language metadata on blocking capacity, sends Begin and
bounded Data records, handles client End and world Cell requests, and retains
temporarily rejected reliable output with bounded retry backoff. Large outbound fragments wait for ACK
cache capacity. The admitted stock DATs passed a read-only full catalog proof;
Portal contains an 8,949,784-byte record. Cell requests intentionally use raw
uncompressed payloads, recorded in `docs/divergences.toml`.

Pinned ACE message vectors, DAT service tests and a synthetic 9 MiB transport
ACK regression pass. The composed synthetic UDP replay passed authenticated
login, roster and server-name ordering, DDD interrogation and matching End,
durable character creation, and entered-world visibility against an approved
pack and the admitted DATs. No stock game client has been run by the agent.
Stock-client login remains unqualified until the project owner repeats the
client test.

## Active implementation and validation — 2026-10-08

Client testing is explicitly deferred by the project owner. Server-side unit,
source-oracle, database, asset and architecture checks continue; no client
playability claim follows from those checks.
Initial-login portal materialization now waits for its exact accepted
ClientReady receipt. Readiness and the one-time Bool68 override are tied to the
entered character binding and cleared when that binding leaves the connection.
All 15 focused portal tests and strict targeted Clippy pass. BetterACE keeps the
override in the reliable materialization batch; pinned ACE can send it before a
landblock-delayed materialization, as recorded in the divergence register.

Current integration work adds immutable online player captures, operation-scoped
committed-before captures, and retained atomic player/region admission through the
simulation worker. Full output queues preserve rejected prepared owners and keep
physics ticking. Regional cold restoration now carries saved item forests,
registries and corpse deadlines into the same admission before generators run.

Corpse schema 4 stores the original source actor and simulation death operation.
Legacy migration preserves unknown identity instead of parsing opaque journal
keys. Expiry/unload retain the wrapper; PostgreSQL rejects changes to a persisted
corpse's death identity or deadline. Three schema tests and the real PostgreSQL
corpse transfer/migration test pass at this checkpoint.
The V5 access transition now admits the one-time V3/V4 migration that fills an
unknown source identity at a newer revision; later identity changes remain
rejected. The V5 codec regression and real PostgreSQL V3-to-V4 transfer test
pass. This repairs a full-workspace test failure found during integration.

The generator clock has 391 original ACE C# boundary vectors. Its constant-time
hour calculation preserves quarter-hour rounding. The source's maximum-time
expression is 1,073,741,824 seconds; its comment incorrectly says 1,073,741,828.
Two runtime clock tests pass. Player entry appearance, attachments, inventory order
and property visibility have original C# fixtures. The entry inventory discriminator
now preserves ACE's backpack-slot check and Container type 21. Full live routing
and service composition remain under active implementation.

Generated item forests now admit successful world roots with their complete
contents, discard failed root trees, and reject malformed parents before mutation.
Request-specific IDs and correlated placement refreshes preserve the original RNG
intent without requeueing behind unrelated requests. Retirement captures include
accepted physical poses and current enchantment rows for surviving slot-compacted
siblings. Twenty focused generator inventory tests pass; the original ACE
per-object Spawn loop generated 40 reference cases. Vendor stock now retains container descendants under the one vendor owner;
merges preserve the original contents and release the incoming tree. The original
ACE AddDefaultItem method supplies independent retained-tree fixtures. Mixed
creature/item treasure admission passes four focused tests. Vendor preparation
uses real creature assets and the source passive-NPC predicate; GamePiece remains
explicitly unsupported. Both actual-DAT generator admission tests pass.

The skill operation service retains one exact freeze through uncertain commits,
waits for routine-save barriers, and updates online baselines only after simulation
adopts the committed receipt. Its owner regression includes an unsaved UI change
alongside skill training. Actual DAT cold avatar preparation/admission has passed
without disabling geometry checks. These are focused checkpoints, not a final
workspace validation result.

The crafting operation service passes four connected owner tests: complete tinker
and salvage saves, unchanged-player item-only commits, queue-pressure retention,
exact retries through uncertain database outcomes, and cancellation before writes.
Captures preserve pending UI changes and item registries. Dirty item-only operations
release explicit player reservations without inventing player revisions or rewriting
unchanged player rows. Production crafting ingress/output composition is still work.
The cold avatar worker also passes actual-DAT preparation through accepted grounded
entry projection, including the wrapped durable login instance. This runs the
server's simulation and asset readers, not a client.

Live runtime ingress now routes authenticated UI edits, XP expenditure and skill
training through bounded per-session barriers. Training retains its durable random
operation identity across retry and reports success only after owner adoption and
baseline handoff. Primary progression output borrows the existing session counters.
Four controller regressions and six progression projection tests pass; 440 notices
match the original ACE C# training handler and skill names. Rank-up sound/chat
and plain skill-device routes were later connected in the paths documented
below. A reserved XP action now returns
an explicit pre-authorization retry outcome instead of blocking a later inventory
commit in the simulation queue; its same-sequence retry regression passes.

Shard commands now connect to the live adapter with source closed-world admission,
privileged admission while merely closed, bounded retained broadcast/host-audit
outputs, and actual player/region drain checks. Three adapter regressions pass.
Terminal network messages flush to the UDP socket before disconnect; the eight
loopback tests pass. This is transmission, not a remote delivery or save receipt.
Host log acknowledgments and final world-owner release remain explicit lifecycle
obligations; shard shutdown does not manufacture a completed-world proof.

Crafting spellbook freezes preserve existing probabilities and use ACE's 2.0
default only for newly added spells. Three frozen-save regressions pass, including
native script tinker-count reconciliation. Five original C# GetOrAddKnownSpell
vectors establish the existing/new-entry behavior. The active mutation scripts,
live crafting controller and full result projection remain under integration.

Portal durability now has four connected service regressions: exact retry bytes,
pre-write cancellation, duplicate-participant rejection and effect-before-receipt
channel ordering. The extended-save simulation test verifies both successful and
rejected recalls permit casting again and leave the actual stationary lifestone
and saved link unchanged. The live adapter retains bounded portal output with
exact acknowledgments; complete ingress and canonical visibility/packet handoff
remain unfinished. All seven recall input handlers have fourteen original C#
vectors and separate world-session/budget tests.

A new relational login counter increments atomically with the exact Loading→Online
lease transition. Two actual PostgreSQL regressions cover duplicate completion,
abort/reconnect, restart and exhaustion. Seven original ACE login/ushort-sequence
vectors verify the projection; exhausted signed counters reject admission before
state changes. Historical native characters begin a new counter history at migration
because earlier native saves did not retain ACE TotalLogins.

`serve` now starts the composed game runtime, while live routing, critical
save/lifecycle composition and shutdown ownership continue to be qualified.
The merged 2026-10-08 integration checkpoint (`7a15a7a`) passed workspace
formatting, strict all-target Clippy, all workspace tests and `xtask check`.
The 2026-10-08 continuation tree has separately passed formatting, strict
all-target workspace Clippy, `cargo test --workspace` and
`cargo xtask check` (52 crates, 1,999 Rust files). Its full workspace run
included the real PostgreSQL integration module and per-character imbue
statistics. The pinned ACE constructed-creature oracle regenerated all 256
cases byte-for-byte. Older test-count milestones below remain historical
records; neither checkpoint is a game-client qualification.

## Working foundations

| Area | Implemented evidence | Remaining boundary |
|---|---|---|
| Protocol | Pinned official C# golden vectors; full named opcode catalogs, character/property/DDD/movement/object/social codecs, bounded peer driver and paired UDP worker | Complete production lifecycle composition, remaining payload/action families, full replication and stock-client transcript qualification |
| Accounts | Bounded Argon2id workers; canonical SQLite accounts; race-safe optional auto-creation (default on); durable account-ban verdict/write/expiry and post-cookie ban response; generation-fenced account/session drain | Complete stock-client character flow, issuer-detach Audit recovery and production service composition |
| Assets | Bounded archive/outdoor readers plus full XPTable, SkillTable and CharGen readers; real portal tables prepared for 38 skills and 13 heritages | Motion/setup/animation/cell/BSP/environment decoders now have oracle and real-asset evidence; movement response, collision admission and portal traversal remain uncomposed |
| Physics/world | Single-owner synthetic motion/PvE/door orchestration plus source-backed GDLE BSP placement/contact queries | Authentic AC motion/physics and stock-client reconciliation; no SIMD conversion is qualified yet |
| Runtime | Dedicated simulation owner; bounded command/result delivery and kernel recovery; tested UDP-to-progression-to-primary-reply path; separate content/save adapters | Composed gameplay lifecycle, accepted/rejected action routing, projections, asset loading and save integration |
| Content | Typed full weenie property families; native TOML/binary round trips; immutable revisioned catalogs and indexes | Runtime instantiation/spawning and system-specific interpretation |
| Content Studio | Polished egui weenie editor, Rust EmoteScript, native loot profiles, DAT static model/palette/ClothingBase inspector, authoring helpers, safe TOML saves, legacy conversion and incremental mapped-pack builds | Full EmoteScript/client renderer parity, runtime loot/pack publication and non-Linux SQL staging; Windows/macOS validation outstanding |
| Imports | Checked ACE Entity/Lifestoned JSON; isolated MariaDB execution of unchanged weenie SQL, all 24 weenie/property tables, count/hash manifest | Complete pinned release now converts without table loss; runtime interpretation/admission of all systems remains unfinished |
| Storage | Binary aggregate SQLite schema, migrations, revision CAS, atomic/idempotent operations, durable candidate journal and quarantine | Frozen player/item/corpse/housing schemas, identity/ownership constraints and fenced transactions now exist; full gameplay mutation integration remains unfinished |
| Live content | Direct candidate insert and reviewed host inbox share a trigger journal; mixed typed world/weenie/profile/ClothingBase deltas, explicit tombstones, bounded validation, durable accepted heads and atomic mapped generation delivery. Accepted delta keys schedule affected occupied regions; owner-fenced plain static add/remove and visibility retirement preserve old actors and durable trees. Same-profile generators can issue future intents at the new revision. | Complex NPC/generator root migration, structural generator-profile edits, existing-actor replacement and ClothingBase appearance refresh remain held. Approved-DAT occupied-client add/remove replay is not yet qualified; pack acceptance alone is not gameplay. |
| Save fairness | Dedicated OS thread/current-thread runtime, reserved writer connection, dirty-age preservation, bounded critical bursts and alternating routine/offline queues | Composition with gameplay ownership and logout; production health export/load qualification |
| Mapped packs | Streaming immutable `.bace` compiler, bounded authenticated indexes, lazy payload integrity checks, base/delta lookup, tombstones, restartable manifests; SQLite accepted-generation transaction | Complete-world aggregate compiler, bounded pack-I/O/region preparation and compaction now exist; world adoption, runtime publication and reader-safe reclamation remain uncomposed |
| Offline ownership | SQLite epoch fencing, login/logout CAS and idempotent offline cached-XP receipts | Full allegiance calculation, online XP routing, restart lease takeover and owned multi-character transactions |
| Host console | Authenticated loopback dashboard, reviewed TOML inbox with exact add/replace/remove preview and confirmation, bounded logs and reusable supervisor/child drain protocol | Gameplay drain composition; Windows private-ACL provisioning and platform qualification |
| Clothing | Native ClothingBase editor, bounded legacy mod JSON import/export, multi-part/texture/palette merges, supplied-DAT previews and a versioned pack record accepted through reviewed inbox | Runtime equipped-layer composition, game-world override lookup and observer appearance refresh remain unintegrated |

`bace-server serve` starts the composed game child when its accepted pack, database and approved assets are available. `check`, `exercise`, and `content-worker` remain usable tools. The host console reports the child’s actual preparation, running and drain states. Server-side admission and gameplay paths are connected but do not establish stock-client playability or complete parity. See `host-console.md`, `pack-format.md` and `persistence.md` for foundation boundaries.

## Next implementation sequence

1. Port and oracle-test AC motion tables, setup/cell/BSP/portal assets and authoritative movement. Retain scalar reference arithmetic; qualify SIMD only after profiling and the gates in `physics-math.md`.
2. Complete reliable UDP/session orchestration and stock-client login, character creation/selection and world-entry messages, with pinned transcript fixtures.
3. Implement character/spawning/interaction/replication slices and integrate catalog generation swaps on the simulation owner. Add frozen character save DTOs, dirty tracking, valuable-operation reservation and bounded shutdown drain.
4. Convert the remaining official-world systems before accepting the complete pinned dump. Run two actual stock clients through outdoors, dungeon, jump, portal, nearby-player visibility, reconnect and live new-weenie spawn scenarios.
5. Run paced ten-minute mixed-load and failure acceptance, including delayed/failed saves, packet loss/reordering, malformed packets, forged movement and late content. Compare measured memory, CPU, storage size and query/save costs with equivalent ACE workloads.

These remain implementation work, not merely missing test runs. Current synthetic benchmarks do not establish these milestones. See `validation.md` for the checks actually performed.


## Networking expansion evidence

`docs/network-coverage.toml` inventories immutable official network sources and
compiled codec dependencies with SHA-256/Git-blob provenance, ownership and
explicit unsupported/foundation statuses. `cargo xtask check` checks its structure;
`tools/bace-compat/oracle/network_inventory.py --check --source <pin-directory>`
checks coverage against the official Git tree. Identifier coverage is separate
from payload, dispatch, gameplay and stock-client compatibility.

The independent C# oracles now cover named catalogs, selected messages, movement
conditional layouts and queue/retransmit behavior. Character and quest harnesses
exercise thousands of synthetic scenarios using verbatim pinned methods. Runtime
loopback tests cover handshake recovery, pre-cookie rejection, reliable delivery,
duplicate-account drain, bounded authentication and DAT-worker result retention.
None of these tests establishes a playable shard.

The requested full networking/full gameplay scope is **not complete**. Remaining
work includes remaining appraisal/combat/magic payload families and complete gameplay-backed object/social handling,
remaining action handlers, production character/save schemas, authoritative AC
asset/world composition, complete replication and all gameplay-owner milestones
in `docs/gameplay-parity.toml`. `serve` runs the composed server-side path without
a stock-client qualification claim. The supplied divergence
register is tracked in `docs/divergences.toml`; reports from another ACE revision
are leads to validate, not automatic changes to BACE's pinned authority.


## BetterACE continuation

The repository/project display name is now **BetterACE**. The `bace-` package and
executable prefixes, `BACE_*` environment variables and `.bace` format remain stable.

Full object creation/update/appearance/physics/game-data codecs and Turbine/social
codecs now have pinned C# vectors. XP, skill and character-generation DAT tables
have independent decoders and actual-asset validation. Character training and
specialization preserve authoritative metadata and reject unsupported augmentations.
The primary progression request/result path is connected in a real UDP integration
test with a synthetic world. It does not establish stock-client world readiness,
complete rank-up side effects, geometry, object visibility or gameplay parity.
Accepted rank changes now freeze an authoritative base/maximum view in simulation;
the private RaiseTrait sound, Advancement chat and max-rank WeddingBliss observer
effect have a source-derived bounded projector. Math-only character fixtures lack
the prepared inputs for those effects, and the live path retains such a missing
rank view as an output error. Ranked Endurance now also freezes the full Health
follow-up from accepted character values and World current after max refresh.
The progression projector reserves XP, Attribute and Vital counters atomically;
runtime places Health after the rank sound/chat in one retained ordered batch.
Focused source-order, admitted-player, replication and same-V6 binary-save
regressions pass. Optional run-rate hooks and complete stock-client transcript
qualification remain open.
Skill alteration and augmentation Use now carry source generic activation
requirements into the simulation for checking on both the initial quote and
confirmed operation. Authored SharedCooldown/positive CooldownDuration now use
an exact registry before/after receipt in the same durable skill/item operation;
confirmed completion projects the private cooldown enchantment. Activation
targets, emotes and additional responses still require an owning transaction
and remain gated.


Inventory/trade/vendor wire requests and event/listing payloads now have explicit
bounded codecs and pinned fixtures. They do not implement item ownership, trade
transactions, vendor pricing or durable success policy. Turbine framing preserves
the pinned +8 length arithmetic and ByName response dispatch; oversized lossy
UTF-16 prefixes are rejected with documented hardening tests.


## Whole-world PvE expansion — implementation checkpoint

The requested complete playable milestone is **not yet achieved**. `serve` now
opens the accepted world pack and verified assets, starts the game runtime and
reports actual service state. The separate `check` command reports remaining
stock-client readiness evidence.

- **World on disk:** the complete pinned release converts to one aggregate base
  containing 43,913 weenies, 915,050 typed source rows, 38,152 regional indexes and
  14,862 parent-instance link indexes plus native table records: 1,011,980 records
  in the current private compiler output. PostgreSQL contains only
  accepted pack manifest/publication metadata, not a bulk copy of these world rows.
  One base plus at most two active deltas is enforced by codec and runtime APIs.
- **Preparation:** a separate bounded worker can load Holtburg's 25 authored
  instances and one encounter from mapped regional indexes, sharing templates.
  Required missing templates reject the preparation atomically. Data preparation
  does not grant collision admission or create an authoritative actor.
- **Persistence:** player/name/account identity, starting gear, relational item
  locations, housing ownership and frozen player/item/corpse/house schemas exist.
  Offline writes share login fences. Inventory/house operations have stable durable
  receipts and CAS; character creation records a durable receipt too. World-owner
  locking and explicit restart fencing preserve the last durable state.
- **Network/lifecycle:** source-backed PlayerDescription, combat and character
  lifecycle packets; ordered per-queue login projection; mixed-queue atomic network
  admission; authenticated roster/prepared creation/load/admit/abort/logout APIs;
  bounded combat outputs and shutdown recovery. These are integrated test paths,
  not a production session loop or a claim that the stock client entered the world.
- **Gameplay:** source-backed skill checks, contributor reward calculations,
  create-list selection and vendor pricing; bounded NPC script/spawn/transfer
  foundations; synthetic-authority melee with timed hooks and damage/death outcomes;
  a humanoid character factory with explicit prepared assets. Full physical damage,
  native NPC scripts/services, generated death treasure and real-world composition
  must still be distinguished from these foundations.

Remaining playable gates include authentic AC movement/collision and reconciliation,
wire/DAT/content creation preparation, full entity/possession projections, runtime
session orchestration, autonomous world population, complete service NPC and required
magic behavior, and production gameplay-backed save/drain/hot-publication composition. The
local world artifacts and database do not make those missing implementations pass.
The divergence register remains active, especially melee #2–10/#37/#50,
interaction/appraisal #17–19/#28/#41–44, Town Crier #57, lifestone aliasing and the
teleport visibility race. Preserve source uncertainty when reviewing these cases.


The GDLE authority extension now includes server-stamped door animation requests,
separate physical solidity, occupied-close retries and NPC collision-triggered use;
client contact/open-state claims do not control those transitions. Monster pursuit
uses authoritative target/home/chase checks. These are connected synthetic-world
regressions. The scalar GDLE BSP slice separately validates placement/contact and
radius-subdivision observations against compiled source and actual dungeon inputs;
it is not a complete slide/step/portal solver or accepted-position producer.

Bounded frozen possession loading and routine owned-aggregate batches now protect
online/offline players, items and housing without rewriting clean ancestor snapshots.
They share the save worker's reserved age/deadline service. All registered player and
house writes also check embedded identity against relational ownership before any
batch mutation. World activation validates complete derived-index membership so a
reindex cannot silently hide source objects.

## Native loot, isolated rares and durability expansion (2026-10-07)

The native gameplay data path now includes bounded nested loot tables, item
mutation subtables, explicit rare profiles, isolated character rare streams and
frozen death proposals. `native-loot-and-rares.md` documents authoring, evidence
policy and operation boundaries. Ordinary loot uses event-local randomness;
character rare ordinals/timers persist with player saves. No uncertain retail
rare probability is enabled by default.

`freeze_native_death` builds an atomic corpse/item/player placement operation.
Real PostgreSQL tests cover stale-CAS rollback, exact-request replay, rare-state
advance, generated mutations and preservation of later save supplements. Native
profile publication uses the same durable journal for tooling and SQL inserts,
checks referenced templates, preserves rejected heads, and compacts before a
fourth active pack. Mixed weenie/profile transactions and reviewed world-row
changes publish as one accepted generation or are rejected together.

Simulation-worker channels now retain NPC proposals/notifications, cast results,
magic effects, inventory and housing proposals across bounded-output pressure and
shutdown recovery. This is transport between owners, not a durability receipt.
New subsystem implementations and source fixtures do not establish stock-client
readiness. Authentic world admission/movement, complete stock-client
service qualification, all magic families and all NPC service effects remain
unfinished; only tested, connected owner effects count as implemented.


Character features (2026-10-07): skill train/spec/lower/reset and supported skill
augmentations use immutable proposals and exact durable receipts. All four equipped
wield requirements are rechecked before lowering. DAT taboo preparation and opaque
name approvals reject lowercase initial characters, normalize all-uppercase single
words, and enforce prepared creature/taboo exclusions. Per-character UI includes
both masks, shortcuts, eight spell bars, filters, desired components and the opaque
layout blob. Frozen schema3 and explicit migrations retain player/item/corpse/house
enchantment entries; active timers dirty the owning aggregate and offline transfer
suspends them. Real PostgreSQL tests cover retry, fences and downgrade rejection.

Tinkering uses source-derived chances with owner-directed exact 33%/38% imbue caps,
independent character/operation streams and skill scaling. GDLE salvage rejects
stacks intact and preserves every output bag and unsuitable input ID. Numerical
oracles and a predeclared per-player 1.28-million-trial statistical regression cover
these policies. Unsupported recipe scripts/result-creation families still reject
preparation. These are implemented subsystem and adapter paths, not a claim that
stock clients can complete world entry or that every ACE gameplay family is complete.

| Gameplay addition | Tested implementation | Explicit remaining work |
|---|---|---|
| Magic | GDLE cast-control vectors; per-actor saved recovery; Life-projectile source drains and launch-time lead; direct vitals, projectiles/rings, registry/periodic and server-origin effects; World-owned motion completion in connected chain tests | Actual motion-table factory and stock-client qualification, stalled-server clock parity, full gear/critical/resistance and enchantment stat propagation, target masks, arc/strike trajectories and complete service composition remain unfinished |
| Native NPC emotes | ACE timeline/branch scheduling fixtures; property/quest/XP/luminance and character-service proposals; atomic PostgreSQL effect/checkpoint stages; exact receipt and recovery-readiness gates | Every named owner service, full sharing/allegiance/item-XP/vitae stages, hand-in routing and production continuation recovery remain incomplete; queued XP is being connected at its source-defined admission and recipient stages |
| Inventory and housing | Placement proposals, container/equipment/stack rules, atomic PostgreSQL transfers, retained-content eviction, stale-access fences, and latest-schema-preserving freeze/load adapters | Static house/hook/storage associations, allegiance-derived access, prepared currency change and stock-client packet/physical-world qualification remain incomplete |
| Rares and nested loot | Native editable graph/mutations, isolated persistent character streams, top-damage killer attribution, shared corpse and atomic XP/rare/item save/replay | Full retail treasure mutation tables and recovered numerical rare policy are not claimed; enabled rare profiles require explicit configuration |

The native-emote selector's compiled source fixture exposed a real Unicode
comparison mismatch: .NET ordinal-ignore-case does not fold dotless `ı` into ASCII
`I`. The selector was corrected while retaining the oracle's expected vectors.

## ACE generator implementation (2026-10-07)

The generator domain now follows the pinned ACE profile, queue, count, destination,
notification and lifecycle rules with explicit simulation time and isolated RNG.
Region preparation uses actual DAT geometry and source links/encounters; admission
preflights geometry, actors and owner metadata together. Missing assets remain
held. Defined time has no active source implementation, and normal NPC death uses
the source destruction notification after its death lifecycle. These source quirks
are retained rather than replaced with inferred policies.

Prepared death and wielded treasure now use the original ACE selection tables,
mutation scripts and spell/material/item families, with complete immutable item
properties carried into the existing corpse transaction. Numerical evidence is
recorded in the loot and spawning crate oracle directories. This does not establish
an otherwise unknown retail rare probability; those rates remain configured under
the owner's rare evidence policy.
The literal ACE tables, enum/spell indexes and mutation scripts now compile from
TOML into accepted `.bace` namespace 52. The game child selects one immutable
table set at startup and fails if the record is unavailable; table-set changes
require a graceful child restart. The supplied retail container summary is
compared in `retail-loot-gap-analysis.md`, with no drop-rate retuning claimed.

Transient generated inventory, nested contents and vendor stock have explicit
owner admission. First acquisition and later durable retirement use atomic,
revision-checked, world-epoch-fenced placement transactions. Exact request replay
resolves uncertain outcomes before the simulation releases reservations. This is
BetterACE durability hardening around source lifecycle semantics. Generator queues
and population themselves are transient and rebuild from accepted content.
The bounded cold recovery classifier holds persisted world trees retaining a
Generator IID6 for epoch-fenced retirement before fresh populations spawn. An
exact V4 construction companion exempts its contained Creature/Cow and child
item tree; the cold region owner validates and restores those saved identities,
then reconciles the current generator's profile occupancy before its first tick.
Malformed companions retain their original snapshots and block admission. The
classifier returns complete original snapshots on failure. Mixed transient
creature promotion and cold durable rehydration now have receipt and owner
paths; DAT-backed composed nested-creature admission/cold reload, vendor commerce,
crash-active pet restoration and GamePiece activity remain incomplete.
Fresh generated Creature/Cow acquisitions now select a dedicated bounded save
lane. PostgreSQL rejects a fresh V5 constructed root on ordinary placement,
then the world-epoch-fenced promotion operation validates the full committed
child forest, direct equipped members and nested death-roster parents before
committing an exact receipt. Two real PostgreSQL tests cover rollback, replay,
generic bypass rejection and wrong graph ownership; a runtime save-lane test
proves the generated-save helper selects that operation, and the live inventory
freeze path now selects it for transient constructed roots. A composed actor
transaction across that latter route remains untested. The frozen construction
companion preserves source equipment order, while the relational tree verifies
membership and parentage; it has no separate equip-pass ordinal column.
The continuation branch admits bounded recursive Creature/Cow-valued Contain
forests through one exact reserved-ID partition. Source-selected create-list,
DID32 and DID33 gear, equipment order, motions, spell assets, per-item origins,
death rosters and V4 construction companions stay with each nested creature
owner. Runtime freezing and PostgreSQL promotion distinguish outer physical
descendants from inner exclusive equipment ownership; cold simulation restore
retains both creature identities without reroll. Focused generator (12/12),
simulation, runtime and real PostgreSQL tests pass. A DAT-backed composed
bind/admission/cold-reload test remains outstanding, as do specialized
subclasses, nested generators and equipped Creature children. No creature is
restored as a generic item.
The constructed acquisition owner now reserves a whole transient nested
Creature/Cow subtree only for authenticated live Move after the existing
world approach, motion, range and current open-container generation checks.
The exact constructed promotion receipt marks its simulation owners durable
and excludes them from the old region's unload retirement; ordinary inventory
proposals still reject those roots. Focused graph, callback-view and receipt
tests pass. The approved real-DAT fixture qualifies creature motion, health
and body-part preparation, but does not exercise the composed bind/admit/save/
player cold-login transaction. Player logout and cold-login reconstruction of
acquired constructed owners remain held.

Committed split-to-wield output now selects the fresh equipped ID from the
exact proposal and verifies both source and created rows before private
publication and observer visibility. Two focused runtime output tests pass;
stock-client equipment playback remains deferred.
An approved-DAT and real-UDP entry regression now completes a starter wand
`GetAndWieldItem` transaction through PostgreSQL and the private `WieldObject`
event. Its 75 prepared avatar motions exposed a 64-entry admission cap that
silently retried as queue pressure; the bounded cap is now 128 and invalid
physical companions report retained failure. Shield skill is required only
when a shield is present, and one runtime-owned CharGen serves later appearance
changes across entered sessions. Retail client playback still needs observation.
The dequip equipment owner now checks the complete accepted direct-equipped
roster, each item's revision and location, before using thrown-weapon metadata
to select the authored combat stance. Omitted, duplicated and nested forged
slot metadata are rejected instead of changing the post-dequip mode.

The generator stash review found no missing generator implementation to restore:
stash `500c62799cde7f6bf6efbdbf9f181b7ad3f7e48a` contains 34 relevant files,
27 identical to the reviewed current versions and seven superseded by current
work. The stash was left intact. Existing geometry ownership was reused.
Full stock-client service composition, platform qualification and representative
performance testing remain separate readiness gates.

Generated creatures prepare source equipment in both equip passes, retain nested
inventory, and use the existing physical projectile owner for ranged attacks with
ACE's non-decrementing NPC ammunition. Death snapshots overlay accepted inventory
quantities and parentage, so transferred items cannot reappear from spawn-time
copies. Equipped enchantments enter the magic registry after the source 0.1-second
delay; teardown waits for registry reservations. Periodic/proc equipment effects
that need additional caster state are rejected during preparation. General combat
consumption of all aura modifiers remains incomplete; registry activation does
not establish complete enchanted-creature combat parity.

Cast sequencing checkpoint: the GDLE frame executor now has 2,400 compiled-original
C++ steps covering exact double-cursor bits, directional hooks and completion,
with the source float quantum preserved. The resolver now has original action/substate/queued-stop source cases; all
6,266 supplied-DAT spell entries / 13,538 selected gestures prepare with no
missing sequence. Connected tests cover rootless sliding, retained cancellation
links, Ready transitions and accepted-style fizzle ordering. These checks cover
animation preparation and the tested controls, not every spell effect. Runtime wall-time admission under
stalls is a separate unresolved source boundary, recorded in `divergences.toml`.
Server motion packet projection matches all 128 non-autonomous original ACE
state-layout fixtures and retains shared-object counters across output rejection.
None of this establishes complete stock-client casting parity.

Unreleased player schema4 preserves cast recovery and contracts. Accepted player
pose/vitals have dirty-age and stale-completion regressions; complete transfers
retain recovery and portal links. NPC save adapters commit one source-defined stage
and its continuation together, preserving earlier stages after later failure.
Workflow-only queued-XP admission changes no player snapshot. These tested adapters
still need the production save/lifecycle/service loop; they are not an assertion
that routine online saving or every offline continuation is fully composed.
The composed synthetic entry exposed two lifecycle ordering faults. Admission-time
friend events now wait for the exact entered receipt without consuming the event
or its output counters. Geometry-settled player spawn poses acquire a dirty
character revision before entry freeze, so the accepted changed pose can enter
the routine save owner. Failed NPC placement removes only the rejected roots'
prepared publications; successful roots keep their later Spawned handoff. The
world adapter leaves an idle, quiesced owner out of the shutdown worker queue
and counts an outstanding world operation during drain. The approved-DAT
creation, login, reliable UDP entry and graceful shutdown fixture passes.

Recall/portal integration checkpoint (2026-10-08): command recalls have bounded
cold preparation, destination geometry requests, source-timed authored motion and
canonical private notice projection. Original ACE handler prefixes provide 182
notice/admission vectors; original portal physics methods provide 80 state cases.
The existing real-DAT server test passed with combat-to-Marketplace motion
preparation. These fixtures exclude the complete delayed output transcript.
Portal and known-audience observer output now retain exact reliable admission
obligations, with an explicit generic-visibility fence and lifecycle transfer on
disconnect. The frozen checkpoint passes formatting, strict all-target workspace
clippy, all workspace tests (1,540 passed, 41 ignored), and the architecture check
(51 crates, 1,872 Rust files). Validation used Rust/Cargo 1.96.1, two build jobs,
and a separate target directory with debug information and incremental builds
disabled. Shared-target interference in the earlier run was eliminated; failures
were retained, diagnosed and repaired before this passing run. These results
qualify the frozen checkpoint, not concurrent newer changes in the live tree.
In particular, later spell/portal completion composition remains outside this
checkpoint's integration evidence.

The full run includes the 32-character, four-scenario imbue statistics regression.
The recall, portal-state, binding and NoCorpse original-source fixtures regenerated
byte-for-byte; their method inputs were checked against the pinned ACE git objects.
Binding's 480 cases qualify the existing eligibility/position/stamina subset, not
live binding-object Use. NoCorpse's 108 cases and constructed restoration's 256
cases remain evidence for implementation still to be completed.

Validation also exposed a player-owned creature/emote cast paying mana twice.
The explicit-origin correction is documented in `divergences.toml` as
`gdle-player-emote-double-mana`; it is intentionally different from that GDLE edge
case under BASE-01. The original C++ oracle retains 1,512 upstream cases, including
the double debit; connected tests separately verify the chosen one-charge
behavior, full-pool prepayment, and ordinary player release costs. None of these
checks involved a game client.

The approved gameplay plan remains incomplete. In particular, complete
constructed-creature promotion and remaining generator subtypes, unmodified
authored-region allegiance bindstone qualification, remaining portal completion obligations, complete
corpse access/NoCorpse behavior, generic skill device activation effects, and
the remaining compatible staff/social commands still require integration.
Incompatible ACE backend commands
remain excluded; source TODOs remain unsupported. Holtburg remains disabled.
Client testing remains deliberately deferred by the project owner.

Newer live-tree work has since connected authenticated binding-object Use through
range, source motion/sound/message, and durable sanctuary/stamina completion;
generator-created creature V4 restoration now retains creature identity and
pre-spawn occupancy. New backend binding tests cover authenticated/stale Use,
authoritative range, authored stance/action cancellation, copied stationary
stone pose, source sound/chat/stamina output and exact lifestone/allegiance
durable receipts. Stale or disconnected packetless cancellation now releases
the binding output owner without private capacity; a rejected simulation auth
handoff no longer leaves Submitted pending. The full entered-world DAT transcript
is qualified for lifestone Use by the synthetic authenticated fixture below;
stock-client playback remains unqualified. A private
test-only pack delta supplies the missing authored
treasure key 52:1. With accepted placement failures removing only their exact
prepared NPC publication roots, the approved-DAT synthetic fixture now reaches
the entered owner, delivers reliable UDP entry output and drains through graceful
shutdown. It does not yet exercise an authenticated stone Use. The accepted
content generations remain unchanged. An ignored approved-DAT probe finds a
registered authored lifestone in the entered region. The admitted geometry
accepted a near-stone player pose at cell `0x86020134`, and authoritative
ServerTeleport followed by exact ObjectView confirmed the player at that pose
while the stone remained stationary. Authenticated UDP Use then reached the
binding Preparing phase. The bounded player preparation worker now reuses its
verified DAT archives for the authored stance/action motion closure, so three
changed-character-revision retries completed without another 1.27 GB archive
rehash. The joined approved-DAT/PostgreSQL test reached Running, Staged and
terminal in 6.6 seconds after Use. It checks source sound, motion and chat
order, private stamina output, final accepted actor and stationary stone
ObjectViews, and exact online/PostgreSQL sanctuary and decreased stamina.
This is a synthetic authenticated transcript, not stock-client playback.
An additional approved-DAT/PostgreSQL test moves one exact authored allegiance
bindstone GUID and its unchanged template/UseMessage into validated starter
geometry through an immutable test-only pack delta. The original indoor
region was blocked by unrelated NPC assets, and the second indoor region did
not prepare within a bounded wait; this is not unmodified-region proof. The
relocated test passes authenticated UDP Use, authoritative range/teleport,
authored action timing and chat order, exact durable AllegianceMetadata
sanctuary copy/version, unchanged accepted stone pose, no lifestone sound or
stamina debit, and graceful shutdown. Admission floor-snaps the authored
stone Z before Use; the no-move check compares accepted poses before/after.
Inventory has a fresh split-to-wield proposal and receipt-
gated combat equipment modes. Portal output covers additional blocked, aborted,
linked, summoned and completion paths. The summoned visual now uses ACE's
`portalgateway` template 1955; the linked original portal remains the
destination/policy source. A two-template accepted-pack regression passes.
A portal-owned composed output test now follows the accepted gateway blueprint
through Summoned, observer Create, exact reliable receipt, lifetime Removed,
observer Delete and its receipt. It also retains wrong ticket identities and
receipts. The ready blueprint path now rechecks the still-retained Summon
ticket before visibility admission. This uses synthetic accepted observer
views; actual simulation expiry cadence and client rendering remain gates.
A packetless, exact committed summoned completion now releases its ticket after
the gateway enters visibility even if an observer Create is awaiting receipt
or private output is full. Create and later lifetime Remove/Delete still retain
their separate reliable visibility receipts; the focused composed regression
passes. Failed or output-bearing completions keep their existing gates.
A composed admitted-session backend test now covers ordered recall
announcement and motion through hide, teleport,
materialization, reliable private/observer receipts and cancellation silence;
the full live ingress/client transcript remains a gate. Failed or aborted
recall-origin completion retains an explicit unsupported output obligation:
pinned `Player_Location.cs` emits `YouHaveMovedTooFar` before Teleport on the
seven recall actions, but has no post-Teleport failure callback. The tempting
`YouFailToRecallToLifestone`/`YouFailToRecallToPortal` codes are unused enum
entries in the pinned server, so the runtime does not invent those packets.
Connected tests cover the source error before portal work, exact failed-ticket
retention and disconnected cancellation silence. Silent staged/cancelled
recall events now drain without private/observer packet capacity or a surviving
replication owner; the disconnected zero-capacity regression passes.
Portal Blocked, aborted-after-commit and failed/aborted completion transitions
that publish no portal packet now bypass private/observer capacity while keeping
their exact ticket checks. Binding-origin Linked also hands its result to the
binding output owner without waiting for unrelated packet room. A zero-capacity
regression covers these drains and confirms recall-origin post-Teleport failure
remains explicitly retained because the pinned source has no callback.
Spell-origin Linked output now uses the pinned life-stone success line for
LifestoneTie1's durable slot 15 and the portal line for PortalTie1/2 slots
8/16. Portal work retains the exact authenticated participant bindings after
successful staging and verifies them at completion. Disconnected or replaced
sessions drain committed spell links without a private packet; missing or
mismatched bindings and unsupported source slots retain the obligation. All 20
focused portal-module tests and strict runtime-lib Clippy pass for this slice.
Player death now freezes the accepted
death action before save latency and projects its source text and canonical
motion. The committed Started output now orders Health, death count, level,
vitae pool, vitae enchantment and purge before the death animation. A bounded
Started preflight now uses the exact encoded queue-10 motion byte count and a
copied private event/property proposal before either canonical sequencer
advances; a tight observer-capacity regression confirms retention and later
publication. Corrective NoCorpse private burden waits for exact old-session
detach under disconnect, then completes packetlessly without reaching a newer
login generation. Focused owner regressions pass for both paths.
A bounded
Completed projection emits the exact private pack, split and coin actions for
the supported inventory-loss branch. Held Olthoi nested-container CreateList
children now retain source parent IDs, GeneratorId and final sibling slots in
one frozen death inventory operation. Unsupported equipped, bonded and
pyreal-destroy branches retain their delivery obligations. Corpse V5 preserves
victim/killer/rare/PK permit state; live Open/Close
checks authoritative range and rights, tracks one active viewer, closes on
logout, and defers expiry. Committed corpse and NoCorpse roots are registered
with the visibility owner from cold prepared DAT blueprints; shared corpse
expiry owns later durable removal. Durable consent origins remain in progress.
Native PVE
deaths now carry a separate versioned kind-104 durable receipt, including an
unplaced zero-drop NoCorpse transaction. A real PostgreSQL test verifies exact
receipt replay and rejection of changed or routine writes. The receipt is not a
world item. The PVE NoCorpse path now also prepares exact world roots and a
separate world-drop receipt. Player Bool29 NoCorpse has its own source-selected
death ticket: fresh treasure and eligible preexisting inventory/equipment are
frozen by preserved DestinationType, then a PlayerSaveV6 checkpoint and
ItemSaveV5 world placements commit under one operation before world-root
adoption. The zero-drop case still commits the player checkpoint; an owner
test covers stale pose rejection, exact replay and delayed respawn; the real
PostgreSQL zero-drop checkpoint replay test also passes. Fresh NoCorpse items
now must form a bounded source-ordered forest rooted
exactly in the copied world drops. Simulation rejects actor-contained,
missing-parent, cyclic/out-of-order and unrooted fresh items before reserving
the inventory operation. A connected test accepts a generated container and
nested child through the exact receipt and `WorldDrops` adoption; all 30
focused player-death unit tests pass in an isolated worktree. This does not
complete multiple equipped-root output.
The direct, noncontainer selected pack root now completes only after exact V5 origin, revision and
world-placement checks; source emits no private dequip packet for that branch,
and WorldDrops owns its CreateObject visibility. A single eligible equipped
NoCorpse root now preflights the observer projection, confirms exact V5 origin,
revision and copied world pose, then emits the source dequip sound, ObjDesc and
Wielder clear with private burden before WorldDrops CreateObject. Pinned packet
order and tampered durable receipt tests pass. Multiple equipped roots,
equipped containers, item effects, disconnected output and several corpse
branches remain delivery gates;
these paths do not imply complete PVE output or death parity.
For ordinary outdoor corpses, committed Completed output now checks the V5
corpse placement and V6 player death state against the frozen copied pose,
then sends ACE's private LastOutsideDeath position update (0x02DB,
PositionType 14) before the conditional corpse-location chat and source
retained-item notices. Indoor and Olthoi deaths do not send that position;
focused source layout, sequence/capacity and committed-pose tests pass.
The default destroyed-pyreal branch now checks the exact saved V5 coin source
rows (whole removals or partial stack remainder) before Completed delivery.
It emits the pinned coin spend, burden and CoinValue sequence, and counts those
coins in the source loss and outdoor location messages even though no coin
object enters the corpse. Missing or mismatched receipt rows retain the output
obligation. Focused simulation and runtime regressions pass; other corpse
completion branches remain held.
The continuation branch also handles one whole ordinary equipped corpse item
when it is the only loss and has no spell, enchantment, set or gear-health
effects. It verifies the prior equipped item, exact V5 corpse placement,
revision and committed player burden, preflights the complete canonical private
batch and observer appearance handoff, then emits pinned dequip order. Broader
equipped, bonded and mixed loss transcripts retain their delivery obligation.
Corpse Open now rechecks the exact committed root and direct/nested item rows
after adoption and before ViewContents. Changed children refresh retained DAT
preparation without consuming another permit; missing/root-changed sources and
excessive churn retain and block output. A stale nested version/placement
regression and strict targeted Clippy pass. Generic world-container Open and
other corpse branches remain held.
On repeated corpse Open, pinned ACE sends CreateObject again for known direct
and nested children. The runtime now resends those descriptions after
ViewContents using each existing canonical sequence owner; only new identities
consume owner-map capacity. A focused repeat-Open regression passes. Ordinary
non-corpse world-container Open still needs its own simulation viewer/range
contract and remains unsupported.
The bace-world player NoCorpse preflight/adopt boundary now validates copied
accepted poses, geometry, identity and capacity for all world roots before
atomic anchor insertion, retaining the dead player for respawn. Its focused
zero-root, invalid-root and successful-root regression passes. The restart-only
`world.death.creatures_drop_createlist_wield` option is explicit and defaults
false; config tests cover both values. The world boundary only adopts roots
after the exact durable player/item receipt.
ItemSaveV5 now defines nullable immutable source DestinationType flags and
tests legacy unknown migration. Native CreateList acquisition and live item
freezers, login, online save baselines, and the principal gameplay writers
carry that origin; a PostgreSQL transition test rejects altered or erased
origins. Older saves retain unknown origin and cannot be guessed from current
placement. NoCorpse selection rejects unknown origin rather than inferring it
from current placement.
An ignored approved-asset regression now runs production corpse-spill
preparation against actual 0x8602 outdoor DAT geometry, Pyreal shape 273 and
the accepted ACE table set. It verifies the source-relative +0.05 placement,
accepted physical body, V5 visibility revision and encoded CreateObject identity.
This qualifies that presentation path without a game-client claim.
The direct-pack NoCorpse Completed path now admits deterministic same-lane
sibling slot shifts only after exact +1 revision and committed V5 placement
checks. A selected container now retains its nested Contain tree under the
same world root: descendants receive same-placement +1 revisions in the one
death operation, so the online dirty owner can acknowledge the full hierarchy.
Source-cache and Completed gates verify each committed descendant's parent,
slot, revision and V5 origin. Simulation, runtime and real PostgreSQL tests
cover positive replay and stale-child rollback. BetterACE corrects ACE's
retained inventory/world duplicate by sending the reserved post-transfer burden
as a canonical private PropertyInt 5 after the durable receipt; absent recipient
or output capacity retains completion. The deliberate source discrepancy and
positive/negative regression evidence are recorded in `docs/divergences.toml`.
Other equipped NoCorpse cases and ordinary world-container Open remain separate obligations.
One selected equipped NoCorpse world root can now retain other worn items. The
Committed output checks the exact pre-death equipment roster minus that root,
then builds the surviving player model, children and attachment descriptions
from committed V5 rows. Changed wield masks, a reused selected ID, missing
gear and effectful or multiple selected roots remain held. A focused roster and
visibility regression and strict runtime Clippy pass; this is not a full
equipped-drop or game-client transcript.
The corpse access owner now rejects a new Open once the exact due-expiry
ticket is reserved or the corpse enters Destroying; an attached viewer may
still Close. A focused owner test covers both phases and cold re-registration.
This is an intentional transaction-race correction to ACE's Container.IsOpen
decay deferral, recorded in `docs/divergences.toml`.
Corpse Close adoption now also checks the exact active actor/account/session
binding before detaching an open viewer. It does not reapply Use range, so an
already authorized viewer may close from elsewhere. A revoked or stale session
cannot clear another viewer or mark the corpse looted; a focused owner
regression and strict simulation Clippy pass. The retained runtime V5 Close
output now checks the exact corpse and authenticated viewer binding before
advancing a private counter, publishing CloseGroundContainer or removing a
viewer. Packetless disconnect cleanup has the same binding fence. A synthetic
Open→Close projection test verifies the frozen V5 IsLooted row, ViewContents,
CloseGroundContainer, and stale corpse/session rejection; it supplies the
post-ack cache source rather than exercising a PostgreSQL save-worker receipt.
A focused real PostgreSQL/save-worker test now commits the corpse permit Open and
IsLooted Close with exact V5 revision/version acknowledgments, reloads both
rows, advances the actual runtime `Phase::Cache` through
`RegionService::replace_corpse_source` after each receipt, checks its retained
source against the accepted region cache, and projects the private ViewContents
and CloseGroundContainer packets.
A separate runtime regression holds expiry load while the exact viewer remains
open and releases it after the viewer handoff. The test seeds the accepted V5
corpse source and does not join physical Use, simulation Inspect/Adopt, logout
or peer delivery. The full live Close transcript
remains open.
An appearance-worker DAT failure during corpse Open now retains the exact
pending Inspect/Save/Cache/Adopt/Present phase and reports degraded progress
instead of losing the request. Exact viewer logout cancels only private DAT
presentation and resumes durable work before cleanup; a focused failure and
detach regression passes. Physical Use through adopted Open/Close and peer
delivery still need one entered-world transcript.
Retained `DeathDelivery` protection expiry and dispel events now carry the
entered session binding frozen by the simulation. The runtime emits the pinned
Magic-channel queue-9 system chat, keeps the event under queue pressure or a
same-generation disconnect, and discards it only after detach or when no
entered recipient existed. Source-layout and generation-policy tests pass;
missing Prepare blow metadata remains a retained obligation.
The restored PK status values 4 and 64 now also leave `DeathDelivery` through
the pinned public PropertyInt 134 update followed by the private WeenieError
0x04F1/0x0508. The adapter preflights copied actor/event counters, observer
fanout and private capacity before admitting either packet. Focused source
layout, generation and low-capacity regressions pass. Unsupported status
values and missing Prepare blow metadata stay retained.
The fellowship owner now emits the pinned ShareLoot disband Broadcast notice
for each member after departure, with the whole batch preflighted before
group removal. A focused source-order owner test passes; other loot permission
notices and reward origins remain open.
The current SQLite runtime opens resident Shops from accepted content and
keeps their default stock in memory. The authenticated Buy and Sell routes
commit the player's item and balance changes in one world-epoch-fenced
transaction before publishing the refreshed listing. The adjacent Shop UDP
replay covers Pyreal and alternate-currency purchases, Pyreal sale payouts,
insufficient alternate currency, container slots and single-service purchases.
The [gameplay tracker](gameplay-gap-tracker.md) records current resident shop
limitations. The following history describes the earlier vendor backend.

The earlier durable vendor backend introduced a frozen V1 unplaced marker
and a relational vendor mapping.
Its world-epoch/vendor-version fenced PostgreSQL operation commits the marker
and item forest together, rejects missing descendants without a journal
receipt, and replays exact requests. A bounded cold loader checks the complete
ordered V5 forest. Authenticated NPC Shop Use now fences source/version/cell and authoritative
range, reserves source-ordered stock under the simulation owner, commits the
exact marker and item forest, confirms the receipt, and admits a private reliable
ApproachVendor listing. Restart now reads the V5 vendor source and ordered stock
forest under one hierarchy lock, avoiding a torn source/marker view. Pure
default stock at later marker versions reconstructs its base items while
retaining the advanced durable marker version/revision; repeat Use checks both.
Unique contributions, mutated stock rows and wrong revision deltas remain held.
Focused owner/runtime tests cover those steps. A joined approved-DAT test now
places the unchanged authored Shop template near the training start through an
immutable test-only world delta. Authenticated entered-world Use reaches a
private reliable ApproachVendor listing after the fresh Shop's held NPC idle
checkpoint creates its exact V5 world source and stock marker. The same test
loads the SQL source/head/forest into a fresh pinned region, checks no generic
Creature or stock duplication, and rejects a forged generated-parent origin.
Production NPC random composition now binds the authoritative root for this
checkpoint. Startup loads native quest and event definitions into the NPC service. A distinct vendor listing correlation lane
(`0x58`) prevents visibility receipt collision, with a concurrent receipt test.
At that stage the backend lacked Buy, Sell and alternate currency. Transient-only vendors were
held until a durable vendor parent exists.
The economy owner now has a bounded default Buy quote for accepted stock IDs,
templates and revisions. It preserves request order, partitions stacks and
rejects price overflow; three focused quote tests and strict Clippy pass. Live
Buy still needed joined player/vendor durable state and retained receipt/output.
The source's minimum
price of one rules out a zero-currency shortcut.
The inventory owner now proposes an exact server-selected coin-stack debit and
prepared fresh leaf grants in one atomic inventory change, rejecting shortage,
wrong ownership, duplicate identities, capacity and burden. An ACE-order coin
selector walks direct stacks before side containers. The simulation owner now
retains an authenticated default Buy reservation with source, stock and marker
fences, one claimed inventory proposal, exact joint receipt admission and
definite-rejection release. Generic inventory retry/reject/confirm cannot bypass
the pending Buy. Focused inventory 5/5 and simulation 3/3 tests plus strict
Clippy pass. This owner route precedes the composed live Buy adapter. A real PostgreSQL composite Buy regression exercises one
operation across vendor counters, player V6 currency/burden, coin V5 debit,
fresh V5 grant and marker CAS, including rollback, replay and atomic cold read.
The simulation command boundary now carries bounded default Buy Reserve,
Reject and exact Confirm actions through its worker decision channel. The
reservation stays held on a stale receipt and releases only on its matching
joint receipt or definite rejection; six focused command/owner tests and
strict targeted Clippy pass. Live Buy ingress remains closed pending the
joined runtime regression described below.
The continuation branch adds a character revision hold to the Buy reservation,
an exact player/vendor/marker/coin/grant freezer, and a bounded critical
`SaveHandle` lane for vendor stock operations. A full lane retains the exact
operation; malformed markers fail before admission. The canonical inventory
sequencer now supports a private ApproachVendor listing between the pickup
sound and UseDone with one shared session event sequence. Focused simulation,
freezer, save-lane and replication tests pass. The retained adapter described
below now composes these pieces behind a closed ingress gate.
The retained default Buy adapter now prepares source-cloned fresh V5 leaves and
appearance from the accepted vendor forest, then owns reservation, critical
player snapshot, exact freezer, bounded save/replay, confirmation and a
source-ordered private batch. Focused source/output and queue pressure plus
disconnect tests pass; the real PostgreSQL composite operation passes commit,
rollback and replay. Authenticated Buy ingress is still Unsupported because a
joined ingress-to-reservation-to-save-to-publication/baseline regression has
not passed. A private immutable test delta supplies the missing authored treasure
key 52:1 without changing accepted content. The newer local candidate then passes
startup, authentication, character creation, entered-world reliable output and
graceful shutdown. A joined Shop/Pyreal Buy test still requires seeded vendor
and player currency, then must prove the complete durable publication and
baseline handoff before ingress opens. Sell remains unsupported.
Pinned ACE PlayerFactory saves the selected DAT starter area's first `Location`
as the new character's entry pose; its free-ride spell (Shoushi 3813) supplies
`Instantiation` for a separate later path. An approved-DAT source probe confirms
Shoushi enters training landblock `0x7F03`, whose authored academy provisioner
is about 66 metres from that start. The local joined Shop fixture needs an
authoritative approach or a test-private authored placement at that training
Location. The free-ride destination `0xDA55` is not an initial-login relocation.
The private immutable nearby-Shop delta now proves accepted ObjectCreate and
NPC source admission in the real training landblock. Fresh static Shops now
freeze an authoritative idle NPC checkpoint and commit the world-positioned
V5 root before their first Use can reserve lazy stock. The joined test verifies
source, stock, listing, cold pinned recovery and no duplicate Creature owner.
This remains a test-private nearby placement, not an unmodified authored Shop
approach or stock-client playback. Buy ingress remains Unsupported until its
own joined player/vendor receipt and output transcript passes.
The Pet output owner now clears a disconnected, definitively rejected summon
only when its pending Saving phase, actor, device and rejected completion match;
a mismatched result remains retained. Its focused backend test and strict
runtime library Clippy pass. Mixed passive/CombatPet devices, cold CombatPet
equipment and crash-active pet restoration still lack their shared durable
identity/lifetime and two-device transaction contracts.
AttributeTransferDevice now has source-property preparation, authenticated Use
and type-3 confirmation, exact character plus item receipt, and private
two-attribute update/consumption projection. Focused simulation, packet,
mixed frozen-save and composed prompt-to-committed-output tests pass, including
retention across disconnect.
Skill devices now prepare authored SharedCooldown and positive CooldownDuration,
check cooldown eligibility under the simulation owner, and freeze the exact
before/after registry in the same durable character/item operation as the skill
change. Confirmed completion publishes the private cooldown enchantment; focused
rejection, replay, save/reload and output tests pass. Mixed generic activation
requirements retain their full eligibility checks. Pinned Use plus Talk skill
devices now admit bounded String17 and retain source-ordered ActivationTalk chat
between confirmation and UseDone; five focused runtime tests, including packet
order, and strict targeted Clippy pass. Emotes, activation targets and other
response flags remain held across skill and attribute devices.
The skill-only cooldown shortcut now uses pinned ACE
`EnchantmentManager.GetCooldown`/`CheckCooldown` float-boundary behavior, as
the existing generic activation owner does. Its regression covers absent,
active, exact-boundary and retained-overrun rows without inventing an expiry
rule.
Pinned Int119 Active=0 on an authenticated skill-device Use now checks the accepted item
revision, skips cooldown and all activation effects, and emits only UseDone;
focused simulation/runtime tests and strict all-target Clippy pass.
The same pinned Active=0 rule now reaches authenticated
AttributeTransferDevice Use. Simulation checks the accepted item revision and
runtime emits only UseDone; stale or replayed input returns cannot-use without
a quote or consumption. Focused simulation (2/2) and runtime (5/5) tests plus
strict target Clippy pass. Active generic effects remain held.
Sentinel `@boot` now has typed source selector parsing, online character/account/
IID resolution, source private result, final AccountBoot packet and session
termination, plus retained external Audit feed publication. Focused parser,
runtime-dispatch and strict targeted Clippy checks pass; a complete live boot
transcript remains untested. Developer `@whoami` now has typed parsing, authenticated Developer/self
inspection, the pinned eight-digit hexadecimal GUID line and existing private
reliable Broadcast output. Focused parser, owner and runtime dispatch tests
pass; it is distinct from Envoy `@myiid`. Developer `@listplayers` now
rechecks entered session generations and Developer authority, projects the
pinned access-filtered roster and total through private reliable output, and
bounds response chunks. Focused parser and connected owner tests cover stale
sessions; stock-client playback remains unqualified. Developer `@gps` now
uses the authenticated inspection route to read accepted world cell, position
and yaw, then emits the pinned one-line private Broadcast. Parser, simulation
owner and runtime dispatch tests plus strict targeted Clippy pass; arbitrary
quaternion/locale presentation and stock-client playback remain unqualified.
Selected-target Developer `@targetloc` now emits the pinned four Broadcast
lines (CurrentLandblock, LOC, Physics, CurCell) from accepted world pose. Its
explicit-GUID form remains unsupported until current-landblock and global
object resolution are connected; it no longer silently substitutes the last
appraised selection. The yaw-only pose and absent client playback still limit
the compatibility claim.
The in-world staff ingress now audits the concrete simulation, staff-service
and shard command routes before reserving a player snapshot. Catalog-only and
parsed-only commands such as `@teledist` remain Unsupported. The `sudo`
wrapper uses the same owner gate. The selected `@targetloc` route remains available while its explicit-GUID
form stays unsupported. An unavailable staff line now receives a bounded
private unsupported response and leaves the authenticated session entered;
it does not fall through to the generic unknown-action disconnect. This is a
route audit, not a claim that every catalog entry executes.

A Developer or Admin character can enter `@telepoi Holtburg` or
`@teleloc 0xA9B40019 84 7.1 94.0`. An ordinary character on a Developer or
Admin account can use `@sudo telepoi Holtburg`. The authenticated account must
already have the necessary access. Use `@telepoi list` for names. The Developer
routes also include `@teledungeon` and `@telexyz`. An explicit LOC takes a hex
cell and optional rotation in w, x, y, z order. XYZ requires a decimal cell
and all four rotation values in x, y, z, w order. Pinned ACE sources are
`AdminCommands.HandleTeleportLOC`, `AdminCommands.HandleTeleportPoi` and
`DeveloperCommands.HandleDebugTeleportXYZ`. Approved-data UDP tests
`developer_teleloc_uses_*` and `developer_telepoi_uses_*` check movement from
the Academy to Holtburg through the durable portal and materialization path.

Sentinels can use `@teleto Player Name` to go to an online player,
`@teletome Player Name` to bring the player, and `@telereturn Player Name`
to send them back. The target must still have the captured session and
character when the simulation accepts the command. The return point is saved
on bring and consumed by a successful return. The simulation and placement
tests cover this contract. Live two-client testing remains outstanding.
Mass teleport (`@teleallto`) and arbitrary saved positions (`@teletype`)
remain unsupported.

The broader catalog still has
unimplemented compatible families. Pinned `@show-allegiances` is held because
its console-only full-chain output needs a complete allegiance-registry snapshot and host-console
record owner that are absent from the actor-local panel path.
Account-ban storage now has revision-fenced Ban/Unban/Expire operations with
exact replay, bounded active-ban pages and explicit expired-ban clearance. The
login worker checks the durable verdict after password proof, clears expiry
before entry and sends a banned account's reason/remaining seconds only after
the cookie handshake, without acquiring account ownership. Two real PostgreSQL
ban tests and focused authentication/network tests pass. Sentinel `@ban`,
`@unban` and `@banlist` now parse typed source inputs and retain the exact
revision-fenced write through its receipt. After a committed write, simulation
admits an authoritative in-game Audit event before private result and target
AccountBoot output; focused parser, simulation and runtime tests pass. Issuer
detach before Audit admission leaves the exact committed phase retained for
recovery. The external Audit publisher now reserves bounded capacity before
assigning a feed sequence; Full retains the exact event and recipients for
retry, while Closed surfaces degraded failure with a recoverable event. Its
admin and runtime focused suites pass 4/4 each. This does not establish a
complete stock-client command/login transcript.
Direct simulation social-presence handoff now preflights and performs the same
fellowship departure as logout, removes invitations involving the departing
actor, and clears panel/allegiance listeners before unregistering. Focused
social lifecycle tests pass 9/9. Other offline and reward-origin social paths
still require connected review.
Allegiance login XP redemption now submits once per entered session generation,
correlates the simulation control, and marks a reward handled only after the
exact allegiance service durable completion. Busy and rejected outcomes retry;
disconnect clears the generation state. Focused runtime login tests pass 2/2.
Other reward origins and full client transcripts remain open.
IdentifyObject now has an exact four-byte GUID decoder and a bounded
queue-9 appraisal projector that advances the canonical event sequence only
after encoding the complete response. The simulation NPC owner freezes authored
Tolerance Int67, suppresses source-excluded Idle auto-acquisition, and previews
then adopts one appraisal wake with the examiner as target and ordered
Scream(18)/NewEnemy(17) obligations. Focused wire, projection and NPC owner
tests pass. Live Identify ingress now sends a bounded queue-9 response for the
character, owned items and already known world objects. It uses the pinned
assessment-property allowlists and immutable spell IDs; missing targets get an
empty failure response. Clothing includes the pinned eight-field authored
ArmorProfile; live bane enchantments are not applied. The [live assessment owner](creature-assessment.md)
reads Assess Person, Assess Creature and Deception, retains the private
response and queues the wake emotes. Friendly alerts, complete armor
and rating information, and other social details remain incomplete.
The approved-DAT/PostgreSQL/real-UDP entry regression now covers IdentifyObject,
QueryHealth and GetAndWieldItem in sequence. It exposed a staff ban poll that
discarded a non-ban query phase and held later inventory input indefinitely;
the poll preserves non-ban phases, and the query receipt plus wield response pass.
Retail examination and end-to-end equip remain to be confirmed on a live client.
The appraisal foundation now also has the pinned 176 numeric assessment-property
IDs across six source families and an explicit owner cache decision for missing,
cleared, repeated success and the five-second failed-attempt boundary. It takes
the roll and time as inputs; the focused source extraction and cache tests pass.
Player and monster assessments bind cached results to the physical body.
The prepared appraisal roll now follows pinned `Player.Examine` and
`SkillCheck.GetSkillChance` for AssessCreature/AssessPerson versus Deception,
untrained creature Focus/Self modification, one source draw, resist and final
Pet/CombatPet override. An oracle checks exact pinned source hashes and method
order and emits 16 fixed source-derived vectors; it did not execute C#.
The live handler uses the default unmodified creature formula. It preserves
title privacy and respects the target's appraisal squelch settings.
The isolated implementation checkpoint passed
`cargo fmt --all -- --check`, strict workspace all-target Clippy,
`cargo test --workspace` (498 suites, 1,908 passed, 61 ignored, including
PostgreSQL and per-character imbue statistics), `cargo xtask check` (52 crates,
2,013 Rust files; largest 1,439 lines), TOML parse and diff checks. Ignored
approved-DAT synthetic authenticated lifestone Use, relocated bindstone Use
and nearby Shop tests passed separately at the preceding checkpoint.
Concurrent unstaged creation, generator, geometry and lifecycle work is not
part of this frozen validation. Approved DAT-backed nested source
admission/cold reload and stock-client transcripts remain separate acceptance
work; no game client was used.

The 2026-10-13 retail-entry checkpoint added a bounded four-profile cache in
the player preparation worker for approved avatar DAT closures. An ignored
approved-DAT test measured a cold closure at 322.746 ms and an identical
cached closure at 12.328 µs. An accepted-pack, approved-DAT, PostgreSQL and
real-UDP regression now enters a character, identifies an item, queries health
and wields a starter wand. A separate real-UDP quickslot regression assigns a
shortcut, survives two routine saves including a general options update, and
reloads the shortcut after logout and reconnect. A three-move real-UDP inventory
regression retains the exact loose-item, bag, main-inventory and reordered
placement in PostgreSQL. Those earlier tests did not explain the user's retail
two-handed weapon rejection or prove retail bag and shortcut presentation.
The later retail trace exposed the actual inventory ingress fence error: the
inventory route supplied the decoded GameAction counter to a character replay
cursor that other action routes advance with the ordered transport sequence.
Pinned ACE parses that payload counter but marks its semantics unverified and
does not use it for authorization. The corrected route uses the ordered
transport sequence. A real-UDP/PostgreSQL Training Spadone request with
transport sequence 17 and action counter 1 commits wield location `0x02000000`
and emits Wield `0x0023`; three successive bag/inventory moves with a repeated
payload counter also commit. Retail equip still needs a new live attempt. A
rejected inventory snapshot now sends an exact proposal rejection and frees the
save reservation instead of retaining a blocked logout indefinitely.

Live Identify now projects additional authored weapon, armor, description and
mana-stone details, and queries simulation-owned current/max mana for the exact
owned item. Connected tests cover that overlay, attribute and skill buff
refresh/expiry, equipped item buff effects, ACE-gated Mana Conversion cost and
physical attack/defense stamina spending. The source-backed NPC Use approach
and binding-stone approach are admitted by simulation-owned motion and a
cross-cell cylinder reach check. Retail examination, Society Greeter approach,
equipment and buff presentation still need a fresh client transcript. The last
retail log entered the world but later reported an NPC motion `Conflict` and
blocked lifecycle work. The rebuilt server is listening on loopback UDP ports
9000/9001; startup reached game services in 1.651 s, with 171.2 MiB RSS,
1.840 CPU seconds and 15 threads. The fresh retail transcript is pending.
Movement admission now uses the pinned GDLE stamp policy for MoveToState and
AutonomousPosition while the simulation keeps server-owned position and
teleport state; source-derived valid, stale and wrap-stamp tests pass.
The next source audit found that a stale client ForcePosition stamp was itself
requesting another forced correction. Pinned GDLE discards that packet without
advancing ForcePosition. BetterACE now does the same; a fixture that enters
through real UDP and PostgreSQL then submits a stale packet to the runtime
holds the server stamp at 1 after the client's packet carries 0.
The prior correction rule also fired on ordinary 0.25 m prediction, contact or
heading differences. It now uses pinned GDLE's 10 m MoveToState and 25 m
AutonomousPosition thresholds within one cell; cross-cell comparison remains
unqualified. The current server logs the accepted and observed positions when
it does request a correction. Its latest startup took 3.011 s, with 170.1 MiB
RSS, 2.160 CPU seconds and 15 threads. The retail retry is still pending, so
this does not establish playable movement.

The same retail trace marked the character Entered and removed the runtime
entry marker before its first movement action. The simulation entered receipt
also clears the world entry marker. A wand equip later hit a generic visibility
projection failure. Branch-specific diagnostics and a regression for an equip
during an in-flight visibility read are now in place; that regression publishes
only the equipped child and root update. The old log cannot identify its exact
failure branch, and the current retail replay is needed. An accepted-pack,
approved-DAT, PostgreSQL and real-UDP regression now confirms wand equip and
dequip, the exact client inventory event, and committed placement even when
both GameActions reuse the payload counter.

### Overlapping player stack transfers

Pinned ACE `Player_Inventory.HandleActionPutItemInContainer` and
`DoHandleActionStackableSplitToContainer` distinguish a move from a split.
A newer packet number alone does not authorize a debit. The simulation
rechecks the open view, held inventory, source quantity and destination,
including fresh identities outside the player's inventory. The save adapter
compares the proposed quantity to the frozen source before any overlay.

Simulation `tests/inventory_commands/stacks.rs` covers both orderings of
a move and increasing split requests. Runtime
`game_runtime/tests/entered/inventory/stack_overlap.rs` covers an open
corpse with ten arrows, rejection of stale, busy or overdrawn requests,
and the total across a merge, logout and fresh durable load.

### Healing kits and consumables

ACE `WorldObjects/Healer.cs` and `Food.cs` use Int89 to choose the affected
pool. All 25 native kits select health, stamina or mana through 2, 4 or 6.
Three Eternal kits keep their unlimited-use flag and signed Structure -1
when moved and saved. Food includes signed boosts and self enchantments.
See runtime `tests/game_inventory.rs`, `game_runtime/appraisal/consumables.rs`
and simulation `kernel/healing_kits`. Items with no boost or spell are unsupported.

The self-target Healing Kit `UseWithTarget` route requires trained Healing,
waits for approved-DAT heal motion, spends Structure and template-derived Value
on finite kits even on a failed skill roll, and commits the kit, player
vitals and eligible Healing skill advancement atomically before UseDone. A real-UDP/PostgreSQL regression observes
Structure 3 to 2, Value 90 to 60, correct output order, and graceful logout.
It also exposed a trailing Ready animation hook that blocked actor retirement;
the owner now drains all callbacks for its exact return token. The two-player UDP test in
`game_runtime/tests/entered/healing/other.rs` now verifies healing another
player, a single patient notice and the deferred switch to melee after UseDone.
The scroll tests in the same directory cover ACE `Scroll.ActOnUse` and
`Player_Spells.LearnSpellWithNetworking`. The player and consumed scroll
share a durable operation. A known spell leaves the item intact.
A charged mana stone now has a bounded owned-item target route
with simulation ownership and a two-item durable commit. Equipped-item empty
extraction and self-target distribution remain unsupported; no retail or
PostgreSQL end-to-end test has run for this route. The current 2026-10-13
checkpoint passes workspace format, strict all-target Clippy, workspace tests,
`cargo xtask check` and diff checks. `cargo xtask check` covers 52 crates and
2,051 Rust files; the largest is 1,439 lines. Retail behavior remains to be
checked against the running server.

The next retail trace identified an exact fatal boundary after wand equip:
`visibility knowledge stage: StaleSnapshot` on the player. A late simulation
visibility read is now discarded with its buffer returned for reuse; a staged
publication, late read and fresh continuation regression passes. The rebuilt
server reached game services in 1.596 s with 170.0 MiB RSS, 2.010 CPU seconds
and 15 threads. Retail equip and area continuity need a new attempt.

The same trace did not show a forward key release because movement diagnostics
sampled only the first few packets. Runtime now logs every changed raw movement
state with bounded session tracking. A simulation regression presses WalkForward,
then submits Ready and verifies accepted position stops. This establishes the
simulation response to a received release, not that the live client release is
arriving and clearing the current session; the new retail trace is pending.

A source audit of creation found that entry `PlayerDescription` emitted
Coordination before Quickness, contrary to the saved property ids and pinned
ACE packet order. The projection is corrected. An approved-DAT/PostgreSQL
regression with distinct six attributes, trained and specialized skills passes
creation, durable reload and entry projection. The existing retail character's
record has six attributes at 10 and no specialized skill; no original creation
packet was captured, so its prior allocation loss remains unexplained. New
creation diagnostics record the incoming allocation values and skill classes
for a fresh retail attempt, without account or character identity.
This checkpoint passes workspace format, strict all-target Clippy, workspace
tests, `cargo xtask check` (52 crates, 2,052 Rust files; largest 1,439 lines),
and diff checks. The ignored approved-DAT/PostgreSQL creation integration
test also passes when explicitly supplied the local assets. The latest server
has not yet received a retail session.

The area reload on equip had a separate direct cause from the stale read:
equipment output requested a full observer visibility reset after every equip
or dequip. That reset sent ObjectDelete for all known nearby objects and the
next visibility read recreated them. Pinned ACE equipment broadcasting updates
the equipped item and actor appearance without this reset. The equipment path
now retains its normal observer updates without requesting the reset. A
multi-object visibility regression confirms that the actor and attachment
change while unrelated known objects remain; its explicit reset control
reproduces the old area deletion. The approved-DAT, PostgreSQL and real-UDP
wand-equip test also fails under the old reset when it deletes unrelated known
object `0x7860202a`, then passes after the reset call is removed. Workspace
format, strict Clippy, tests and `cargo xtask check` pass. The rebuilt server
reached game services in 3.286 s at 170.2 MiB RSS; a fresh retail equip replay
is still pending.

The next retail trace confirmed pressed and released movement controls reach
the server. A later health query failed `Stale` and the staff adapter blocked
the lifecycle. Movement now authenticates against the bound character while
its authoritative Body owns the movement replay cursor; it no longer advances
the separate gameplay-action cursor. NPC Use and vendor Use now take reliable
transport sequence rather than the GameAction-local counter. A stale staff
query is logged and retired without a global world hold. Synthetic NPC Use,
approach cancellation, movement replay and sequence tests pass; retail replay
is pending.

Door `0x77f03033` was an authored type-19 door absent from production door
registration. The accepted pack has weenie 12705 and motion table `0x09000086`.
The GDLE-led door path now prepares the door from its region root, plays the
DAT Off/On links and ethereal hooks, retains the same world collider identity,
and routes Use and server-owned approach through simulation. The door GUID's
high bits are `0x77f0` although the authored landblock is `0x7f03`, so the
active door lookup searches admitted region contents. The exact door
and all standalone type-19 doors in the approved 8602 region pass source-asset
tests; synthetic door approach, cancellation and state tests pass. Connected
runtime and stock-client door interaction are still being checked.

Connected equipment tests reproduced an immediate re-equip failure from a
stale cold character revision. A distinct rejection now triggers up to two
fresh captures without weakening the revision fence. A one-entry immutable
avatar DAT cache reduced local dequip and re-equip from 325/605 ms to 165/172
ms; the first uncached equip took 339 ms, with 195 ms in DAT preparation.
Connected bag and actor-slot moves passed at 102-107 ms. These local timings
do not qualify 1000-player inventory throughput: one global pending inventory
slot still serializes actions. Retail item-swap replay remains pending.
