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
requests cannot use an automatic fallback.

A bag inherits the Sticky check from every item inside it. The NPC selects
scripts for the offered bag alone. The simulation verifies the full list of
descendants against the live inventory. A Refuse inspection holds the same
items until its receipt. An accepted bag and its contents are removed in one
operation, matching the recursive destruction in `WorldObject.cs:837–853`.
The hand-in fails if any descendant is missing, reserved, active as a pet,
or has stale identity or attunement evidence.

For a successful hand-in of a whole bag, the giver sees one removal for the
bag, a private burden update, a coin total if the contents changed it, and
the NPC as recipient. BetterACE also retires the property sequences for all
removed contents. See `Player_Inventory.cs:217–249,3421–3430,3555–3618` and
`Player_Commerce.cs:319–333`.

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
  nested Sticky contents, stale evidence, rollback, and incomplete receipts.
- `bace-runtime/tests/npc_handin_saves.rs` checks a persisted Sticky
  remainder and rejects missing bag members and incomplete removal sets.
- The ignored `npc_pack_handin_removes_one_visible_bag_and_retires_contents`
  test uses an authenticated UDP client and a private Holtburg pack overlay
  to check the giver's packets and both saved tombstones.
- `bace-runtime/tests/stack_factory.rs` checks per-instance qualities,
  fresh defaults and compatible and incompatible merge pairs.
- `bace-inventory/tests/actions.rs` and
  `bace-simulation/tests/inventory_commands.rs` check typed world-split
  rejection and unchanged inventory. The runtime inventory service tests
  reject a changed Int33 or Int114 before a durable write.

### NPC hand-in ownership and feedback

At ACE `47edade3`, `Player_Inventory.cs` lines 3190–3257 and 3380–3477
check the target's availability, give the player a reason for refusals,
announce the accepted quantity or an examination, and play ReceiveItem
on acceptance. BetterACE holds the NPC through capture, save and output.
A competing Give receives the busy response and Use waits. The giver
gets private text and observers hear the successful hand-in.

`another_session_cannot_rebind_an_npc_awaiting_handin_capture` exercises
both requests during the capture gap. The hand-in feedback tests pin the
error sequence, material names, quantities and singular examination text.
`npc_handin_dispatch_distinguishes_refusals_from_internal_conflicts`
checks the simulation reasons. The authenticated pack hand-in test also
checks the giver's messages and the receive sound.

The inventory write is durable. The subsequent emote runs in the live
simulation, as in `Managers/EmoteManager.cs` lines 1577–1588, 1623–1634
and 1672–1684. Restarting a partially run NPC script is unsupported.

### Failure before a hand-in save

An oversized player placement or invalid frozen hand-in can be rejected
before submission. The simulation releases the reservation and the player
can try again. A full queue still retains the operation. After submission,
an uncertain outcome still requires resolution against the same placement.
These are BetterACE durability rules.

The Alcott pack test forces the save limit below the hand-in size, checks
the original SQLite bytes for both items and gives the same bag again.
`npc_admission_saves` checks retry after a lost commit reply and verifies
that a resident script-only transition performs no placement write.

### Walking up to an NPC

Pinned ACE `Player_Inventory.cs` lines 3238–3257 and 3397–3402 move the
giver to the target and restrict Olthoi hand-ins by the recipient's creature
type. BetterACE retains the original request while the NPC Use controller
walks. It rechecks the item, target and distance before reserving a hand-in.
The `native_npc/inventory.rs` tests cover arrival, cancellation, a different
operation trying to poll the approach, and both recipient types.

The recipient check also precedes scripted feeding and automatic deed
return in `Player_Inventory.cs` lines 3397–3402, 3419–3440 and 3460–3472.
The passive pet profile carries the authored CreatureType. Deed offers
that require a refusal use the NPC feedback path, and housing checks the
live recipient again before changing ownership. See `passive_pets.rs`
and the runtime `deed_cowering_and_scripts_take_precedence_over_abandonment`
test. These checks do not add walking to the special feeding or deed paths.

### Giving worn gear to an NPC

Pinned ACE `Player_Inventory.cs` lines 3417–3440, 3555–3606 and 396–450
distinguish partial stacks from whole equipped items. Partial consumption
leaves the remainder equipped. Whole-item hand-ins remove the equipment,
its active effects and the wearer's attachment. An NPC receives the
containment event without an intermediate move to the giver's bag.

BetterACE holds the NPC checkpoint, item revisions and wearer together.
The cold preparation uses the accepted equipment, DATs and spell definitions.
Only the receipt releases the equipment and publishes the revised appearance,
unwield sound, effects and vitals. An NPC source retry after inventory adoption
must match the original item revisions and cannot consume the item twice.
`Creature_Equipment.cs` lines 471–485 require a missile launcher and missile
mode to display the remaining ammunition as a child.

- Simulation `exchange/dequip/tests.rs` covers partial and final units with
  active mana, rejection and exact receipt matching during checkpoint retry.
- Runtime `npc_worn_wand_handin_preserves_equipment_on_rollback_and_retires_on_success`
  uses authenticated UDP, the accepted pack and approved DATs. It forces
  the save limit below the operation size, checks the original equipped row,
  then retries and checks the pickup, containment and receipt sound.
