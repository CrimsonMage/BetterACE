# bace-db-sqlite

Implemented: SQLx SQLite pool, migration, binary candidate publication journal, accepted heads, rejection diagnostics, opaque entity snapshots, CAS writes and idempotent atomic multi-object operations. SQL and connections are confined to this adapter.

The runtime selects [CP05](../../../docs/journal-v5.md) by default via
`with_player_journal`. The adapter dispatches player methods to one native
handle shared with its reserved writer. Content and pack metadata stay in
SQLite. A plain connection retains the SQLite implementation.

In SQLite mode a store and its reserved save writer share a FIFO mutex for player lease,
login-instance and owned snapshot transactions. Each obtains a connection
from its own pool before requesting a turn. This keeps spare save capacity
independent of readers and prevents the busy timeout from deciding fairness
between those writers. Other stores and other write paths still contend at
SQLite. Immediate transactions, full WAL synchronization, revision checks
and uncertain-commit handling remain required.
The [original durable group probe](../../../docs/login-performance.md) and
[owned save comparison](../../../docs/journal-performance.md) run only in tests.
The grouped comparison uses the production lease, ancestry, identity and write
checks in one immediate transaction with per-owner savepoints. Any SQL failure
aborts the entire group. Definite owner conflicts roll back only that savepoint.
The live SQLite worker commits individual owner batches. The CP05 adapter
forwards [bounded groups](../../../docs/journal-groups.md) to the journal.
The [entry benchmark](../../../docs/journal-rolling.md) uses one recursive
read-only SQL statement on a fixed-lease fixture. The concurrent profile uses
a separate reader connection. Production login fencing and repair remain
in the existing inventory loader.

Direct SQL writes use the candidate views. An insert into
`content_candidates(wcid,class_name,weenie_type,payload)` assigns one revision
per row through a trigger. Native profile and mapped candidate views behave the
same way. The adapter's batch methods commit grouped edits as a single
publication. All writers use one commit-ordered durable journal. Candidate rows
are immutable.

Poll `pending_publications(0, limit)` on startup/reconnect. The caller must decode and validate the complete candidate catalog and matching scalar identities before `accept_validated`; rejected candidates use `reject` and later independent publications continue. Accepted heads survive rejection/restart. No JSON is stored. `active_content` loads accepted heads in one statement. Runtime catalog preparation and bounded tick delivery are implemented separately in `bace-runtime::publication`; a notification listener, tombstones and publication latency monitoring are not implemented here.

`save_batch` commits complete aggregate snapshots atomically with CAS versions. `valuable` additionally records a durable operation ID and internally generated SHA-256 request fingerprint in the same transaction. Reusing an ID for another request fails. Repeating the exact request after commit returns `AlreadyCommitted`; `resolve_operation` retrieves the committed fingerprint. Participants must remain reserved until the outcome is known. `CommitUncertain` explicitly requires resolution before retrying. An absent operation while the original transaction may still be in progress is not proof of rollback: repeat only the same operation ID and request. Routine uncertain commits must be reconciled by loading the object version and bytes while overlapping writes remain blocked.

The `AccountRepository` implementation persists fresh Argon2id PHC records supplied by `bace-auth`, atomically enforces canonical-name uniqueness and always creates Player/non-disabled accounts. It never verifies passwords in the SQL adapter. Names use exact canonical-string uniqueness with binary collation; invalid persisted hashes/access levels fail explicitly. No account migration or first-account automatic promotion is implemented.

This adapter does not implement trade gameplay, network session policy or simulation. Relational inventory ownership and frozen identity checks are implemented below; runtime owns bounded asynchronous save workers.

Run `cargo test -p bace-db-sqlite`. Tests create temporary files using the
bundled SQLite engine. Existing PostgreSQL operators are responsible for their
data conversion. Binary payload versions remain independent of this schema.

Additional foundations: mapped manifest metadata with parent-CAS acceptance (`accept_mapped`, `active_generation`), paged candidate reads, character ownership epochs/login/logout fences, fenced single-character saves and idempotent semantic offline XP receipts. Files must be validated and durable before mapped acceptance; the pack worker owns those file operations. Offline XP currently updates a capped cache only: full allegiance propagation, online consumption and session integration are not implemented. See `docs/persistence.md` for limits and ownership contracts.


## Gameplay durability expansion

The native schema includes relational item/container slots, account-owned player
identity, housing ownership, and persistent player/dynamic ID allocation. World
content stays in aggregate disk `.bace` packs: SQLite stores accepted manifest
metadata, not a copy of the imported world tables.

`create_player` atomically reserves account/name/slot and saves a frozen character
with all starting items. Automatic slot selection uses the lowest vacant slot
inside that transaction. The exact creation request can be retried after the
account fills because the receipt is checked before allocating a slot.

The retail creation worker freezes one-based starter ordinals. Only
`create_player_with_starters` accepts them. After checking the receipt it
assigns up to 1,023 dynamic IDs and writes the assigned snapshots, ownership,
receipt and counter in one immediate transaction. A rollback discards all
claims. Replaying the same frozen proposal after an uncertain commit checks
the receipt before touching the counter. Allocation probes at most the item
count plus 1,024 candidate IDs from the current high-water mark, skipping
imported rows and failing closed on exhaustion. The player ID itself is still
reserved separately. An unsuccessful request can leave a player ID gap.

In `tests/sqlite/creation_conflicts.rs`, two concurrent creations with two
and three items, 32 post-allocation slot conflicts and an exact replay after
restart advance the counter by five. The former BetterACE runtime's fixed
1,023-ID reservation for each of those 34 initial attempts would consume
34,782 IDs. These figures describe this test workload and the old BetterACE
policy. They do not measure ACE throughput. The runtime creation tests also
check the assigned inventory against the counter and a missing-asset refusal.

### Retail identity provenance

The reference is official ACEmulator/ACE at
`47edade3bd3f6044b676d4eb877c4965c7eda62b`. All paths below start in `Source/`.

* `ACE.Entity/ObjectGuid.cs:21–55` defines the unsigned 32-bit Full value
  and player, static and dynamic ranges. The dynamic range is
  `0x80000000..=0xfffffffe`. `ACE.Server/Managers/GuidManager.cs:44–90,
  126–181,206–251,292–295` initializes from database maxima and sequence
  gaps. Dynamic requests first try a queued GUID older than 360 minutes,
  then a gap, then the counter.
* `ACE.Server/WorldObjects/WorldObject.cs:837–895` guards repeated
  destruction, destroys contents and equipment, removes world membership,
  requests database removal and queues eligible GUIDs. See also
  `WorldObject_Database.cs:83–96`. Removal can be queued, so the recycle
  call by itself provides no durable deletion acknowledgment.
* `ACE.Database/ShardDatabase.cs:56–105,384–419` queries maxima and gaps
  and removes Biota rows. `Models/Shard/Biota.cs:14` and
  `Models/Shard/BiotaPropertiesIID.cs:14,24` store the object, owner and
  referenced value as unsigned 32-bit numbers.
* Under `ACE.Server/Network/`, `Extensions.cs:119–121` reads a UInt32 and
  writes Full. `GameAction/Actions/GameActionUseWithTarget.cs:10–11`,
  `GameActionIdentifyObject.cs:9`, `GameActionTargetedMeleeAttack.cs:8` and
  `GameActionTargetedMissileAttack.cs:9` read unqualified aliases.
  `ACE.Server/WorldObjects/WorldObject_Networking.cs:50–58,419` and
  `Network/GameMessages/Messages/GameMessageDeleteObject.cs:10–12` emit
  object aliases with separate instance sequences. See the official
  targeted missile vectors in `bace-wire/tests/fixtures/missile.csv`.
  This is evidence for that action, without a claim of whole-client parity.

### BetterACE internal object keys

`ObjectIdentity` pairs an independent 64-bit `ObjectGuid` with the 32-bit
`EntityId` used on the wire. Migration 0003 backfills legacy snapshot aliases
without rewriting their payloads. An insert trigger assigns a permanent
positive key above `u32::MAX` inside every snapshot materialization transaction.
Rollback discards the mapping. No key row is created for a reserved block or
an ephemeral projectile. The table pins both directions and rejects rebinding.
Its cost grows by one row and unique alias index entry per durable object.
`tests/sqlite/object_guids.rs` covers both directions, restart, and mismatched
save guards. The roster migration suite exercises an existing database.

Login reads each GUID with its snapshot under the existing character or
inventory fence. The separate bulk lookup accepts up to 4,096 distinct aliases
and returns all mappings in input order. Routine batch writes and uncertain-result
resolution check supplied actor and item identities inside the writer
transaction, in addition to the lease and revision. Older alias-only writes
and payload references still rely on immutable mappings. For post-login acquisitions, the online save owner records a checked serial
at committed hierarchy adoption, reads at most 1,024 keys per indexed query
and retains one outstanding query. Permanent pinning makes the post-commit
read safe. Transfers between reserved online actors preserve the serial.
Removal and reacquisition invalidate old results. Failed reads retain dirty
age and report degraded health. Waiting items do not occupy save dispatch
slots. The original batch retains qualified changed-item guards through
uncertain resolution. Lock-only ancestors still use immutable aliases.

Live projectiles and combatant bodies share a checked world counter.
The high bit selects the transient namespace, bits 32–62 hold the durable
world execution epoch, and the low 32 bits hold a nonzero serial. Epoch zero
is reserved for isolated in-memory harnesses. Exhaustion fails admission.
This costs two counters per world, an additional 64-bit value in projectile
tracking and lifecycle records, and one 64-bit key per combatant body.
No database round trip is needed per shot. Each player body gets a new key
even on reentry with the same durable GUID and session generation. Queued
physical attacks, approach, repeated swings, retained cleaves and missile
flight preparation check the original target body. A submitted shot keeps
its accepted trajectory. Subsequent collision selects the actual struck body.
Damage events compare NPC incarnation or player session generation before
notices and death planning. Player routing still uses the session generation. A restored creature receives a new live
lifetime while its durable snapshot key remains unchanged. Neither value
replaces a durable death operation receipt or a retail instance sequence.

### Identity owner audit

The following line references are relative to `Source/ACE.Server/` at the
same pin. An independent key is assigned when a durable snapshot first
commits. That does not implicitly qualify every embedded alias or operation.

| Owner and ACE source | BetterACE comparison and remaining alias use |
| --- | --- |
| Static doors, `WorldObjects/Door.cs:24,96–98,119–147` | Authenticated session and door animation generation gate use and motion hooks. The static target is the authored alias. No independent durable GUID comparison on a door click. |
| Region roots and generators, `Factories/WorldObjectFactory.cs:293,355–360`, `Entity/GeneratorProfile.cs:215,252,561` | Generator incarnation, revision and child origin fence lifecycle work. Admitted combatants also compare a transient body GUID. Ordinary noncombat roots, children and equipment still use their authored or allocated aliases. |
| NPC death, corpse and loot, `WorldObjects/Creature_Death.cs:104,133–134,428–513,657–680`, `Corpse.cs:155–194` | NPC damage checks the target lifetime. Durable placement checks the execution epoch, death receipt, versions and placement. Victim, killer, drops, corpse removal and the invisible receipt marker still rely on pinned aliases. |
| Player death and drops, `WorldObjects/Player_Death.cs:231,347,535–585` | World epoch, player lease, exact operation and ownership changes protect corpse placement and stack changes. The durable payload still references aliases. |
| Physical projectiles and temporary magic | World and runtime compare the transient GUID for projectile lifecycle work. Portal and spell references can still carry an alias. Unused pool credits stay with their owner until shutdown. |
| Vendors, `WorldObjects/Vendor.cs:153,400,656,731–739` | Vendor revision, marker, stock trees and placement receipts refer to pinned aliases. The online owner obtains buyer item keys after the receipt. |
| Inventory, `WorldObjects/Player_Inventory.cs:212–223,2243,2390,2849`, `Network/GameAction/Actions/GameActionStackableMerge.cs:13–17` | Split, merge, gifts and crafting use leases, versions and receipt checks on aliases. Routine changed-item snapshots carry keys loaded at login or after acquisition. |
| Housing and allegiance, `WorldObjects/House.cs:27,45,118–134`, `Player_Allegiance.cs:66–103` | House ownership/access generations, allegiance revisions, leases and receipts gate updates. Guest, patron, monarch and chat-room references remain aliases. |
| Pets | The pending combat pet has a fresh body key before the charge is reserved. Its device and owner links remain aliases. |

Before any durable alias can change owners, receipt and reference formats
must carry exact keys through each remaining boundary. Delayed player events
that retain only a session generation need a separate admission stamp if they
can survive same-session roster return. A session generation alone cannot
prove that a queued action still names the current body.

BetterACE never scans for free historical aliases after restart. Neither a
missing snapshot nor elapsed time establishes that an alias is safe.

The simulation keeps one narrower optimization local to the combat owner.
On a cancelled or faulted physical windup it consumes the unique attack
operation and returns its projectile ID to the existing bounded combat pool
only before submission and launch. Such an ID has never entered a client
projection or durable ammunition operation. A full pool leaves it spent.
`combat/fault_tests.rs` alternates 64 cancellations and faults using one
supplied ID, then submits and launches it once. Returning a windup requires
at most one push into the existing preallocated queue, with no timer, lock
or I/O. It never decrements SQLite's counter or recovers unused pool entries
across restart.

### Exclusive projectile leases

Migration 0004 starts with an empty projectile table. Physical and spell
projectiles share this pool. Each row costs one primary key and one partial
epoch index entry until the instance counter is exhausted. Snapshot inserts
and projectile claims exclude each other in both directions. Players, items,
portals, other durable objects and historical gaps never join this pool.

The trusted runtime supplies exact retired leases after its observer and
session checks. In one immediate transaction `claim_projectile_aliases`
checks the world epoch, elapsed quarantine and prior instance of the entire
batch. Each renewal increments the persisted 16-bit instance. Instance 65535
is the final issue. A conflict rolls back the batch. Uncertain claims remain
unavailable in the current execution. An exclusive new owner can reclaim
previous epochs after three hours of its own uptime, including unused credits
and claims left by a crash. No wall clock or shutdown timestamp is trusted.
A refill returns up to 64 IDs. Eligible renewals work even at the end of the
dynamic range. Only fresh reservations advance the general counter.

This is a BetterACE policy change from the pinned ACE queue described above.
The minimum interval is three hours. A live exposed session can extend it.
The SQLite integration tests in `tests/sqlite/projectile_aliases.rs` cover
the time boundary, restart, concurrent claims, exhaustion, stale-batch
rollback and snapshot exclusion. Runtime owns the exposure evidence.

Character deletion compares the exact offline roster identity and revision.
The account can restore it for one hour. An expired character cannot acquire
a login lease or hold a name or slot. Its archived identity and snapshots are
retained for housing, allegiance and other durable references.
`inventory_operation` checks every affected character's
online or offline epoch, source ownership, aggregate CAS and bounded ancestry;
slots are unique and cycles reject the complete transaction. Duplicate operation
IDs return their original receipt; changed requests reject. Existing generic
writers reject owned items/containers/houses, preventing a fencing bypass.
Creation now stores equipped starting clothes in the relational `equipped` column
when the frozen item explicitly names the player as Wielder. On the next Loading
lease, `load_character_inventory` repairs older version-one creation rows that
still have that marker but `equipped=0`. It holds the hierarchy and ownership
fences, writes a durable one-time repair receipt, and leaves carried items and
subsequently changed equipment alone.
Creation also assigns separate main and pack slots using pinned ACE
`RequiresBackpackSlotOrIsContainer` (container type 21 or bool 81). A Loading
lease repairs unchanged version-one starter packs placed in main slots, with a
separate durable receipt and no change to later item snapshots.

`save_offline` shares login's ownership lock, so either the offline update commits
before load or its stale lease rejects. `save_house` saves frozen permissions/rent
state under the online/offline owner's fence and an idempotent operation receipt.
Housing purchase/transfer policy and game UI remain separate gameplay work.
`WorldOwner` holds an OS lock on a sidecar of the canonical SQLite path and
advances the durable world epoch. Startup recovery fences past leases in
bounded batches while preserving durable snapshots.

`initialize_local_database` creates or opens `betterace.sqlite3` in the
chosen directory. Production connections enable foreign keys, WAL and full
synchronous commits. Use a local filesystem and enable foreign keys in direct
SQL sessions.

`load_character_inventory` traverses nested containers under the current Loading
lease and the hierarchy sequencer. Count, depth and total payload limits are
checked from indexed scalar metadata before fetching blobs; every returned item
retains its relational location and durable version. It returns no partial tree.
`save_owned_batch` writes existing dirty aggregates with sorted ancestor locks,
complete character leases and atomic CAS checks, while preserving relational
player/house identity. Clean ancestors participate without redundant writes.
These routine writes do not grow the durable operation journal; uncertain results
still require reconciliation. Generic save APIs remain barred from owned items,
characters and housing. Critical transfers keep their existing durable receipts.


`load_character_inventory` holds the Loading fence and hierarchy sequencer while
checking bounded scalar counts/depth/lengths before fetching nested snapshots.
`save_owned_batch` writes only dirty aggregates with CAS while locking clean
ancestors and their leases. It creates no per-routine-save operation receipts.
A shared final gate prevents player/account/name or house/owner identity changes
inside critical, routine, offline, online or logout payloads. Legitimate identity
changes require an explicit corresponding relational operation.

The native schema includes incremental native profile candidates/heads. Namespace 46/47
SQL inserts use the same immutable, transaction-ordered journal as weenie edits.
`pending_native_publication` returns one complete bounded batch or a capacity
error; `accept_mapped` advances both head families atomically with the manifest.
Legacy catalog readers/acceptance reject batches containing native profiles, so a
mixed SQL transaction cannot silently publish only its weenies. The mapped runtime
worker accepts bounded mixed weenie/profile batches as one generation. Migration
0021 adds source-row and ClothingBase candidates plus explicit tombstones to the
same journal. Reviewed inbox batches are fenced to the accepted manifest they
were compared against; stale previews cannot overwrite an intervening generation.

Explicit placement transactions now atomically compare world/contained/equipped/
removed locations with frozen snapshots, quantity changes, owner leases and durable
operation receipts. Separate main/backpack/equipment slots preserve client ordering.
World-cell tree reload includes nested bags and corpses with bounded scalar-size
preflight. Removing a nonempty container fails; corpse identity/death receipts are
preserved instead of decoded as ordinary item state.
Native PVE death placement transactions also carry a separate frozen kind-104
receipt. It is unplaced, tied to the accepted event ID and fenced world epoch,
and gives zero-drop NoCorpse deaths an exact durable write. The database rejects
marker ID reuse, placement changes for the marker, and attempts to write it
outside its matching world placement operation. Region restoration never treats
the receipt as a world item or generic creature.
SQLite BUSY results, including extended BUSY codes, identify placement attempts
that rolled back. The runtime can retry the same operation ID and frozen payload
after contention without treating it as a permanent conflict.

Housing lifecycle transactions change the nullable owner and access generation in
the same commit as player/payment snapshots. Abandonment/eviction retain contents;
unowned or stale storage views fail, while the next owner inherits contents.
A change of ownership clears all grants. Access changes advance the generation
once. Storage transactions verify actor identity and check owner account,
individual storage permission or current allegiance membership against the
monarchy's storage grant. Bounded maintenance pages expose offline leases and
frozen houses without creating physical actors. Static house links remain the
responsibility of the authoritative runtime view.

`load_world_item_trees` reads up to 1,024 cells in one transaction under the
world-item hierarchy lock, with the same item, depth and byte limits as a
single-cell read. Region activation uses this bounded read so empty cells do not
each require a database round trip.

Registered gameplay records cannot be overwritten by older schemas or a different
aggregate kind. Existing rare identities/key versions cannot be erased or changed,
and attempt/timer ordinals and effective time cannot move backward. Key fingerprints
are immutable versioned public metadata; secret master keys never enter SQLite.
Checks read bounded prior data and preserve snapshots/receipts on rejection.
Item schema 5's optional source CreateList destination is checked under the same
item CAS: a known origin cannot be changed or erased, and a legacy unknown origin
cannot be invented on migration. Placed V5 items load through the world-tree
reader; live item acquisition/writers must still adopt the schema before player
NoCorpse can use that origin.

Frozen schema3 item, corpse and house registries survive world-tree reload,
character inventory transfers and routine owned writes. The
`tests/sqlite/enchantments.rs` suite exercises real SQLite identity/lease
fences, exact idempotent transfer receipts, and rejection of older schema writers
without erasing stored timers or metadata. House timer revisions are produced by
the simulation owner; the database never advances enchantment clocks.

The accounts schema includes account revision CAS and the staff account-operation journal.
Account creation/access/password changes share one transaction with their durable
operation receipt. Fingerprints contain the salted password verifier, never the
plaintext password; receipts expose no verifier. Exact replay returns the original
result after later account changes. Independent SQLite tests cover stale CAS,
operation mismatch, rollback, reopen/replay and ordinary auto-created Player access.

The accounts schema includes nullable account creation seconds for source public-chat age
gates. Existing rows remain unknown; subsequent native and staff account inserts
receive the database's real transaction timestamp. `account_creation_time` is a
bounded authenticated-ID lookup and never synthesizes an age for historical rows.
The isolated SQLite regression verifies migration, unknown history, new
account timestamps and malformed/missing identities.

`lookup_player_identity` uses the existing canonical-name or player-ID index;
`lookup_player_identities` resolves at most 1,024 distinct saved-friend IDs in one
query. Results expose character ID, account ID and display name only, never
credentials or account names. Missing rows are explicit `None`/omitted batch
members. Runtime must keep pending action/session order until read completion.

Character ownership retains ACE's signed Int32 TotalLogins beside character ownership.
Only a successful fenced Loading-to-Online transition increments it. The exact
Online lease resolves its committed `OnlineLoginReceipt` after uncertain completion;
retries and aborted loads never increment again. Native pre-migration rows start a
new count history at zero because earlier aggregates had no login counter. Signed
counter exhaustion rejects before the Online transition, a documented hardening
against source overflow. Real SQLite tests cover races, abort/reconnect, restart,
stale receipt reads and exhaustion; the runtime projects the source ushort cast.

`staff_gag_operations` (migration 0020) journals exact player gag mutations. Both
online and offline writes share the character-ownership lease lock with login and
logout and compare snapshot versions. Offline edits additionally compare the full
frozen aggregate after removing only IsGagged/GagTimestamp/GagDuration and the
expected revision increment. Exact replay resolves before checking a newer lease;
changed bytes under an existing operation ID are rejected. No account credentials
or raw command text enter this journal.

The vendor schema stores an unplaced vendor stock marker under a unique
vendor-to-marker identity. `vendor_stock_operation` fingerprints the exact marker,
vendor version, item/player placement request and world epoch before committing
them in one transaction. It checks ordered stock references against contained
ItemSaveV5 trees, source identity and marker CAS; a failed tree or stale vendor
rolls back every row and the operation receipt. Exact replay returns the prior
durable outcome. A vendor must already have a durable aggregate at the expected
version before lazy stock can be admitted; transient-only vendors remain held.
`load_vendor_stock_forest` holds the inventory hierarchy sequencer, preflights
the 64 MiB aggregate bound and verifies every V5 tree against its relational
placement before returning a complete ordered cold snapshot.
`load_vendor_state` reads the V5 world vendor and optional ordered stock forest
under that same lock in one transaction. A purchase cannot commit between its
source version and marker reads; separate source/forest loaders remain available
for narrower callers. A real SQLite default-Buy regression commits player
V6 CoinValue, coin V5 debit, fresh V5 grant, vendor counters and marker V2 in
one receipt, then cold-loads their matched state. It also checks stale-CAS
rollback and exact replay. This storage proof does not establish live Buy output.

Fresh V5 constructed Creature/Cow roots enter through
`constructed_creature_promotion`, an exact world-epoch placement operation with
explicit ordered root identities. The transaction rejects missing V5 descendants,
incorrect equipped membership and unrelated death-roster IDs before its item
rows or durable operation receipt can commit. Ordinary placement rejects that
fresh V5 construction shape; V4 historical fixtures and mature item updates
remain readable. Cold restoration and simulation owner admission occur above
this adapter. BetterACE retains the documented deviation of preserving durable
generated equipment identities instead of ACE cold NPC equipment rerolls.
The relational graph verifies direct equipped membership and every death-roster
parent. It does not encode the source's equipment pass ordinal; the frozen V5
companion retains that order, and exact operation replay fingerprints its bytes.
For a nested constructed Creature/Cow, the outer death roster may include the
physically contained creature root, while inner equipment and its death roster
belong only to that inner owner. Both descendant bounds and the exact frozen
companions are checked before the atomic receipt; SQLite positive and
wrong-owner tests cover this boundary.

The account ban schema retains pinned ACE account-ban start, expiry, issuer and reason
beside the account's CAS revision. `apply_account_ban` journals the exact
Ban/Unban/Expire request and result in the same transaction; stale revisions,
early expiry and malformed reasons leave both account and journal unchanged.
`account_ban_verdict` gives a bounded login read with explicit missing, disabled,
active and expired states. Login must commit an `Expire` request before treating
an expired ban as cleared. `list_active_account_bans` pages active bans by
canonical name and resolves current issuer names without loading credentials.
The pinned ACE source is `SentinelCommands.HandleBanAccount/HandleUnBanAccount/
HandleBanlist`, `AuthenticationHandler.HandleLoginRequest`, and
`AuthenticationDatabase.GetListofBannedAccounts` at the repository pin. The
database API is a durable boundary; staff policy, online boot and auth output
remain with their application owners.

The [portable comparison](benchmarks/README.md) runs fresh synthetic V3
journal saves and entry reads against grouped SQLite, an optional DB-API
driver or a trusted custom adapter. Those test drivers have no production
dependency or server configuration.
