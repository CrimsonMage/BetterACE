# Door state when visibility returns

The simulation runs door motion and collision independently. A closing
door can still be ethereal while someone stands in it. The runtime sends
the commanded On or Off motion using F74C and sends the actual solidity
transition using F74B SetState. Only the Ethereal flag changes in the
physics message. The next accepted visibility snapshot carries these
updates to each observer.

Each registered door incarnation that publishes an event owns at most one
motion and one physics update. Each observer's existing sent record carries
one additional 64-bit counter. A reliable receipt advances that counter.
If a player returns before the forget deadline, they receive the newest
missed message of each kind in publication order. Another observer's
return cannot advance the door's wire sequences. A fresh create contains
the current pose and flags. At or beyond 25 seconds, normal readmission
applies, including the distance gate. A new incarnation starts empty.

## Evidence

Pinned ACE `47edade3` defines the independent state transitions in
`WorldObjects/Door.cs` and the messages in `GameMessageUpdateMotion.cs`
and `GameMessageSetState.cs`. BetterACE retains its server-owned GDLE
animation hook and occupancy checks. The retail comparison in
[Brycter's PR 4619](https://github.com/ACEmulator/ACE/pull/4619)
identified the compact NonCombat On and Off layout. Its outer stance
is 0x003D. The interpreted state carries only the forward command.
The comparison covers doors. Player locomotion and outbound queue changes
in that proposal are separate work.

- `bace-runtime/src/visibility_service/tests/doors.rs` compares the motion
  and physics packet fields across two observers, then checks an exact
  deadline return. No private retail capture is stored.
- `bace-runtime/src/game_runtime/tests/entered/door_switches.rs` requires
  authenticated UDP motion, SetState and UseDone for the linked door.
- `bace-replication/tests/spatial_visibility.rs` covers the existing
  deadline rule discussed in [PR 4624](https://github.com/ACEmulator/ACE/pull/4624).

These are protocol and simulation checks. Visual behavior in the retail
client during occlusion remains unverified.
