# Bonded items on player death

The ordinary corpse path follows [ACE 47edade3, Player_Death.cs](https://github.com/ACEmulator/ACE/blob/47edade3/Source/ACE.Server/WorldObjects/Player_Death.cs#L481-L590) and [BondedStatus.cs](https://github.com/ACEmulator/ACE/blob/47edade3/Source/ACE.Entity/Enum/BondedStatus.cs). The decision uses the current item's integer property 33. Attuned (114) alone leaves an item eligible for death loss. PKLite deaths and no-drop landblocks suppress every row and the pyreal charge.

| Property 33 | Eligible result |
| --- | --- |
| Destroy (−2) | Consume the stack and recursively destroy any contents before spending coins. |
| Slippery (−1) | Move the whole stack to the corpse after ranked losses, including wielded items below level 35. |
| Normal (0 or absent) | Apply ACE's category, value and allowance rules. Wielded items enter the ranking at level 35. A selected multi-unit stack loses one fresh unit and the remainder stays in place. |
| Bonded (1) | Keep the item. |
| Sticky (2) | Keep the item. |

A destroyed container consumes its whole subtree per [WorldObject.Destroy](https://github.com/ACEmulator/ACE/blob/47edade3/Source/ACE.Server/WorldObjects/WorldObject.cs#L837-L858). BetterACE excludes those children from competing selections and coin spending to avoid double loss or orphaned records. The frozen operation checks each selected source against its durable property 33 and checks the removal set against the container hierarchy. One revision-checked operation saves the living player, corpse, changed stacks and tombstones. A stale receipt leaves the pre-death inventory intact.

[Player_Inventory.cs](https://github.com/ACEmulator/ACE/blob/47edade3/Source/ACE.Server/WorldObjects/Player_Inventory.cs#L117-L145) consumes a full stack via inventory removal. An equipped Destroy item also needs to leave the equipped roster. BetterACE uses the [dequip sequence](https://github.com/ACEmulator/ACE/blob/47edade3/Source/ACE.Server/WorldObjects/Player_Inventory.cs#L398-L434) and commits its tombstone. Mixed losses share one output batch. Observers receive public container changes, selectable unwield sounds and appearance updates. Stack counts, burden, currency, gear effect removals and loss text stay with the owner. Repeated dequips use the final committed model and retained attachments. Transient intermediate appearance models are not reconstructed.

## Death and logout

ACE at the repository pin defers [logout and removal](https://github.com/ACEmulator/ACE/blob/47edade3bd3f6044b676d4eb877c4965c7eda62b/Source/ACE.Server/WorldObjects/Player.cs#L573-L612)
during death. [Player.Die and ThreadSafeTeleportOnDeath](https://github.com/ACEmulator/ACE/blob/47edade3bd3f6044b676d4eb877c4965c7eda62b/Source/ACE.Server/WorldObjects/Player_Death.cs#L150-L290)
queue corpse creation after the animation, begin teleport, restore vitals and
finish a waiting logout. ACE's `IsBusy` describes player activity. BetterACE
also needs to resolve competing durable reservations before it can commit
item losses, so it retains the prepared command while waiting for those owners.

The simulation regressions `registry_conflict_returns_the_same_death_without_claiming_inventory_or_publishing_twice`
and `no_corpse_zero_drop_rejects_stale_pose_then_adopts_once_and_respawns`
exercise these conflicts with and without a corpse. Run
`cargo test -p bace-runtime --lib deaths::retry` for the retry deadlines and
permanent error checks. These tests cover BetterACE's transaction handling.

## Evidence and limits

The local approved manifest `9e13cd054bc6c25935d5c912d38fd91c02e762ed0cc36e088f9bf3c0fd20b784` contained 43,913 template records. A property scan found 697 Destroy, 260 Slippery, 35,872 Normal, 7,084 Bonded and zero Sticky for property 33. The 17 Sticky values for property 114 belong to the separate Attuned rule. Examples include Iron Blade Aegis (43130, Attuned and Destroy), 8874 (Attuned and Slippery), and Raider Lightning Arrow (38849, Attuned only). The two Destroy templates with ItemType Container are chests 37176 and 72963. These counts include non-player templates. Bonded status 2 and a portable Destroy bag are synthetic test cases.

Only Normal non-currency stacks reserve a possible split identity. This avoids trying to split Destroy projectiles such as 47068 and 48262. The freezing step checks both property values on a newly split unit against its source.

Run the focused checks with

```sh
cargo test -p bace-interactions --test death_items
cargo test -p bace-simulation --lib kernel::player_death
cargo test -p bace-runtime --lib deaths::output
cargo test -p bace-runtime --test player_death_saves
cargo test -p bace-runtime --lib only_ranked_stacks
```

The tests cover compiled ACE ordering vectors, status combinations, durable row validation, live receipt rejection and adoption, mixed private and observer message order, and corpse contents. The ordinary corpse work does not extend the separate NoCorpse or Olthoi selection rules. Live retail-client rendering remains unverified.


With the approved DATs and accepted pack, run
`cargo test -p bace-runtime --lib attuned_only_corpse_loot -- --ignored`.
The UDP fixture changes only a private golem's drop and health. It loots
ten unmodified arrows (38849), checks their stored properties, and tries
a full drop and a nine-unit ground split. Both produce 0x426 before landing
or animation preparation. The fixture checks unchanged item bytes and revision,
then confirms ownership in SQLite after logout. This replay covers the
creature corpse pickup path. The player corpse transfer has separate
simulation and persistence tests.

## Equipment sets on death

At ACE `47edade3`, `Player_Death.cs` lines 520–566 dequip a whole lost
piece and leave a retained equipped stack in place when splitting.
`Player_Inventory.cs` lines 396–415 call `DequipItemFromSet` after the
Unwield sound and before DeleteObject. `Player_Spells.cs` lines 142–185
and `WorldObject_Set.cs` lines 149–182 compare the old and new tiers by
spell ID, dispel by spell and set, and cast newly active effects from the
last remaining member in equipment order. Item mana does not gate this
comparison. The first member determines whether the tier uses levels or
piece count.

BetterACE applies these changes to a candidate player registry in loss
order before deriving restored vital maxima. When a shared spell would
keep a removed caster, BetterACE also moves that spell to the last
remaining member, preserving its layer and timing. This avoids a stale
caster at login (see ACE `Player_Spells.cs` lines 535–589). The death
save checks the private spell changes against equipped set IDs and the
final permanent rows. Only a matching receipt publishes the new state.
Observers see the dequip without the owner's private spell changes.

Run `cargo test -p bace-simulation --lib equipment_set` for the compiled
ACE tier vectors. The death suites above exercise the retail set 5
transition from four pieces (2575, 2572) to three (2575, 2579), using
synthetic modifiers to test vital restoration. They also cover sequential
Destroy and Slippery losses, level-based tiers, identical spell IDs from
different sets, save validation and private message ordering. The death
path supports player-targeted set spells. It rejects a newly activated
item-targeted set effect, which was absent from the reviewed retail set
definitions.

The same ownership check applies when a player puts away a set piece.
ACE Player_Spells.cs lines 142–185 compares tiers, and lines 535–589 audit
permanent effects at login. BetterACE preserves a shared spell's layer and
timing and updates the caster when that item is unequipped. The simulation
registry tests check the 28 ACE cases separately from these extra updates.

### Multiple equipped losses and private spell removal

ACE `47edade3` iterates every qualifying item in `Creature_Death.cs`
lines 665–685. The corpse-free delivery now checks each selected world
root against the receipt and accepted position before updating appearance.
It follows the selected order, retains other equipped children and sends
one final burden. A spellbook or bonus health on the item no longer
prevents its delivery. As with ordinary losses, the final model is reused.

`Creature_Equipment.cs` lines 430–453 and `Creature_Magic.cs` lines
154–164 put silent item spell dispels after the appearance broadcast
and before clearing the wielder. The owner sees only the layers that
survived the initial purge and were removed by dequip.

`cargo test -p bace-runtime --lib deaths::output` covers multiple roots,
a stale second receipt, spell retention on death, private dispel order,
observer indices, retained attachments and the pinned world-drop trace.
Live multi-item rendering and a second queued death remain unverified.

### Login with an old set caster in the pack

ACE `Player_Spells.cs` lines 540–584 look for a set caster in all
possessions and calculate active tiers from worn pieces. Login now
provides the possible spells even for a set stored entirely in a pack.
That permits the audit to remove an obsolete effect without failing login.
The restore test covers set 5 spell 2575 with zero, one and two pieces
worn. The progression save tests retain the error for missing assets on
a permanent spell that needs them.

### Ordinary player effects from lost gear

ACE `Creature_Equipment.cs` lines 440–448 walks the item's spellbook,
skipping its ProcSpell (`WorldObject_Weapon.cs` lines 952–955).
`Creature_Magic.cs` lines 154–164 checks the target, spell and caster.
The death augmentation may preserve a beneficial timed effect cast by
that same item. Caster identity alone cannot identify a worn spell.

`dequip_removes_player_spellbook_entries_but_retains_unrelated_timed_casts_and_procs`
checks an independent activation, a proc, a different caster, an item-only
effect and a legacy player aura. For a legacy owner lacking physical
equipment metadata, BetterACE restricts ordinary caster cleanup to permanent
rows. This fallback cannot identify the original spellbook.

### Surviving equipment at respawn

ACE `Player_Death.cs` lines 520–566 and `Creature_Equipment.cs` lines
378–406 remove the lost item from the worn roster and its derived stats.
BetterACE prepares the resulting combat, skill, magic and vital inputs
before saving. A split keeps the worn remainder with its new revision.
A missing or stale profile blocks completion. The simulation installs the
result only for the matching receipt.

For lost health gear, `Player_Inventory.cs` lines 408–415 and
`Player_Vitals.cs` lines 210–224 send private GearMaxHealth and current
health before deletion. BetterACE sends one final pair for the committed
roster. Health stays zero until the separate respawn update. The same
private correction applies to a world drop without a corpse.

The approved DAT avatar test in `tests/player_assets.rs` exercises
`/die` with health gear and checks missing, stale and accepted profiles.
The save tests check the frozen value against surviving equipment.
The mixed loss output test checks the private pair and observer indices.

### Death position and timing

In ACE `Player_Death.cs` lines 185 and 224–235 the Dead animation
precedes corpse creation and teleport. With the approved avatar assets
the accepted position changed by about half a meter during that motion.
The first position failed the world's exact corpse placement check.

BetterACE waits for the authoritative motion token and epoch to complete
before freezing a position for a corpse or a world drop. A pending
capture retries on the original operation. No placement tolerance was
added. The client still receives Dead after the save receipt and gets
the full animation duration plus one second before teleport. Waiting
for the server motion first can increase the time to that client update.
The avatar test verifies that the position changes, the early capture
waits, the final capture succeeds, and the player completes respawn.

### Effects on the lost object

ACE `Creature_Equipment.cs` lines 394 and 440–448 deactivate the item
and remove known non-proc spells. `WorldObject_Magic.cs` lines 2198–2201
clear IsAffecting. The item-target rule comes from `Creature_Magic.cs`
lines 154–164. BetterACE checks the item's own spellbook and caster,
keeps outside buffs and commits both the registry and Bool56 with the
placement. Losing the object also releases its previous owner's mana
records.

`item_registry_stages_only_its_own_worn_spells_until_exact_reservation`
checks the reserved registry. The save regression
`death_deactivates_only_the_lost_items_worn_spells_in_the_same_snapshot`
checks the frozen result and rejects stale edits.

### Login changes during death delivery

The simulation binds the start message to the original session. BetterACE
holds the message while that session is disconnecting. After a confirmed
detach or a replacement login the old private updates retire without
using the new session's counters. Corpse and world-drop visibility still
have their own pending deliveries. The runtime output tests queue an
obsolete death before a current one under output pressure, then check
the motion bytes and the separate world records after a login change.
