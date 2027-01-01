# bace-db-journal

## Live player database in CP05

The game opens one [CP05 database](../../../docs/journal-v5.md) per shard.
The journal crate has no SQL dependency. Its game module owns typed keys,
frozen rows, leases, gameplay transitions, receipts and recovery. The server
keeps the journal open until saves and checkpoint maintenance drain.

[Bounded group commits](../../../docs/journal-groups.md) share one durable frame
across disjoint routine batches. Each owner retains private validation and
an exact outcome. The same sync and replay rules apply.

Routine captures skip clean revisions. During a row-only sync, account
lookups and stored rows up to 64 KiB may read the previous committed index.
Lease changes, receipt queries and uncertain-save resolution stay ordered.
`GameHandle::stats` reports cumulative and longest successful foreground
write, sync and publication times since open. Each peak is independent.
An explicit accepted replacement advances its version even when data bytes
match. Do not reconcile an uncertain write with an ordinary point lookup.

### CP05 recovery and upgrades

Take a complete offline backup before upgrading. This reader accepts old
CP05 segments and TX05 transactions. Earlier releases cannot read RS05
segments or DX05 transactions. Rollback requires a compatible backup.

* New CP05 active and standby files reserve the smaller of 64 MiB and
  the checkpoint threshold. Above 4 MiB each begins with the immutable
  16-byte [RS05 v1 tag](src/reserve.rs). Untagged files keep the 4 MiB
  suffix rule. Recovery checks the nonzero fill and replays from the
  segment's recorded start regardless of current tuning. The default
  reserves 120 MiB more disk per shard and increases recovery reads and
  background write volume. Writes may still extend a segment.
* [DX05](src/game/tables/delta.rs) stores a SHA-256 digest of the complete
  TX05 bytes followed by ascending row IDs, literal lengths, suffix lengths
  (all little-endian u32) and literal bytes per row. The prior committed
  row supplies the unchanged suffix. Replay checks the previous version,
  reconstructs at most 1 MiB and 1,024 rows with at most 32× expansion,
  and checks the digest before publishing any row. The enclosing sequenced
  frame retains its own checksum and commit marker. A missing or mismatched
  base fails recovery. Full TX05 is used when the compact encoding would
  exceed half the original size or the transaction is ineligible.
  Checkpoints always store complete values.

The formats described below have separate entry points. Keep benchmark
directories separate from live data. There is no automatic migration.

## Independent player database in CP04

`PlayerDatabase::create` initializes a fresh directory. `open` acquires the
exclusive writer lock and revokes interrupted sessions before accepting work.
No SQL engine, metadata mirror or migration is involved. The standalone
[`PlayerWorker`](../../application/bace-runtime/src/journal_players.rs) adapts
this owner to the account repository and bounded save dispatcher. Join the
save dispatcher before shutting down the owner.

CP04 extends the CP03 checkpoint with length-delimited OP01 catalog records
for player accounts, alias allocations, roster registration, pending deletion
and operation fingerprints. The content digest covers rows and catalog.
Registration binds a caller-provided GUID and player tree to an allocated
alias and account. Account, character name, roster, GUID and receipt queries
use in-memory indexes rebuilt at open. The summary reader exposes only the
committed name and version for an active GUID. Password verification runs
separately. The catalog retains up to 64 MiB or one million events and
refuses further catalog writes at capacity. There is no history collection.

One OP01 commit covers both owners, the snapshot changes, containment edges
and retry receipt for a transfer. Exact retries resolve even after restart.
A reused ID with changed data fails. Only existing contained items are
supported. World drops, creation of new loot, equipment changes, linked
housing, account administration, permanent retirement, rare streams and
offline XP are outside the supported session. Live game selection stays
disabled until cross-system operations can commit atomically.

CP04 lease changes reference the prior verified snapshot by GUID, version
and frozen header digest. The index finds inherited payloads in the previous
layer until compaction materializes them. Logout release carries the full
final snapshot. All frames include the integrity footer and a 16-byte 0x5a
delimiter. New tails are filled with 0xa5 up to the checkpoint threshold or
4 MiB, whichever is smaller. The checkpoint worker syncs and renames the
standby before rotation. Extra writes past that reservation extend the file.
Recovery strips only contiguous unused suffix bytes, verifies frame hashes,
and repairs a partial delimiter only after checking the full commit.
Linux uses a data sync including retrieval metadata for tail writes and
recovery. File creation, publication and directory barriers retain full syncs.

[Reproduce the paired storage measurements](../../../docs/journal-v4.md).

## Fresh players in V3

`Journal::create_players` creates a new, empty directory with a V3 head.
It refuses an existing directory. V3 has no SQL import or migration step.
`create_character` starts a player offline at epoch zero and version one.
`create_with_inventory` adds all supplied ItemSaveV5 records in the same
frame. Supply the actor first and each container before its children.
At most 1,024 records and 64 MiB can be published together. Aliases,
durable GUIDs, lowercase names and containment slots must be unused.
A rejected tree publishes nothing. The caller supplies identifiers and
is responsible for authorizing the account. The additional indexes cost
one GUID per row and one lowercase name and alias per player.
`character_by_name` uses Rust Unicode lowercase, without SQL collation.

Use `character_lease` to obtain the exact committed ownership state.
`begin_login` advances Offline to Loading and increments the epoch.
Read the player and inventory using `load_owner` under that lease.
`abort_loading` returns to Offline with a new epoch. On successful admission
`finish_login_receipt` switches to Online and increments a separate login
count, limited to signed 32-bit range. An uncertain response can be checked
using `online_login_receipt` after ordinary reopen. `begin_logout` advances
to LoggingOut with a new epoch. `finish_logout` commits the last actor
snapshot and the Offline state together. Flush inventory changes before
beginning logout. Routine writes require a current Online or Offline lease.

For a new world owner, use `open_fenced` before admission. It holds the
exclusive lock, advances every interrupted lease to Offline and leaves
already offline characters unchanged. Each replayable frame respects
the configured owner limit. Up to 256 revocations share a sync, with a
conservative 1 MiB encoded budget or one larger actor. Startup returns
only after all required syncs. A failed attempt can be resumed. Use
`open` for exact inspection and reconciliation before a takeover. It does
not revoke leases. Neither entry point starts simulation or network services.

V3 follows BetterACE's SQL ownership model in
[ownership.rs](../bace-db-sqlite/src/ownership.rs) and
[login_instances.rs](../bace-db-sqlite/src/login_instances.rs).
The [differential test](../bace-db-sqlite/src/owned_saves/comparison.rs)
compares login counts, transitions, versions and final bytes. The
[portable benchmark](../bace-db-sqlite/benchmarks/README.md) exercises
the public V3 creation API before timing routine saves and tree reads.

## Routine save contract

- `Journal::create` takes a new dedicated directory, an iterator of `Seed`
  records and `Limits`. The caller supplies the existing aliases, GUIDs, CAS
  versions, frozen aggregates and ownership leases. The checkpoint must contain
  complete, acyclic ownership trees with distinct aliases, GUIDs, player names
  and container slots. Only online or offline PlayerSaveV6 characters without
  rare streams and contained ItemSaveV5 items are supported. At most 1,000,000
  rows and 63 parent edges per item are allowed. Failed setup can leave an
  unpublished scratch directory. Reopening never initializes a missing store.
- `Journal::open` acquires the same exclusive OS lock, checks the checkpoint
  and replays completed groups. The resident index holds identity, parent,
  lease, revision, payload digest, length and offset. Reopening scans and
  validates the checkpoint with bounded buffers. `load` checks the indexed
  digest and envelope on demand. Keep blocking storage calls off simulation. V1
  does its own maintenance. V2 permits one checkpoint worker and one independent
  reader. Neither owns mutable gameplay state.
- The dirty coordinator retains the original dirty age and owns reservations.
  Pass already queued owners in deadline and admission order to `group_prefix`.
  Commit exactly that prefix with `commit_group`. No wait is added to fill a
  batch. The first overlapping participant or exhausted limit ends the prefix.
  The default is 16 owners. The experimental maximum is 64, with 1,024 changed
  rows and 64 MiB of aggregate bytes per group. Each owner can name up to 1,024
  participants. Each frozen payload is bounded to 2 MiB plus its 52-byte envelope.
- Each request needs one matching lease and actor identity, all changed item
  identities and all ancestors. It can only advance existing objects.
  Validation compares embedded identity, account, name, recovery state,
  item placement, construction and origin before appending. Results follow
  request order. A rejected owner contributes no bytes. Successful owners share
  one commit record and one file sync. Acknowledgments are sorted by object ID.
- An outer error releases no acknowledgments. Keep exact requests and dirty
  state. After uncertain I/O the handle blocks operations until it is dropped
  and reopened. Call `resolve_owned_batch` before retrying. Unchanged versions
  yield `None`. An exact increment and matching bytes on every row yield the
  original acknowledgments. Mixed versions or changed bytes are conflicts.
- The default journal threshold is 64 MiB, configurable up to 1 GiB. One group
  can cross it. V1 then returns `Full` until `checkpoint` completes.
  An unsuccessful checkpoint never authorizes a retry on a poisoned handle.
  V1 maintenance is synchronous and its stall is included in the measurements.
  The caller must retain enough disk for both generations during compaction.

V1 and V2 retain fixed leases. V1 through V3 lack account and roster
management, transfers, world placement, valuable-operation receipts,
content publication and production scheduling. The stricter
identity and schema subset excludes some requests the compatibility SQLite
adapter accepts. The benchmark compares the common subset.

## Experimental V1 format

All integers are little-endian. The lock file is separate from
`current.journal`. Checksums detect accidental damage in a trusted private
directory. They do not authenticate a writer.

| Region | Layout in order |
| --- | --- |
| Checkpoint header | `BACECP01`, generation u64, last group sequence u64, prefix end offset u64, row count u32, SHA-256 of checkpoint records, SHA-256 of preceding 68 header bytes |
| Checkpoint record | alias u32, CAS version i64, GUID u64, lease tag u8 (0 item, 1 offline, 2 online), epoch i64, length u32, frozen bytes |
| Group header | `BACEGR01`, next sequence u64, row count u32, body length u32, SHA-256 of preceding 24 header bytes |
| Group body | repeated alias u32, new CAS version i64, length u32, frozen bytes |
| Commit | `BACEOK01`, SHA-256 over group header, body and commit magic |

The V1 schemas come from BetterACE's frozen storage codec and the ownership
contract in `bace-persistence`. This experimental container is independent of
ACE packet formats and immutable content packs. Unknown format versions fail
closed. There is no automatic format migration.

Compaction streams current rows to `next.journal`, writes the header, syncs
the file, verifies it and builds a replacement index. One same-directory
rename publishes the complete generation. Unix also syncs the directory
before the old handle is released. Reopen ignores any abandoned scratch file.
Only an incomplete trailing group with a consistent available header and
commit prefix can be trimmed. Complete checksum failures, invalid lengths,
sequence gaps and interior damage stop recovery. A complete unacknowledged
group may be recovered. Reopen syncs the recovered file before resolution.
External deletion or truncation of previously synchronized data is outside
the crash model. Preserve independent backups.

## Rolling V2 experiment

Use `Journal::create_rolling` to create a new V2 store. The head magic is
`BACECP02`. It uses the same checksummed header and row encoding as V1, with
no appended bytes allowed in the head file. `Journal::open` recognizes both
formats. A V1-only reader will reject a V2 store. No in-place upgrade exists.

For published generation G, `tail-G.journal` is mandatory and
`tail-(G+1).journal` is the standby or newest log. Each uses the V1 group
encoding, continuing the exact sequence from the head across both logs. The
writer syncs each accepted group before updating any visible row. On reaching
the threshold, the next commit freezes the active index and switches to the
already created and synced standby. Only one checkpoint can be in flight.
The writer can keep appending up to eight thresholds, capped at 1 GiB plus
one crossing group per file. `Full` preserves the pending request. Retain
its age and retry after maintenance makes progress.

The worker reads the old head and sealed tail in physical order, writes and
verifies the new head, renames it, syncs the directory on Unix, then removes
the sealed name and prepares the next standby. Open handles keep old offsets
valid while the worker swaps both frozen layers for the new base under
one short lock. It closes the retired handles and frees the old indexes
outside that lock. A reader can pin a handle past handoff. The active
overlay always wins, including after handoff. Before publication, restart replays both logs and
resumes interrupted compaction. Only the newest log may lose an incomplete
suffix. After publication, restart skips the obsolete log. Empty standby
creation can be repeated. As in V1, external deletion, reordering or rollback
of synced files is outside the failure model.

In V2, call `commit_group` directly. Avoid calling the synchronous
`checkpoint` when `needs_checkpoint` is true unless the writer can pause.
Commits poll worker completion. Call `poll_checkpoint` when idle to surface
errors and `finish_checkpoint` at shutdown to drain a running worker. An
explicit `checkpoint` also compacts the active tail and can block. Drop joins
the worker before unlocking, but cannot report errors. A failed publication
requires reopen and reconciliation. Foreground syncs, metadata handoff,
thread scheduling and closing retired handles can still take time.

`load_owner` checks the supplied current lease and uses a children
index to read an entire tree in parent-first order, siblings sorted by alias.
The limits are 1,024 rows and 64 MiB total. For independent reads take one
`entry_reader` per rolling writer. It pins file handles and row descriptors
under a shared index lock, then releases the lock before reading and verifying
the envelopes. Reads overlapping a save see one complete committed view. The
reader stops admitting new work after writer shutdown or reported uncertain
writes. It does not acquire a login lease, validate world admission or decode
gameplay data.

Budget for the base, sealed changes, new changes and a replacement index
during compaction, plus a temporary sort key per base row. The children
index holds one alias per edge. Allow disk space for two heads, both logs
and any unlinked files still pinned by an in-flight read.

## V3 binary format

V3 uses V2 rotation with checkpoint magic `BACECP03`. An empty checkpoint
is valid. After each epoch field, a little-endian u32 records total successful
logins (zero for items). Tags 0, 1, 2, 3 and 4 encode item, Offline, Online,
Loading and LoggingOut. Index rebuild validates the same parent and identity
constraints used during creation. V1 and V2 retain their original layouts.

Routine group bytes are unchanged. Two V3 frames reuse the sequence, count,
body length, header checksum and commit trailer of a routine group.

* `BACECR01` carries one new tree. Each record stores GUID u64, alias u32,
  length u32 and frozen bytes. The first record is the actor.
* `BACEPL01` carries one transition or a group of restart fences. Each
  record stores event u8, GUID u64, resulting epoch i64, alias u32,
  resulting CAS version i64, length u32 and frozen actor bytes. Event tags
  2 through 7 mean begin login, admit, abort, begin logout, release and
  restart fence in that order. Only release advances the CAS version.
  Only admit increments the login count. Repeating the actor bytes allows
  the worker to retire older files without retaining cross-file pointers.
  This increases login and restart write cost.

### Disposable V3 lookup cache

After verifying a checkpoint of at least 64 records, the worker can
write up to 16 MiB of derived metadata in `lookup.cache`. It lets a warm
open skip repeated typed decoding. The authoritative checkpoint stays
self-contained. Treat the directory as private trusted storage. Checksums
detect accidental changes and provide no protection against a malicious
writer with filesystem access.

The file starts with `BACEIX01` and the 32-byte checkpoint header digest,
which covers the generation, sequence and record digest. In checkpoint
order each row has a little-endian u32 alias and a u8 byte count. A nonzero
count precedes the original UTF-8 player name (up to 100 bytes). Zero
precedes item placement as container u32, slot u32, pack flag u8 and
equipped mask u32. SHA-256 of all preceding cache bytes ends the file.
Change the cache magic if validation or projection rules change.

There is no extra durability barrier. Missing, short, stale or damaged
caches fall back to normal decoding. Every open still hashes all checkpoint
bytes and validates the indexes and tail before serving data. Individual
loads verify record integrity. `Stats.used_projection` records a cache hit
at open. See the [local comparison](../../../docs/journal-local.md).

## Verification

Run `cargo test -p bace-db-journal -p bace-db-sqlite -p bace-storage-codec -p bace-persistence`.
The normal suites include injected disk exhaustion, sync errors, lost replies,
restart at every byte of a group, checkpoint interruption, corruption, capacity,
and differential comparison with SQLite. See the
[benchmark procedure and results](../../../docs/journal-performance.md).
