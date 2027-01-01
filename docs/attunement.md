# Item attunement during hand-ins and stack transfers

## ACE behavior

The pin is ACEmulator/ACE `47edade3`. In `Source/ACE.Server/WorldObjects`,
`WorldObject.cs:1064–1066` checks Int114 at two thresholds. A value of
one or higher is Attuned. A value of two or higher is Sticky.
`Container.cs:983–985` checks descendants as well. Int33 (Bonded)
controls death loss independently.

`Player_Inventory.cs:3417–3448` applies the following rules when an NPC
has Bool79 (AiAcceptEverything). Refuse is selected before Give.

| Offered item | Script match | Amount consumed |
| --- | --- | --- |
| Ordinary or Attuned | Any, including none | Requested amount |
| Sticky | Refuse | Zero, with the Refuse continuation |
| Sticky | Give with Bool8 (AllowGive) | One |
| Sticky | No eligible script | Zero in the generic NPC path |

An unmatched [house deed](deed-handin.md) can invoke the owner-only
housing action at a recipient with both Bool8 and Bool79. This is a
separate transaction under `Player_Inventory.cs:3460–3472`.

Without Bool79, the scripted rules apply to all three item classes. A
selected Refuse row still runs when an automatic acceptance takes the stack.
The server uses the offered item's saved Int114 and mutation revision. The
simulation checks ownership, revision and its own attunement flag. Persistence
rechecks the instance evidence against the held row before freezing the
consumption and the unexecuted continuation in one operation. Failed or stale
requests cannot use an automatic fallback. BetterACE retains its restriction
on consuming nonempty containers in a single-item hand-in. A loaded bag can
still be inspected by an explicit Refuse script.

## Stack identity

ACE `Player_Inventory.cs:2326–2330,2522–2525,2664–2668,2978–2982` guards
outbound transfers, world splits and split-to-wield. A denied attuned world
split retains the AttunedItem error for the client. BetterACE also preserves
the exact source Int114 and Int33 properties on fresh player-initiated splits,
including partial gifts. The same logic applies when a stack loses one unit
on death. Other factory defaults come from the accepted
template. Both properties contribute to the merge identity. The save adapter
checks both rows again before freezing a split, merge or partial gift. This
guards against a template change or mismatched prepared row stripping a
restriction or changing the death policy.

## Regression coverage

- `bace-simulation/tests/native_npc/inventory.rs` checks the table above,
  missing and stale evidence, and the committed stack after receipt.
- `bace-runtime/tests/npc_handin_saves.rs` checks a persisted Sticky
  remainder and rejects evidence from a different item revision or level.
- `bace-runtime/tests/stack_factory.rs` checks per-instance qualities,
  fresh defaults and compatible and incompatible merge pairs.
- `bace-inventory/tests/actions.rs` and
  `bace-simulation/tests/inventory_commands.rs` check typed world-split
  rejection and unchanged inventory. The runtime inventory service tests
  reject a changed Int33 or Int114 before a durable write.
