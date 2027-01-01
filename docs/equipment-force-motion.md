# Equipment ForceMotion

ACE `47edade3`, `Source/ACE.Server/WorldObjects/Managers/EmoteManager.cs`
lines 1938–1946 and 870–875, sends Wield and Unwield to the wielder.
Action 52 constructs a motion with that object's current stance.
`Entity/Motion.cs` uses `SetForwardCommand` even for YawnStretch.
`Network/Motion/InterpretedMotionState.cs` omits default speed 1.
The emitted GameMessageUpdateMotion has opcode 0xF74C and no action list.

The accepted world pack has three such equipment rows. Flying Carpet
(22255) requests Sitting on wield and Ready on unwield. Thunder Turkey
Leg (52175) requests YawnStretch on wield. BetterACE admits these three
commands on immediate, unconditional, single-action rows. An equipment
swap considers Unwield before Wield and uses the last selected forward
command. The simulation checks the source item, template and transition
against the proposed placement changes.

The accepted command is decided once after a successful durable receipt.
A stale teleport epoch, active movement, jump, cast, fight, recall, death,
transit, missing rest data or non-peace stance suppresses the gesture
without undoing the item change. A sitting or standing change updates the
same stationary physics drive used by regeneration, defense and visible
movement. It preserves the last authenticated input sequence. YawnStretch
is a one-shot visual gesture for an idle standing wearer. The owner and
nearby observers receive the same motion bytes with one server sequence.
Rejected receipts do not emit a motion.

## Regression coverage

- `game_runtime::inventory::equipment_output::tests` checks exact ACE motion
  bytes, sequence retention under pressure and malformed or compound data.
- The simulation `player_admission` rest tests check ground contact, movement,
  jump, stationary drives and freshness of the next authenticated input.
- With the approved world, creation pack and DATs,
  `committed_carpet_motions_reach_udp_and_authoritative_posture` reads all
  three source rows. It applies the carpet rows to an isolated starter wand
  to check durable placement, accepted posture and the two UDP broadcasts.
  It does not verify a retail client rendering or native carpet equip slots.

The test sword 6385 is outside this motion path. Its Say and Goto branch
can request an instant spell, a zero title or a direct message. Treating
that chain as a single gesture or text trigger would lose effects.
