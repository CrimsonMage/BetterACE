# Persistence implementation notes

The current storage foundation exposes opaque binary payloads. The content/codec owner validates envelopes and decoded scalar identities; the SQLite owner persists bytes and constraints. Binary format bytes are never legacy network packets.

## Publication

Adapter batch writes commit one durable pending publication. Direct inserts
into the candidate views assign one revision per row. SQLite serializes
revision allocation with the write transaction. Rejection preserves accepted
heads, and independent pending work can continue.

`bace-runtime::publication` builds the replacement catalog in `spawn_blocking`, verifies decoded identities against scalar columns, reserves capacity in a bounded delivery channel, persists acceptance, then sends an immutable snapshot for the world owner to install at a tick boundary. A crash between acceptance and runtime swap is recovered by reading accepted heads. On startup/reconnect, polling from zero is safe because decided rows are excluded. A cursor must never advance past an unprocessed pending publication. Workers poll the durable journal.

The content worker can stop while a publication is blocked and reload accepted
heads on restart. WAL allows reads while a writer holds the database. Pool
acquisition, SQLite busy waits and SQL execution are bounded. The
`content_status` API reads scalar counts and the accepted generation in one
statement without loading binary candidates.

### Follow-up — bounded publication history

After the SQLite backend is operational, checkpoint the accepted revision and
manifest together once a compacted base pack is durable. Preserve reviewed
pending batches and retain payloads and manifests referenced by content heads
or durable gameplay records. Keep bounded accepted and rejected summaries.
Reclaim eligible history in small batches that yield to player saves, and
apply backpressure when pending bytes reach capacity.

Acceptance requires repeated publish, compact, prune and restart cycles.
Accepted edits and deletions must survive, pending batches must resume, and
journal storage must level off across repeated cycles.

The [read-only storage API](storage-api-design.md) uses independent client grants.
It opens no listener with default settings.

## Player storage

[CP05](journal-v5.md) is the default. The configured database handles all
player requests, including the reserved writer and committed summaries.
Content publication uses SQLite in both modes. During a journal sync the
world verifier checks the last committed epoch under the index read lock.
It does not wait in the player transaction queue. A closed or poisoned
index fails verification. The one-second lifecycle deadline remains. The following comparisons
cover the earlier standalone engines.

## Historical storage comparisons

The [standalone journal](../crates/storage/bace-db-journal/README.md) handles
routine saves. Its V3 format also starts empty and supports initial player
trees, durable session transitions, login counts and restart fencing.
CP04 adds native account credentials, indexed rosters and receipt-backed
moves between existing player inventories. [Full session storage timings](journal-v4.md)
include lease transitions, a routine save, transfer and final logout.
The [portable benchmark](../crates/storage/bace-db-sqlite/benchmarks/README.md)
compares V3 with SQLite or a database chosen by the operator.
The [local workload study](journal-local.md) separates warm reads,
recovery, durable session changes and reconnects to a running service.
[Measurements](journal-performance.md) compare it to an isolated SQLite
group commit test. The [rolling checkpoint study](journal-rolling.md) adds
concurrent owner reads and an official ACE storage baseline. No live data is dual-written.

## Saving

Mutation revisions identify simulation snapshots; database versions count committed writes. Coalescing multiple mutations can therefore advance the former many times while the latter advances once. CAS predicates always use the database version. Older save completion updates that version but leaves newer mutations dirty.

The caller owns one bounded write sequencer. Before a valuable operation, reserve all touched aggregates and wait for previous writes; snapshot the proposed complete states, atomically commit with a durable operation ID, then acknowledge and release the reserved aggregate set. The SQLite write transaction reserves the writer before reading CAS and lease preconditions. A conflict rolls back every participant. The stored operation fingerprint covers sorted participants, expected versions, mutation revisions and payload bytes. Exact duplicates do not execute again; changed requests under the same ID fail.

Confirmed failures retain dirty state. Unknown commit results require durable reconciliation; they are not permission to release reservations or roll back local state blindly. Routine state uses a five-second scheduling cadence, but prolonged database failure can exceed five seconds of unsaved state. The dedicated runtime writer described below is implemented; a gameplay transaction layer and persistence health monitor still require application integration.

## Verification

The real SQLite integration test covers fresh/repeated migration, direct SQL publication, candidate immutability, invalid publication quarantine, recovery of accepted heads, prevention of stale snapshot overwrite, atomic rollback of partially processed multi-object writes, durable operation retry, changed-request rejection, and serialization of competing candidate transactions. Dirty-coordinator tests cover coalescing during an in-flight save, bounded capacity, stale acknowledgments and reservation/rollback sequencing.

## Fresh accounts

`SqliteStore` implements the SQL-free `bace-auth::AccountRepository` contract. Account names arrive canonicalized by the auth domain; SQLite binary-collated uniqueness compares those exact strings. Concurrent creates have one winner, and duplicate creation never overwrites credentials. New accounts always receive Player access and disabled=false. PHC records contain their own salts and bounded Argon2id parameters; the adapter validates their representation on lookup and performs no memory-hard work. The real SQLite account test hashes/verifies on blocking workers and covers duplicate/racing creates, mixed-case lookup, privilege mapping, disabled state, and corrupt persisted credentials.

The dirty coordinator now independently bounds retained latest-state bytes and in-flight request bytes (64 MiB each by default). Failure completion is keyed by the submitted mutation/CAS revision, preventing a late old failure from releasing newer work. In-flight entries retain metadata only. Committed reservation completion checks all limits before mutation; capacity failure preserves the reservation, so application recovery must create room and complete local installation before releasing success.

## Save scheduling without starvation

The single simulation owner uses `DirtySaves::mark_at` and forwards each batch's earliest `dirty_since` to the runtime writer. Coalescing preserves the first unsaved deadline. Failure preserves it too. After an acknowledgment covers an older snapshot, the next deadline starts at the earliest mutation not covered by that acknowledgment; hot objects cannot retain ancient priority after their ancient state has become durable. Eligible snapshots sort by deadline and stable admission order, not object ID. A batch is bounded to 1,024 records. Older large snapshots reserve the next available capacity by preventing younger small snapshots from repeatedly filling the remaining bytes.

`bace-runtime::saves::spawn_sqlite_save_worker` opens its own one-connection write pool. Routine and valuable traffic have separate bounded queues and separate byte permits, so valuable traffic cannot exhaust the routine allocation. Admission per scheduling turn is capped; the worker checks routine deadlines before each single storage operation and yields afterward. After at most four valuable operations by default, an eligible routine request runs. Routine requests are ordered by original deadline, then stable admission order. This provides eventual service for admitted eligible saves under healthy bounded storage and the single-owner admission protocol, even under continuous valuable/new-save traffic. Queue-full refusal borrows and returns control without consuming the owner's state; the owner retains the same age when retrying.

The worker accepts already-coalesced batches; it does not perform coalescing or invent dirty timestamps. If no valuable request competes, it may flush a submitted routine batch early. The usual caller submits from `DirtySaves::due`, which owns the five-second schedule. Dropping all handles drains admitted work and closes the owned pool. Dropping a completion receiver does not cancel an admitted write.

Each operation has a bounded future timeout. The reserved writer also bounds
SQLite lock waits with a busy timeout and checks the checkout deadline during
SQL execution. The worker can resume when a competing writer releases its lock.

Failures and uncertain timeouts return explicit tickets carrying the original dirty age and scheduling lateness. They do not count as successful saves or clear owner state. A failed ticket transfers retry/reconciliation responsibility back to the dirty owner; this worker does not silently retry or discard dirty state. Uncertain commits must be resolved before releasing reservations or retrying. During a database outage no scheduler can guarantee persistence by a deadline; retained dirty data and surfaced failure/lateness are required. The runnable game loop and persistence health reporting remain separate integration work.

## Dedicated persistence thread and offline foundation

`PersistenceThread::sqlite` now constructs the reserved writer pool on a named OS thread with its own current-thread Tokio runtime. Its generic factory is also executed there. The existing async-only save factory remains available for harnesses; production composition should use the dedicated thread. `SaveHandle::close` requests admission closure for every clone, then admitted requests drain. `PersistenceThread::drain` closes admission and joins after completion; database operation deadlines bound individual attempts, not guaranteed successful durability. Owners retain dirty snapshots and consume failure tickets. The thread does not manufacture success during an outage.

The third offline lane has independent count/byte capacity. After a bounded critical burst, due routine and offline requests rotate, preserving oldest-first ordering within each lane. Offline tickets retain their original queue age. An offline request first durably admits its semantic event, then applies it under an offline ownership lease. A transition race can therefore return failure with an unapplied event still available for recovery.

Routine player captures keep three outstanding slots at small populations and
grow to nine as the number of registered characters grows. The shared simulation
snapshot output holds twelve. Three slots remain available for operation and
entry captures when routine reads reach their limit. Eligible routine reads
continue to select by their original dirty age.

Character ownership is a persisted `Offline -> Loading -> Online -> LoggingOut -> Offline` fence. Login increments the epoch and reads the aggregate in the same transaction while excluding offline mutation. Logout increments the epoch before the final CAS snapshot, so delayed online saves are rejected. Finishing logout commits the final bytes and releases offline ownership atomically. Aborting a load advances the epoch again. `character_lease` supports reconciliation after uncertain commits; automatic restart takeover and session orchestration are not implemented. The caller must include effective logout skill values in its still-to-be-defined character DTO.

Registered characters reject unfenced `save_batch` and `valuable` writes. `save_owned` and `try_owned_routine` provide single-character fenced saves. Multi-character owned valuable operations remain a future gameplay integration contract, rather than bypassing ownership through the generic snapshot API.

`OfflineXpEvent` receipts compare immutable event ID/source/target/amount independently of character CAS. Duplicate admission is harmless; changed semantics under the same ID fail. Applying an event atomically updates the capped offline XP cache and records its result. Repeating it does not credit twice. This is an offline cache foundation only: full allegiance calculations, atomic source-XP-plus-event admission, online credit routing, cache consumption into total/unassigned XP, deletion handling, global pending-work discovery and receipt retention are not composed yet. Pending records can be recovered per character without loading every player. No offline physics is created or advanced.

## Mapped generation metadata

`MappedGeneration` stores manifest SHA-256, optional parent hash, base hash, accepted publication revision and bounded binary manifest bytes. `accept_mapped` assumes the caller has validated and durably installed files; it performs no filesystem operations. It atomically checks the active parent, accepts ordered candidate heads and advances the database's active generation. Exact committed retries verify all metadata. Layout-only initialization/compaction keeps the accepted revision unchanged. Once a mapped generation is active, the old decoded-catalog acceptance path refuses further acceptance. Rejection continues to preserve the last accepted generation.

`pending_revision` and bounded `candidate_page` let a compiler process records incrementally; use a one-record page to keep candidate payload memory bounded by one record (17 MiB). The old full-catalog API remains only for transitional harnesses and must not be used as the new runtime catalog. Filesystem durability, mapped views and manifest decoding belong to the pack compiler/runtime owners.


## Frozen gameplay saves and ownership

Storage kinds 100/101/102/103, schema 1, are respectively PlayerSaveV1,
EntitySaveV1 items, CorpseSaveV1 and HouseSaveV1. Their frozen nested WeenieV1
property representation preserves unknown numeric IDs and absent/zero values;
character metadata carries non-property hair textures, option masks, titles and
spell favorites. Quest and house access collections are bounded during decoding.
Unrecognized schema versions fail explicitly; future changes require migration.

Account/player names and slots, character epochs, item/container slots and housing
owner identities remain relational. Creation with initial possessions and valuable
inventory/house changes commit atomically with stable operation receipts. Online
and offline writes share ownership fencing; a login cannot race an old offline
snapshot into the database. Routine acknowledgments still use mutation revision
and database CAS separately and retain newer dirty state.

World templates and source tables are stored in aggregate `.bace` disk packs.
SQLite records only which immutable manifest is accepted, alongside the existing
publication journal. The complete world is not copied into SQLite content rows
by the bootstrap workflow. This division is independent of player/item/housing
save storage, which uses the selected player backend.

## Social, allegiance and durable travel/death checkpoints

Player schema 5 wraps frozen schema 4 and adds schema-1 social preferences;
explicit migrations retain all earlier player supplements. Allegiance nodes and
metadata use storage kinds 115 and 116, schema 1, with relational character,
account, patron, monarch and chat-room identity constraints. Row versions are
independent of player versions; runtime restoration uses the maximum stored
mutation revision and verifies the complete forest.

Allegiance writes and player XP snapshots share a receipt journal. The composite
allegiance-placement operation extends that same transaction to corpse/item
placement and, when present, the NPC continuation checkpoint. A failed CAS leaves
all rows and the receipt absent. Reusing an operation ID with changed semantics
fails; exact retries return the existing durable result. All changed characters
require current leases, including offline ancestors. A cold forest read bounds
row count and combined payload bytes before fetching payloads in one repeatable
snapshot.

Travel checkpoints include the final destination and resource debits. Death
checkpoints include final respawn state, corpse expiry/owner and item changes.
An interrupted presentation sequence restores the committed living destination;
item loss is never replayed separately. Ambiguous outcomes retain reservations
and the exact frozen request until resolved. Receipt adapters reject mismatched
acknowledgments and cannot reinterpret a later retry failure as proof that the
original operation did not commit.
