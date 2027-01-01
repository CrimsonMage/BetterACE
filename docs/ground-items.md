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
This is a server and wire test. Retail rendering, sloped surfaces and
simultaneous competing pickups are outside this fixture.
