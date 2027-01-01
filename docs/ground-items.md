# Ground item visibility

At ACE pin `47edade3`, [Player_Inventory.cs](https://github.com/ACEmulator/ACE/blob/47edade3bd3f6044b676d4eb877c4965c7eda62b/Source/ACE.Server/WorldObjects/Player_Inventory.cs#L1437-L1513)
places a dropped item 1.1 units ahead using physics. The owner receives
the container clear, move-to-world event and position. The pickup path
at lines 1067–1095 changes custody and invokes the corresponding emotes.

BetterACE starts a centered item's collision spheres tangent to the
player's foot plane so a Pyreal does not start embedded in the floor.
The normal geometry sweep and accepted placement still gate publication.
On commit, the region tracks its saved root and visibility receives the
item model from the same saved qualities and prepared assets. Only an
accepted simulation view supplies the pose for an observer's create.

The dropper already has the item. Its first visibility admission reuses
the object. Other observers, including players arriving later, receive
a normal create. Pickup retires public knowledge for everyone, preserving
the container object for the acquiring session. The retained retirement
queue also keeps its projectile reuse barrier.

The ignored runtime test `two_players_observe_drop_pickup_and_late_entry`
uses two authenticated UDP sessions, the approved world pack and DATs
and a private SQLite store. A 100-Pyreal stack crosses between accounts
and returns with the same identity and quantity. It checks cell and XYZ
against the committed placement, one create per observer, no duplicate
create for either dropper, removal for observers and no picker delete.
A third drop lets both accounts request the same stack before either
receives a reply. Exactly one placement, one refusal and one saved owner
are required. The companion test `two_players_swap_bag_and_nested_stack_on_ground_twice`
passes a bag with 100 Pyreals in both directions, checking the child
description and inventory counters on both accounts. These are server
and wire tests. Retail rendering and sloped surfaces remain unverified.

## Transfer checks

ACE `Player_Inventory.cs` lines 1089 and 1445 broadcasts from the
player. In `ACE.Entity/Enum/Sound.cs` lines 148–149 pickup is 0x8F and
drop is 0x90. The wire test checks the F750 actor, sound and volume for
the owner and a nearby observer.

For a nonempty bag, the contained items keep their immediate parent but
change effective custody. Each previously saved child participates in
the placement receipt with a checked revision increment. A stale or
incomplete receipt cannot change the inventory. First publication of
transient generated contents keeps its existing revision policy.

The private sequence map releases the dropped root and contained items.
The visible root retains the dropper's counters for the lifetime of
that ground object. A player who sees the root can pick it up without
a second create. A different player receives fresh private counters.
Previously hidden children arrive with the private ViewContents result.
An immediate pickup before the first public view still removes the
item for the previous owner. A new drop waits for outstanding retirement
work on that ID to enter the reliable queue.

For [direct ground wield](interaction-emotes.md#picking-up-directly-into-an-equipment-slot)
the picker retains the same object. The observer retires its ground
representation and receives the new equipped child with its parent.
An invalid slot leaves the ground placement and both views intact.

Run each opt-in test as its own process with the approved assets and
world manifest. The runtime installs its treasure tables once per process.

```sh
cargo test -p bace-runtime --lib two_players_observe_drop -- --ignored
cargo test -p bace-runtime --lib two_players_swap_bag -- --ignored
cargo test -p bace-runtime --lib two_players_wield_ground_coin -- --ignored
cargo test -p bace-runtime --lib two_players_wield_ground_training -- --ignored
cargo test -p bace-runtime --lib pickup_before_first_visibility_read
cargo test -p bace-simulation --lib inventory::generated
```
