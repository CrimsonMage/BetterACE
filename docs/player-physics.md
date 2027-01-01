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
