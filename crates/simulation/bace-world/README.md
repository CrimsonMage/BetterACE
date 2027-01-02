# bace-world

Status: foundation.

Single-owner synthetic and prepared geometry scenes, entity registry, read projections and atomic validated teleport. Complete authentic landblock/cell admission and traversal remain unqualified.

See root ARCHITECTURE.md and AGENTS.md for MUST rules.

World now also owns registered combatant health/profile state beside its actor/physics registry. Combat geometry checks read the single accepted Body state and fail closed on missing/cross-cell geometry. Full live world admission remains gated.

World also owns synthetic door collider identity, location and solid state.
Occupancy uses the same actors' accepted Body poses and radii, including players
and NPCs, excluding the door itself. Door-use visibility ignores only the targeted
door's own collider; other obstacles remain authoritative. All currently admitted
synthetic Bodies participate in collision; unsupported authentic ethereal/parented
state is not silently inferred from content. Actual DAT admission remains gated.
Door reach can span an admitted cell threshold. The GDLE `DistanceTo` radius
calculation uses the target position in the actor's frame. The obstruction
sweep runs between the collision shapes above floor level. The two-cell
regression covers a portal with a floor seam and rejection beyond use radius.

World now exposes immutable actor-state/resource projections and atomically
prechecked vital batches. Health remains solely in Combatant; mana/stamina must
be explicitly prepared and cannot be synthesized by a cast. All participants,
resources, revisions and contributor capacity are checked before any batch
mutation. Projectiles occupy a separate world-owned identity/physics map and
use accepted actor positions for collision queries. Scalar entity-property
proposals retain revision checks; none of these new paths grants client poses.

`install_geometry`, `prepare_geometry_body` and `validate_actor` now connect the
immutable authored-geometry path to the existing actor registry and tick owner.
Insertion, teleports and generation adoption validate placement before mutation.
Authored stationary portal bodies retain their restricted terrain-intersection
admission mode through world insertion, ticks and later geometry replacement.
Other authored noncreature roots retain full terrain validation but may overlap
another stationary source root. Patches v0.9.295 places `fireworksgen` WCID 19457
at `0x7e74e057` beside `statuebentennull` WCID 19195 at `0x7e74e063` in
landblock `e74e`; their verified source spheres overlap. Both keep collision and
cannot gain movement capabilities. Mobile actors still reject overlap with them.
The approved-pack `e74e` replay and synthetic world regression cover the two
directions of that admission rule.
`insert_loading_player` is the narrow player-entry exception: it still validates
identity and authored static placement, while allowing a second loading player
at an occupied spawn. Pinned ACE `Player.InitPhysicsObj` sets IgnoreCollisions
through the entry pink bubble; `OnTeleportComplete` clears it. Ordinary actor
insertion keeps its dynamic-overlap check. The world owner regression verifies
shared entry, ordinary rejection and static-wall rejection; stock-client entry
remains unqualified.
A reusable dynamic-collider index includes prepared actor spheres and cylinders.
The physics tick advances through its object-ID-ordered buffer when refreshing
accepted collider poses and updates cell membership immediately on crossing.
Later actors' sweeps see earlier actors' accepted poses during the same tick.
Projectile queries use those same accepted actor shapes and geometry.
Following Vitaeum a8b6e6cf2 `vitaeum4-physics/src/motion.rs:235–263`, mobile
sphere and cylinder offsets use the accepted collision heading. Stationary
offsets keep their authored orientation. The `authored_static` tests exercise
a quarter-turn with an offset cylinder beside a stationary obstacle, plus
rejection and atomic exchange of facing-dependent teleport destinations.
Missing geometry rejects the sweep at the last accepted pose and records the
blocked actor through `take_geometry_blocked`. The actor keeps its admitted
Ready stance so later controls can retreat through valid geometry. The old
synthetic scene path remains explicit. This integration is still gated on complete asset/admission preparation
and authentic trajectory qualification; it is not a declaration of playable AC
movement. `validate_vital_batch` exposes the same pure preflight used by atomic
vital mutation, allowing projectile launch to validate resource debits first.

World now owns generation-correlated server motion controllers and bounded hook/
completion output. Completed cyclic playback remains owned until replacement or
explicit safe retirement. Pending events prevent retirement. When a region goes
dormant, attacks and unfinished nonplayer interactions release their cursors
through the bounded cancellation queue. Retirement waits for the respective
owner to consume those events. Player interactions remain paused. The
`motions` integration tests check both roles and preservation of accepted hooks.
Rootless player cast chains preserve authorized locomotion. World rejects
grounded cast sliding that would combine nonzero root motion with manual input.
For a rootless player gesture the accepted view carries the manual drive
alongside the pending server action. A fresh slide is autonomous and
keeps the action sequence. A stationary gesture remains server driven.
Spells such as Armor Self I use a forward substate instead of an action.
The accepted view retains the spell's original motion, speed and token
during the slide, even if the first observer sample misses gesture onset.
Returning to server Ready clears that metadata.
Pinned GDLE `ClientEvents.cpp:4012–4045` applies manual movement to the
interpreter.
ACE `MovementData.cs:87–164` carries interpreted axes and commands together.
The `locomotion` projection test checks starting and releasing a sidestep
with a turn, plus exclusions for physical attacks and nonzero root motion.

Mana reservations retain resource ownership while component/portal commits are
pending. Only Mana can be reserved; health/stamina combat operations continue.
Ordinary vital batches reject foreign reservations before any mutation; matching
tokens permit receipt adoption and require explicit release. Actor removal/corpse
replacement refuses reservations. Trusted direct Combatant mutation is outside
this gate, so callers must continue routing Mana changes through World batches.

`has_pending_action_motion` reads full `CM_Action` bits on retained completion
records. It is the motion-specific attack/cast arbitration query; generic
`motion_busy` also includes Ready and substate transitions and must not substitute
for it. An ending cast's positive substate/Ready links permit a new cast to append
without discarding those links. Pending actions still block that admission.

## Authoritative PVS

`PreparedCellVisibility` retains actual EnvCell SeenOutside and VisibleCells data
with the admitted geometry generation. Publication validates bounded, sorted cell
identities and closed PVS references before changing metadata. Missing metadata
fails a query; it never disables collision or invents outdoor visibility.

PVS queries follow pinned ACE ObjectMaint: outdoor observers use current/adjacent
landblocks and SeenOutside interiors; indoor observers use their own/visible cells
and an outside bridge only when authored. Queries index entity identities by cell
and read current accepted Body/projectile positions. They never copy mutable poses.
Cell/identity mutations invalidate the index; ordinary same-cell movement reuses
it. Reusable candidate buffers return errors without a partial published view.
Per-session knowledge and the initial-distance clamp belong to replication.

`oracle/visibility_generate.py --source /path/to/pinned/ACE --dotnet /path/to/dotnet`
verifies official source bytes and compiles original ObjectMaint/Position methods
against synthetic cell/container adapters. Thirty PVS/distance vectors and twenty
replication clamp/expiry vectors qualify those policies; they do not establish
complete object packet projection or stock-client readiness. The runtime's ignored
`visibility_assets` test compares admitted metadata with fingerprinted raw EnvCells.
The world caches sorted membership for up to 16 outdoor landblocks or exact
indoor cells, with 32,768 IDs total (128 KiB). Larger sets use scratch storage.
Admission, movement between cells, removal and metadata changes invalidate
membership. Consecutive reads for the same outdoor landblock or exact indoor
cell share up to 4,096 accepted targets while the world is exclusively borrowed.
Portal, dormancy and player entry checks run once per target in that group.
Each observer keeps its own distances, capacity limit and output. Larger sets
stream in full. Only empty scratch storage survives the group.

Run `cargo test --release -p bace-world --test visibility -- --ignored --nocapture --test-threads=1`
for the 2,000-actor sample across 16 landblocks and the 255-player crowd.
The crowd sample alternates individual reads and groups of up to 64. Both
produce 64,770 directed candidate views per sweep. These timings exclude
packet delivery and the rest of the simulation tick.

Original GDLE `TryBeginCast` gate and queue methods qualify the distinction in
`gdle_sequence_queue`; other cast, portal and durability checks remain separate.

`drain_motion_callbacks` handles only zero-count successors appended by a consumed
server completion in the current physics phase. Authorization is epoch/token fenced
and one-use; initial input and replays cannot complete motion early. The global
256-call phase budget and output capacity retain excess work for a later tick.
Nonzero successors are not advanced or initialized by this callback drain. Original
server `OnMotionDone` reentrant C++ cases qualify same-update zero callbacks.

Projectile steps now validate collision, frame transfer and range-frame metadata
before committing any state. `step_projectile_filtered` lets the gameplay owner
exclude source-ineligible actor contacts while static geometry stays mandatory.
`projectile_distance_from` uses accumulated admitted portal translations back to
the launch frame. `actor_in_frame` uses verified RegionLand metrics for cross-block
positions; accepted velocities already use global axes. Missing metrics/cells fail
explicitly. Damage permission, launch leading options, source-specific destruction
and output remain with combat/magic owners. Single-portal traces do not qualify
whole-world projectile traversal or moving compound projectile geometry.

Each admitted actor can reserve four immutable locomotion style slots. Equipment
replacement keeps the current Body asset alive until an authored transition, and
cannot lose its reserved capacity while persistence is delayed. Explicit teleports
restore the previous accepted style at Ready with controls cleared, including
portal-space stops; respawn can explicitly select its policy style. Stale-epoch
animation evidence is excluded from object views.

Death programs are cold-prepared StopCompletely→Motion_Dead chains. World starts
cached programs on accepted health zero independently of database latency, keeps
positive in-progress links and their callbacks, disables manual controls, and
continues swept root/gravity execution. Lifecycle completion reads the trusted
Death token and epoch. Up to sixteen prepared source-state variants per actor and
4,096 actor slots are bounded; replacement retains the actual old style during
an equipment transition. Client animation acknowledgments cannot complete death.
Missing death assets stay blocked; unlike GDLE's immediate completion fallback on
animation admission failure, they never fabricate an animation-done callback.
Death admission uses a bounded round-robin sweep, and its already-admitted cursor
and gravity continue during region draining so corpse completion cannot deadlock
behind dormancy. If an earlier interaction finishes during death, World
checks its last admitted token, epoch and the dead actor's current motion
owner before allowing the NPC service to leave the death transition intact.

`begin_style_action` admits an authored style transition and immediate action as
one bounded operation. Both source-state transitions, token ownership, playback
capacity and destination locomotion controls are checked before mutation. It
retains both FIFO completion tokens in the existing playback owner and changes
interpreted style on admission, so gameplay timers need not await a style callback.
The integration tests cover callback order and atomic invalid/busy rejection;
the existing GDLE style/queue oracles qualify the underlying chain operations,
not a complete recall or equipment packet transcript.

Player NoCorpse world-root admission has a separate preflight/adopt pair. It
checks a dead player, copied accepted pose, unique identities, capacity and
static placement for every root before inserting any anchor, while retaining
the player body for respawn. The durability ticket and loot graph remain owned
by the death subsystem; this world boundary does not claim complete NoCorpse
integration.

Selected-creature health observations are a bounded world-owned lane (4,096
subscriptions and retained notifications). Damage and vital batches reserve all
required notification slots before mutation. Each record freezes the accepted
intermediate pool and recipient binding, so damage followed by healing cannot
collapse into a tick-end value. Combat hooks retain their strike/contact while
that lane is full. Recipient removal waits for its pending records; a retired target’s frozen ID
and pool remain deliverable and its identity stays reserved until dequeue. Selection changes
stop future subscriptions without deleting already accepted output. Direct
`combatant_mut` remains a maintenance accessor and must not bypass World damage
or vital batch APIs for live health mutations. Two owner tests cover intermediate
values, subscription retirement, whole-batch rejection and exact retry.
