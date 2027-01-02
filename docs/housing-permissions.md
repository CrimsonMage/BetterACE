# Dwelling access and ownership

An owned house carries its own guest list. A guest grant represents entry
permission. Storage requires a separate bit. Opening the house to the
public gives no storage rights. Characters on the owner's account obtain their
access from account membership and appear separately as roommates.

The live owner panel handles named invitations and removals, individual and
bulk storage grants or revocations, clearing all guests, requesting the full
guest list, changing public access and empty-hook visibility, and granting or
revoking allegiance guest and storage access. The server resolves names before
proposing a change. Granting storage can add a guest. Inviting a guest again
preserves existing storage access. Revoking storage retains guest access.
The owner receives an updated `UpdateHAR` record after commit. An unchanged
invitation or a list query leaves the access generation alone.

The simulation derives the monarchy from current allegiance membership for
the owning character. Instance property 26 identifies the guest row representing
the monarchy. The access record exposes this row through the allegiance flags.
A bulk storage change applies to the current list.
If the monarch also owns the dwelling, members only inherit the permissions
on the group row. The owner's automatic storage access remains personal.

The client sends `@allegiance house` actions through `DoAllegianceHouseAction`
(0x0042). A Castellan or the monarch can request status, open or close guest
access, and open or close storage in the monarch's villa or mansion. The
simulation checks the entered session, officer level and current monarch
before a lookup and again before authorizing the operation. The officer gets
a status message without the owner's personal guest list. A repeated grant
or revocation returns the existing status without a write.

After a commit, online guests receive direct notices of personal invitations,
removals and storage changes, including bulk changes. A notice belongs to the
original session. Removing a personal guest can also boot that character.
Closing public or allegiance access preserves remaining guest permissions.
Revoking storage alone leaves entry intact and invalidates the storage view.
See [house finder and activation](house-finder-and-activation.md) for property
and travel limits.

## Durability and expiry

The existing `HouseSaveV3` aggregate retains identity, generation, public access,
hook visibility and guest permissions. Permission values 1 and 3 represent guest
and guest with storage. Durable transactions compare the prior owner and access
generation against the proposed state. Access changes must advance the generation
once. Losing or transferring ownership clears every grant, including the monarchy
and public access. A new owner inherits stored contents under BetterACE's
retention policy. An old storage view cannot authorize a transfer. SQLite checks
the current generation and effective storage permission at transfer.
A validated guest can move items with the dwelling as a read-only participant.
Writing the dwelling itself still requires the owner lease.

The server rejects owner commands if the linked dwelling, Slumlord, type,
house identifier or required payment metadata cannot be resolved. A missing
ownership row yields `YouMustOwnHouseToUseCommand` for access commands. Missing
optional HouseStatus defaults to active. The current live adapter enables rent
and uses each house's maintenance flag. No shard override was added.

After a committed offline eviction, maintenance submits the dwelling ID and
committed generation to the simulation owner. The simulation closes stale
storage and hook views. A full queue retains this work.
Maintenance awaits the matching acknowledgement before revealing empty hooks
and accepting another housing operation. Retries do not repeat the rent write.

Character age and death timers can fall due between housing reservation and
snapshot capture. The simulation defers those revision changes and accounts for
elapsed intervals after releasing the reservation.

## Walking through restricted cells

The simulation reads the latest committed account, public, guest and
monarchy grants for the restriction named by the destination cell. A swept
crossing consults only adjacent DAT portals. The player must be entered,
and allegiance membership is checked at movement time. A vacant dwelling
has no guest grants. Revocation blocks the next crossing. An occupant
already inside is not forcibly teleported.

The world keeps the same 64-entry per-sweep limit as explicit cell grants.
The permission read allocates no storage during the sweep. The simulation
retains each observed dwelling's latest generation so an old region load
cannot restore revoked access. This adds a record per visited owned
dwelling, with at most 128 guest IDs per record. The offline eviction
acknowledgement clears both the movement grant and older inventory views.

The numeric checks in `bace-simulation/src/housing/barriers.rs` cover account
and guest access, allegiance changes, a wrong house and stale reload.
`bace-world/tests/projectile_geometry.rs` tests the same player crossing a
restricted threshold with and without permission. Direct teleports, automatic
inventory approaches and house-specific portal behavior use separate paths.

## Sentinel barrier toggle

At ACE `47edade3`, `Command/Handlers/AdminCommands.cs:423–429` routes
`@mrt` to `WorldObjects/Player.cs:663–680`. The issuer receives a Broadcast
confirmation. Public Bool 25 updates the player and observers. Later creates
use `ImmuneCellRestrictions` (0x00400000, `WorldObject_Networking.cs:873`).
`Physics/Common/WeenieObject.cs:273–276` checks the bypass during movement.

BetterACE requires an entered character with Sentinel or higher account
access and the corresponding in-world authority or authorized account
override. The toggle applies to restricted cell crossings. Collision and
portal geometry still apply. ACE clears the saved privilege on downgrade
(`Managers/WorldManager.cs:161–174`). BetterACE also starts each new
session with bypass off. Losing authority revokes the toggle. No guest
or ownership record changes. See [storage and hooks](housing-containers.md).

`kernel/staff/mrt_tests.rs` checks permission changes and swept portal
crossings with the toggle off, on and revoked. The runtime test
`sentinel_mrt_toggles_public_property_and_private_broadcast_over_udp`
checks both transitions in a session using the approved pack and DATs.

## Compatibility evidence

The official ACE pin is `47edade3bd3f6044b676d4eb877c4965c7eda62b`.
The following paths are relative to `Source/ACE.Server`.

- `WorldObjects/Player_House.cs` defines guest, allegiance, storage and hook commands.
- `HandleActionDoAllegianceHouseAction` in that file uses
  `ACE.Entity/Enum/AllegiancePermissionLevel.cs` for officer authority.
- `WorldObjects/House.cs` defines `MaxGuests` as 128 and checks access.
- `Network/Structure/HouseAccess.cs` defines roommates and allegiance flags.
- `Network/GameAction/Actions/GameActionHouse*.cs` and
  `Network/GameEvent/Events/GameEventHouseUpdateHAR.cs` define the messages.

The `bace-wire` golden fixtures `housing.csv` and `housing_output.csv` cover
the wire contracts. `bace-housing/tests/lifecycle.rs` covers ownership transitions,
monarchy grants and the guest limit. `bace-simulation/tests/housing.rs` covers
pending and committed receipts, stale sessions and officer delegation.
`bace-db-sqlite/tests/sqlite/placements/housing.rs`
covers rollback, restart, stale views and guest deposits and withdrawals.
`bace-runtime/tests/game_housing.rs` covers offline maintenance. The opt-in
`authenticated_dwelling_purchase_rent_and_renewal` test exercises owner commands
over authenticated UDP with the approved data pack. Its checks include guest
IDs, names, storage bits, public flags and rejection after abandonment.

The opt-in `authenticated_guest_permissions_and_mounted_soundmaker` test uses
two entered sessions and checks direct notices, storage revocation, hidden
hook access, owner list updates, nonmember command rejection and visitor
removal from the dwelling. These tests do not exercise the retail UI.
