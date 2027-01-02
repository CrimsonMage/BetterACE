# Housing containers

Pinned ACE `47edade3` supplies the references in
`Source/ACE.Server/WorldObjects/Storage.cs` and `Hook.cs`
(`CheckUseRequirements`, `MotionPickup`), `Container.cs`
(`SendInventory`) and `Player_Inventory.cs`
(`HandleActionPutItemInContainer`). BetterACE uses the existing retail
inventory messages and the existing server motion and collision checks.

* Linked storage and hooks are static world inventory roots. The first
  admission writes the empty roots with a world epoch and version checks.
  A later activation must reuse their rows and children. A client cannot pick
  up the static root itself.
* The owning account may open a visible hook. Storage access also permits
  explicit storage guests and authorized allegiance members. Public entry
  alone confers no storage rights. A vacant house grants neither kind of
  access, including to an earlier owner.
* A live view belongs to one character, account and session at a time.
  A new viewer must open a fresh view. Closing, leaving, a change in access
  generation, or stale region evidence prevents use of the old grant.
  Inventory commits carry the house generation for transactional revalidation.
* A hook accepts one eligible item. BetterACE additionally checks the item's
  hook mask (Int 151) against the mount and its item type (Int 1) against the
  hook's accepted types (Int 152). A missing mask grants no access. Split
  and merge deposits into hooks are unsupported.

## Staff access

ACE `Hook.cs:54–69` and `Storage.cs:48–74` check the housing bypass.
An authorized [`@mrt` session](housing-permissions.md#sentinel-barrier-toggle)
may open linked storage or a hidden hook without a guest grant. Hook use
still excludes Olthoi. BetterACE requires an occupied dwelling even for
staff. Range, obstruction, view generation and hook item rules still apply.

The simulation tracks views that require the bypass and closes those views
on revocation. SQLite checks the actor, lease, account, current enabled
staff rank and ownership generation in the placement transaction. A staff
operation has a distinct receipt so it cannot be replayed as a guest operation.
`bace-db-sqlite/tests/sqlite/placements/housing/staff.rs` exercises deposits,
withdrawals, stale authority, replay and an unchanged dwelling record.
`kernel/housing/containers/tests.rs` checks the session and view lifetime.

## Verification

The simulation tests named `house_container_` exercise permission and
view revocation boundaries. The opt-in runtime test
`authenticated_owned_storage_and_floor_hook` uses approved DATs and pack
templates for storage 9687 and floor hook 11697, with a synthetic dwelling
and a fixture payment stack tagged for floor display. It checks the
serialized inventory exchange against SQLite. The opt-in
`authenticated_guest_permissions_and_mounted_soundmaker` uses the pack's
soundmaker 11935. It checks that an uninvited character cannot trigger it,
both clients hear the sound after invitation, the guest never receives the
item, and the item remains stored in the hook. The same session checks
storage denial, grant, opening and revocation. Ambiguous or cross-region
parent links remain unsupported. See [hidden hook activation](house-finder-and-activation.md)
for mounted book and Hooker limits. These tests do not verify retail rendering.

## World display and contact

ACE `Hook.OnAddItem` and `WorldObject_Networking.CalculateObjDesc` supply
the occupied model, scale, placement and visual tables. BetterACE sends an
UpdateObject under the original hook identity. Withdrawal restores the empty
model. The approved region tests load the apartment block 0x0200, restore
its authored hook poses, and project a Round Shield from a test save.
The UDP test inspects both the container exchange and the registered model.
The observer test checks the update opcode and GUID. Supported
[mounted emotes](house-finder-and-activation.md#mounted-emotes) use the
hook as a proxy. Material-specific name decoration remains unsupported.

ACE `PhysicsObj.FindObjCollisions` and `FindObjCollisions_Inner` distinguish
Ethereal from IgnoreCollisions. PropertyInt 93 supplies the base flags and
PropertyBool 13 and 11 override the two bits independently. The spatial
owner retains the model and the collision shape for static world checks.
An ethereal template supplies no push obstacle to player movement or
teleport placement. Mobile NPCs retain locomotion. Door motion hooks own
live door solidity. World inventory anchors remain stationary and do not
push actors. This does not establish parity for all collision events,
projectile contacts or dynamic changes to physics flags.
