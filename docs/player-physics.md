# Player movement and physics

BetterACE keeps the simulation authoritative. Vitaeum a8b6e6cf2 is a
prediction reference. ACE 47edade3 supplies the wire contract. Retail
references below use the file names from the pinned da50a013 index.

## Jump stamina

Retail `MovementSystem.cpp:49–57`, GDLE 353cbab5
`Source/PhatSDK/Movement.cpp:88–94` and Vitaeum
`vitaeum4-gameplay/src/movement.rs:38–44` promote binary32 inputs before
computing the ordinary ceiling or truncating a PK cost. ACE
`Physics/Animation/MovementSystem.cs:30–37` keeps intermediate values
in binary32. At extent 0.2 and load 0.125 the ordinary cost is 4 rather
than ACE's 3. At extent 0.29 the recent-PK cost is 128 rather than 129.
The simulation checks stamina before committing the launch. The current
server PK activity timer and charge limits remain in effect.

`bace-character/tests/locomotion.rs` checks exact-cost admission and
a one-point deficit for both formulas.

## Takeoff

ACE `WorldObjects/Player_Tick.cs:272–289` applies Ready and clears
sidestep when the MoveToState standing long jump flag is set. Preserve
turn and validate the original commands and rates before suppressing
translation. The contact bit is independent. Neither bit supplies a
launch, a landing or an impulse. The session regression checks all four
flag combinations against the C# decoder prefix. The simulation test
`standing_charge_masks_stale_translation_but_keeps_turn_and_speed_checks`
holds a stale sidestep for 17 ticks and checks the vertical launch.

Indexed retail `CMotionInterp.cpp:242–272,502–535,1125–1145`, ACE
`Physics/Animation/MotionInterp.cs:654–699` and Vitaeum
`live_movement/jump.rs:110–171` use interpreted forward and sidestep
rates. The simulation limits their combined speed to four times the
character's current run rate. Capture yaw and the permitted velocity at
authorization. Neither later controls nor a variable number of animation
frames can change a jump that is already queued.

The approved-DAT `human_jump_speed_and_range_are_independent_of_release_frame`
test uses the human setup and motion table for five directions and speeds
at 48 release phases each. At run rate 1.5 the prior forward speed varied
from 4 to 8 m/s. The reference and all corrected samples give 6 m/s.
Use `cargo test -p bace-runtime --test indoors_settle -- --include-ignored`
with the approved DAT directory. This is a server trace comparison.
Live retail playback remains unverified.

## Water and ground contact

During region preparation the server classifies all 81 terrain vertices
once. Types 16 through 20 count as water. When every vertex is wet, the
server records the landblock in the resident ocean index. Ordinary mobile
bodies cannot spawn, teleport or finish a move on its outdoor cells.
Region replacement and unload update the index. There is no full-world
DAT scan at startup. A crossing checks its destination after the sweep
resolves the actual cell, before committing the position. Indoor cells,
ethereal bodies and projectile traces keep their own collision rules.

Vitaeum `terrain_surface.rs:145–316` and
`transition_insert/transition_terrain.rs:51–99` supply the reference
depths. A fully wet square inside a coastal block has 0.9 m of support
depth. A mixed square uses 0.45 or 0.1 m according to the dominant
corner under the primary sphere. Leaving deeper water requires step
clearance. The underlying map surface stays unchanged.
See `bace-runtime/tests/region_geometry/water.rs` for DAT bit patterns
and block seam transitions and `bace-physics/tests/water.rs` for
admission, clearance and exception cases. The approved-DAT Academy test
in `indoors_settle.rs` checks all 81 vertices at 0x8602, rejects outdoor
travel and verifies movement and teleportation in the dungeon below.

## Landing and falls

Vitaeum `transition_kinematics.rs:63–126` and
`sphere_path_kinematics.rs:34–44` distinguish physical momentum from
animation displacement. Both pass through the same swept collision
checks. Ground friction uses property 78 when valid, with a 0.95
default. A released 4 m/s jump slides 1.192 m on an unobstructed level
floor at 30 Hz. A teleport clears that momentum. Incoming physical speed
is capped at 50 m/s before gravity, allowing 50.327 m/s after a full
downward tick. A stationary unsupported body first gains velocity without
translating. A short probe resolves the existing placement clearance.
See `bace-physics/tests/landing.rs` and the Academy DAT stair regression.

## Steep ground

Vitaeum `transition_insert/transition_response.rs:68–125` constrains a
grounded slide to the intersection of the supporting floor and steep face.
After a failed stair trial, direct input into the slope stops and oblique
input retains the component along the cliff. The previous support normal
can constrain motion but cannot provide fresh ground contact. The
walkable threshold remains 0.66417414. See `bace-physics/tests/steep.rs`
for repeated contact, step clearance and airborne descent.

## Mobile collision shapes

Vitaeum `motion.rs:235–258` and `sphere_path.rs:244,341` transform local
sphere offsets by body orientation. BetterACE sweeps translation at the
last accepted collision heading, then checks the shortest turn at the new
position. The turn uses bounded chord sweeps and a final placement check.
A rejected turn keeps its previous heading. Bodies with off-axis spheres
reuse their rotated shape. Stationary scenery keeps its authored frame.
The conservative limit is 128 chords per sphere with a shared collision
budget. The arc approximation targets the polygon tolerance of 0.0002 m.
The server keeps the last facing if it cannot check the whole turn.

`bace-world/tests/authored_static.rs` checks an obstacle at the endpoint,
one partway through the arc, the unobstructed retry, projectile contact,
geometry reload and atomic teleport validation. This sequential sweep
can differ from a client interpolating simultaneous travel and rotation.

## Action and timing checks

A rootless action stopping a run on the landing tick cancels authored
movement. The accepted slide still loses speed under friction. The
`zero_translation_action_after_touchdown_decays_like_released_run` test
compares position, velocity, contact, yaw and epoch with a released jump
for 40 ticks. The simulation tests in `magic_motion.rs` cover action
completion, payment, loss of ground contact and facing before a gesture.

Keep the simulation at 30 Hz. Vitaeum `retail_update_clock.rs` can
retain a partial client frame. To reproduce the clock comparison, feed
30 intervals of 1/60 second, one 0.225 second interval and two further
1/60 second intervals through `RetailPhysicsUseTimeClock::advance`.
Pass each admitted interval to `RetailPhysicsUpdateClock::advance`.
The summed quanta reach 0.700 seconds immediately after the stall and
0.758333 seconds after the next two frames. With a 2.1 second stall the
client clock discards the gap. These are local clock observations.
They do not grant additional server movement time. Live retail
reconciliation during stalls and spell release remains unverified.
