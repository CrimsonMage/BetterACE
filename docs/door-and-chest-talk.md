# Door and chest activation talk

The ACE pin `47edade3` combines Use with the template response in
`WorldObjects/Door.cs:66` and `WorldObjects/Chest.cs:82`.
`WorldObjects/WorldObject_Use.cs:71–140` invokes Use before Generate and
Talk. GDLEnhanced `353cbab5` also treats Generate and Talk as independent
flags in `Source/WeenieObject.cpp:5626–5644`. BetterACE keeps the existing
door lock and motion path based on `Source/Door.cpp:96–115`.

For a direct open, the simulation records whether the user was on the
front side of the door at the accepted action. The door heading and the
user position are in the same server frame. The front half includes
both perpendicular edges, following ACE `WorldObject.GetRelativeDir`
(lines 990–1008) and `Door.OnTalk` (lines 75–83). Later movement cannot
change the result. Closing, lock failures, resets and linked activations
do not qualify. The existing public Use broadcasts remain separate.

ACE `Chest.CheckUseRequirements` handles a second use by the viewer as a
close. Only a newly accepted open can activate a bound Generate profile.
BetterACE checks capacity before acquiring the inventory view and adopts
the prepared generator transition only once that view succeeds.

When Int83 contains Talk and the source is active, the runtime sends
String17 to the opener in a system chat message with the Broadcast chat
type, before UseDone. Chest contents precede the message. House storage
and hooks have no activation prompt. This path does not implement
CastSpell traps or change chest access requirements.

## Checks

- Simulation `kernel::region_items::tests` covers front and back opens,
  linked switches, closing, chest ownership and generator activation.
- Runtime `game_runtime::doors::emotes::tests` checks inactive and malformed
  data and separates local broadcasts from private prompts. With the
  accepted `BACE_WORLD_MANIFEST`, it checks doors 8513 and 9028–9030 and
  chests 8374, 9104, 10935 and 35405.
- Runtime `game_runtime::housing::containers::talk_tests` checks the ACE
  GameMessageSystemChat bytes and sequence between the inventory view
  and UseDone. Both kinds of close omit the message.
