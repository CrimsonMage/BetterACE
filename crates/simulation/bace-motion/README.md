# bace-motion

Status: foundation.

Finite bounded intent and server capability contracts. Authentic AC motion-table interpolation and client reconciliation remain unimplemented.

See root ARCHITECTURE.md and AGENTS.md for MUST rules.

`TurnIntent` is a bounded legal axis, not a client-selected orientation.
`TurnControl` identifies a server controller generation. Physics integrates
accepted heading from prepared angular capability; player motion/turn intent can
cancel an automatic turn without assigning a pose. `heading_delta` supplies the
shortest scalar angular difference. This does not implement full DAT motion-table
blending or qualify authentic client movement.

`PreparedMotion` now compiles bounded half-open animation segments with signed
playback, authored hook directions, exact frame offsets and full neutral hook
payloads. Its cursor preflights output capacity and advances atomically, so output
backpressure cannot skip or repeat an admitted hook. `LocomotionProfile` interprets
bounded movement controls using prepared cycle/modifier velocity and omega;
backwards, sideways, running and turning adjustments follow the pinned
`MotionInterp` methods. Runtime performs DAT lookup/preparation off-thread.
This is not yet complete transition-link blending, airborne interpretation or a
qualified stock-client motion transcript.

`RootCycle` ports upright ACE `Sequence` root-frame stepping. Its independent C#
oracle covers 1,800 steps, including one-time multi-clip warmup: the harness now
sets `FirstCyclic = Last`, matching `Sequence.append_animation` (lines203–215),
rather than incorrectly repeating the whole list. The correction changed expected
trajectories; cursor checks and the existing numeric tolerance were retained.
Cold capability preparation uses horizontal displacement over the repeating
root segment when the run cycle lacks a velocity. Server-owned approach
controllers consume that scalar and still sweep each displacement.

`PreparedMotionChain` and `MotionPlayback` add bounded GDLE server action/substate
execution. `resolve_sequence` owns source link fallback, clip ordering and exact
completion counts; runtime only resolves immutable DAT inputs. The C++ oracle
compiles original `get_link`, action/substate branches, zero-link completion, and
CSequence progression/hooks with the original intrusive list. It compares 2,400
steps of exact double cursor bits and hook order, and 27 chain cases. It does not
qualify GDLE root quaternion math: the oracle explicitly supplies no root frame.
The legacy half-open `PreparedMotion` helper remains distinct from this inclusive
physics executor. Same-substate updates preserve the live fractional cursor and change only cyclic
rate. A prepared StopCompletely suffix retains active links and FIFO completion
tokens, including zero-count Ready callbacks and source substate coalescing. Nine
rate cases and nine queue traces compile original GDLE list/manager operations.
Action completion before a multi-clip cyclic suffix remains unsupported.
Missing assets and those unsupported chains fail preparation.

The GDLE executor accepts explicit quanta through `f64::from(0.2_f32)`, matching
`PhysicsObj::UpdateObjectInternal(float)` through `CPartArray::Update(float)` into
CSequence's double cursor. Its oracle includes the 0.2 boundary. The current World
owner supplies a widened f32 1/30 step. GDLE's wall-clock catch-up/discard policy
(`PhysicsObj.cpp`, lines792–879) differs from the runtime's fixed-step scheduling
under stalls; these tests establish execution parity for admitted quanta, not
wall-time or lag parity. ACE player RootCycle has its separate <=0.1 step bound.

The CM_Style branch preserves the previous style's default substate when selecting
the destination cycle, direct/default-style link fallback, append order and
completion counts. `oracle/physical_style_generate.py --source /path/to/gdle`
compiles original get_link/style code; 36 vectors cover direct/fallback, missing
optional links/cycles, prior substates, reverse rates and cyclic warmup. Runtime
preparation records both sides of the style transition.

Prepared DAT chains retain explicit per-clip rate roles and raw rates. Positive
action-speed changes recompute Action/Current/Unit roles and cycle physics
separately, including the stop suffix; frame/hook arrays remain shared. Missing
metadata, sign changes and live cyclic-only retiming fail explicitly. Actual-DAT
runtime tests compare retimed actions with fresh source resolution; equal-rate
regressions ensure roles are never inferred from coincidentally equal floats.

Raw player locomotion now keeps forward, sidestep and turn hold keys separately.
The source interpreter preserves signed raw speeds (including negative TurnRight)
and applies the backwards factor only to WalkBackwards. The bounded adapter
accepts normalized axis strength in [-1, 1]; raw RunForward and arbitrary action
commands cannot grant extra movement or trusted attack hooks. Four hundred
thirty-two vectors compile the original pinned ACE `MotionInterp.adjust_motion`
and `apply_run_to_command`; independent per-axis overrides are regression-tested.

Cold style preparation now includes Ready, WalkForward (both rate signs), and
RunForward. Current-rate retiming preserves the source lookup sign and explicit
clip rate roles. Actual DAT tests compare fresh resolution with retiming, execute
Run/Walk→Magic transitions, and retain or clear side/turn modifiers according to
the authored cycle flags. Explicit style adoption resets forward to Ready without
consuming a client sequence; it uses the destination's prepared locomotion Arc.

## Resting

Pinned ACE 47edade3 `MotionCommand.cs`, `Physics/Animation/MotionInterp.cs`
and `WorldObjects/Creature_Vitals.cs` distinguish retained Crouch, Sitting and
Sleeping forward commands from actions. BetterACE also recognizes the stationary
KneelState, SitState, SitCrossleggedState and SitBackState cycles as equivalent
rest poses. The one-shot Kneel action never authorizes continuous rest.

Only a bound player's grounded NonCombat drive can retain a pose. Cold preparation
checks the individual stationary DAT cycle and its links to and from Ready.
Missing cycles, conflicting axes, nonunit forward speed, pending takeoff and
server-controlled movement cannot grant rest. A new walk, Ready, accepted jump,
combat transition, server action or loss of ground ends the pose. Direct
jump charge is refused in Crouch, Sitting and Sleeping per retail
`CMotionInterp::jump_charge_is_allowed` (0x00527A50) and ACE
`MotionInterp.motion_allows_jump`. Retained poses use
stationary root playback immediately. Transitional animation blending and
stock-client timing remain unqualified. The approved DAT regression uses
motion table `0x09000001` and checks missing links and moving cycles.

## Leaving the ground

ACE `47edade3` Physics/Animation/MotionInterp.cs lines 654–699,
GDLE `353cbab5` MovementManager.cpp lines 869–906 and Vitaeum
`a8b6e6cf2` live_movement/jump.rs lines 110–170 use interpreted speeds
for takeoff. `MotionDrive::jump_planar_velocity` applies the combined
run-speed limit before rotating into world space with the accepted yaw.
The simulation supplies the current burden-adjusted cap. Physics retains
the launch vector across later movement requests before the first sweep.

`physical_locomotion.rs` checks signed and capped velocity vectors.
`bace-simulation/tests/player_admission/flight.rs` checks capability and
heading changes at release. With approved assets, the runtime test
`human_jump_speed_and_range_are_independent_of_release_frame` samples
five drives at 48 release ticks with the human setup and motion table.

## Sidestep cycles

Indexed retail da50a013 `CMotionTable.cpp:202–223,407–470` and Vitaeum
a8b6e6cf2 `motion_table_manager.rs:438–512` try an allowed cycle before
a modifier. For a pure sidestep, `AnimatedLocomotion` uses the signed
rate and position frames from the style's Ready-only cycle. Ready and
sidestep keep distinct phases. Combined forward/side movement retains
the lateral modifier. Takeoff continues to use the interpreted drive.

`physical_locomotion` checks phase reset, direction reversal, diagonal
movement and a missing cycle. The approved-DAT `indoors_settle` test
checks human motion table 0x09000001 against observed NonCombat
displacements and asymmetric Magic animation frame sums. Concurrent
strafe and turn ordering remains unqualified.

## Player run transitions

Indexed retail da50a013 `CMotionTable.cpp:407–479,568–575`,
`CSequence.cpp:824–860` and Vitaeum a8b6e6cf2
`motion_table_manager.rs:458–502` select authored links before the cyclic
tail. Grounded, full-key Ready ↔ Run in NonCombat and Magic uses the
destination rate. One release during startup retains the active launch,
then enters the stop at unit rate. The cursor carries no unbounded queue.
A new press supersedes the stop. The ordinary collision sweep still gates
every root frame. Charge, jump, airborne contact loss, teleport and server
action takeover discard unfinished manual links. A pending stop counts
as manual translation for attack and cast arbitration.

The approved-DAT `retail_run_links_match_academy_launch_and_short_magic_press`
regression checks local displacements observed in the retail client,
including a Magic release within the second start clip. The physics
`landing` tests check wall contact and cancellation. Fractional controls,
compound movement, Walk transitions, other stances and rapid repeated
press sequences remain outside the verified link playback cases.

## Magic standing jump landing

Indexed retail da50a013 `CPhysicsObj.cpp:2740–2774`,
`CMotionInterp.cpp:832–867,1087–1111` and `CSequence.cpp:824–856,980–990`
reapply movement on walkable contact. Player Magic uses the authored
Falling → Ready entry once after a sequenced stationary jump leaves
the ground and lands. The animation shares Ready's repeating tail with
Run → Ready. Each transition skips the other. Every frame passes through
the usual grounded sweep. Loading a character, settling after teleport,
ordinary falls and repeated Ready inputs cannot start the link.

The approved-DAT test `retail_magic_landing_matches_standing_jump_and_skips_run_stop`
checks the delayed movement, per-frame sums and final displacement seen
on three retail jumps. Physics `landing` and world `locomotion` tests
cover walls, duplicate sequences, action interruption and equipment
replacement. Moving jumps and other stances do not select a landing link.
