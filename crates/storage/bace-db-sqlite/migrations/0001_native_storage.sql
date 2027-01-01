-- Candidate allocation holds this row lock until commit, so revision order is commit-safe.
CREATE TABLE content_clock (singleton INTEGER PRIMARY KEY DEFAULT true CHECK(singleton), revision INTEGER NOT NULL) STRICT;
INSERT INTO content_clock VALUES (true, 0);
CREATE TABLE content_publications (
    revision INTEGER PRIMARY KEY,
    status TEXT NOT NULL DEFAULT 'pending' CHECK(status IN ('pending','accepted','rejected')),
    rejection TEXT,
    candidate_count INTEGER NOT NULL DEFAULT 0 CHECK(candidate_count BETWEEN 0 AND 100000),
    payload_bytes INTEGER NOT NULL DEFAULT 0 CHECK(payload_bytes BETWEEN 0 AND 268435456),
    CHECK ((status = 'rejected') = (rejection IS NOT NULL))
) STRICT;
CREATE INDEX content_pending_revision ON content_publications(revision) WHERE status='pending';
CREATE TABLE content_candidates_rows (
    revision INTEGER NOT NULL REFERENCES content_publications(revision),
    wcid INTEGER NOT NULL CHECK(wcid BETWEEN 1 AND 4294967295),
    class_name TEXT NOT NULL CHECK(length(CAST(class_name AS BLOB)) BETWEEN 1 AND 255),
    weenie_type INTEGER NOT NULL CHECK(weenie_type BETWEEN -2147483648 AND 2147483647),
    payload BLOB NOT NULL CHECK(length(CAST(payload AS BLOB)) BETWEEN 1 AND 17825792),
    PRIMARY KEY(revision, wcid)
) STRICT;
CREATE TABLE content_heads (
    wcid INTEGER PRIMARY KEY,
    revision INTEGER NOT NULL,
    class_name TEXT NOT NULL,
    UNIQUE(class_name),
    FOREIGN KEY(revision,wcid) REFERENCES content_candidates_rows(revision,wcid)
) STRICT;
CREATE TABLE entity_snapshots (
    object_id INTEGER PRIMARY KEY CHECK(object_id BETWEEN 1 AND 4294967295),
    version INTEGER NOT NULL CHECK(version > 0),
    payload BLOB NOT NULL CHECK(length(CAST(payload AS BLOB)) BETWEEN 1 AND 17825792)
) STRICT;
CREATE TABLE durable_operations (
    operation_id TEXT PRIMARY KEY CHECK(length(operation_id) BETWEEN 1 AND 128),
    -- Adapter computes a deterministic fingerprint of every participant and proposed state.
    request_fingerprint BLOB NOT NULL CHECK(length(CAST(request_fingerprint AS BLOB)) = 32)
) STRICT;

-- Names are canonicalized by ace-auth using Unicode lowercase, without trimming/NFC.
-- The adapter checks canonical identity on both writes and reads; SQL LOWER is locale-dependent.
CREATE TABLE accounts (
    id INTEGER PRIMARY KEY AUTOINCREMENT CHECK(id > 0),
    canonical_name TEXT NOT NULL UNIQUE CHECK(length(CAST(canonical_name AS BLOB)) BETWEEN 1 AND 200),
    password_phc TEXT NOT NULL CHECK(length(CAST(password_phc AS BLOB)) BETWEEN 1 AND 512),
    access_level INTEGER NOT NULL DEFAULT 0 CHECK(access_level BETWEEN 0 AND 5),
    disabled INTEGER NOT NULL DEFAULT false CHECK(disabled IN (0,1)),
    created_unix INTEGER DEFAULT (unixepoch()) CHECK(created_unix IS NULL OR created_unix >= 0),
    ban_started_unix_millis INTEGER,
    ban_expires_unix_millis INTEGER,
    ban_issuer_account_id INTEGER,
    ban_reason TEXT,
    CONSTRAINT account_ban_complete CHECK (
        (ban_started_unix_millis IS NULL
            AND ban_expires_unix_millis IS NULL
            AND ban_issuer_account_id IS NULL
            AND ban_reason IS NULL)
        OR (ban_started_unix_millis IS NOT NULL
            AND ban_expires_unix_millis IS NOT NULL
            AND ban_started_unix_millis >= 0
            AND ban_expires_unix_millis >= ban_started_unix_millis
            AND (ban_issuer_account_id IS NULL OR ban_issuer_account_id > 0)
            AND (ban_reason IS NULL OR length(CAST(ban_reason AS BLOB)) BETWEEN 1 AND 2048))
    )
) STRICT;

CREATE TABLE content_generations (
    manifest_hash BLOB PRIMARY KEY CHECK(length(CAST(manifest_hash AS BLOB))=32),
    parent_hash BLOB REFERENCES content_generations(manifest_hash),
    base_hash BLOB NOT NULL CHECK(length(CAST(base_hash AS BLOB))=32),
    accepted_revision INTEGER NOT NULL CHECK(accepted_revision>=0),
    manifest_bytes BLOB NOT NULL CHECK(length(CAST(manifest_bytes AS BLOB)) BETWEEN 1 AND 1048576)
) STRICT;
CREATE TABLE content_runtime_state (
    singleton INTEGER PRIMARY KEY DEFAULT true CHECK(singleton),
    active_manifest_hash BLOB REFERENCES content_generations(manifest_hash)
) STRICT;
INSERT INTO content_runtime_state(singleton) VALUES(true);

CREATE TABLE character_ownership (
    character_id INTEGER PRIMARY KEY REFERENCES entity_snapshots(object_id),
    epoch INTEGER NOT NULL DEFAULT 0 CHECK(epoch>=0),
    state TEXT NOT NULL DEFAULT 'offline' CHECK(state IN ('offline','loading','online','logging_out')),
    cached_xp INTEGER NOT NULL DEFAULT 0 CHECK(cached_xp BETWEEN 0 AND 4294967295)
) STRICT;
CREATE TABLE offline_xp_events (
    event_id TEXT PRIMARY KEY CHECK(length(CAST(event_id AS BLOB)) BETWEEN 1 AND 128),
    source_character INTEGER NOT NULL CHECK(source_character BETWEEN 1 AND 4294967295),
    target_character INTEGER NOT NULL REFERENCES character_ownership(character_id),
    amount TEXT NOT NULL CHECK(length(amount) BETWEEN 1 AND 20 AND amount NOT GLOB '*[^0-9]*' AND substr(amount,1,1)<>'0' AND (length(amount)<20 OR amount<='18446744073709551615')),
    result_cached_xp INTEGER,
    CHECK(result_cached_xp IS NULL OR result_cached_xp BETWEEN 0 AND 4294967295)
) STRICT;
CREATE INDEX offline_xp_pending ON offline_xp_events(target_character,event_id) WHERE result_cached_xp IS NULL;

-- Items and containers share the authoritative aggregate identity space.
CREATE TABLE item_ownership (
    item_id INTEGER PRIMARY KEY REFERENCES entity_snapshots(object_id) DEFERRABLE INITIALLY DEFERRED,
    container_id INTEGER NOT NULL REFERENCES entity_snapshots(object_id) DEFERRABLE INITIALLY DEFERRED,
    slot INTEGER NOT NULL CHECK(slot BETWEEN 0 AND 4294967295),
    pack_slot INTEGER NOT NULL DEFAULT false CHECK(pack_slot IN (0,1)),
    equipped INTEGER NOT NULL DEFAULT 0 CHECK(equipped BETWEEN 0 AND 4294967295),
    CHECK(item_id <> container_id),
    CHECK(NOT pack_slot OR equipped=0),
    UNIQUE(container_id,slot,pack_slot,equipped)
) STRICT;
CREATE INDEX item_container ON item_ownership(container_id);

-- Official ACE ObjectGuid player range. IDs are never recycled by this allocator.
CREATE TABLE object_ids (
    kind TEXT PRIMARY KEY,
    next_id INTEGER NOT NULL CHECK(next_id>0)
) STRICT;
INSERT INTO object_ids VALUES ('player',1342177281), ('dynamic',2147483648);
CREATE TABLE players (
    object_id INTEGER PRIMARY KEY REFERENCES character_ownership(character_id),
    account_id INTEGER NOT NULL REFERENCES accounts(id),
    name TEXT NOT NULL CHECK(length(CAST(name AS BLOB)) BETWEEN 1 AND 100),
    canonical_name TEXT NOT NULL UNIQUE,
    slot INTEGER NOT NULL CHECK(slot BETWEEN 0 AND 99),
    UNIQUE(account_id,slot)
) STRICT;
CREATE INDEX player_account ON players(account_id,slot);

-- Housing identity/ownership stays relational; permissions, rent and state are
-- a frozen versioned binary aggregate in entity_snapshots.
CREATE TABLE house_ownership (
    object_id INTEGER PRIMARY KEY REFERENCES entity_snapshots(object_id) DEFERRABLE INITIALLY DEFERRED,
    house_id INTEGER NOT NULL UNIQUE CHECK(house_id BETWEEN 1 AND 4294967295),
    owner_id INTEGER REFERENCES players(object_id),
    access_generation INTEGER NOT NULL DEFAULT 1 CHECK(access_generation>0)
) STRICT;
CREATE INDEX houses_by_owner ON house_ownership(owner_id);

-- V1 aggregates remain unchanged. New schema2 item snapshots own explicit location;
-- V1 placement migration requires existing containment or an admitted world pose.
CREATE TABLE item_places(
 item_id INTEGER PRIMARY KEY REFERENCES entity_snapshots(object_id) DEFERRABLE INITIALLY DEFERRED,
 kind INTEGER NOT NULL CHECK(kind BETWEEN 0 AND 2),
 cell_id INTEGER,
 CHECK((kind=1 AND cell_id IS NOT NULL AND cell_id BETWEEN 1 AND 4294967295) OR (kind<>1 AND cell_id IS NULL))
) STRICT;
CREATE INDEX world_items_by_cell ON item_places(cell_id,item_id) WHERE kind=1;
-- Triggers record any transient mismatch. The deferred foreign key
-- rejects a commit unless the transaction reconciles ownership and placement.
CREATE TABLE item_placement_guard (valid INTEGER PRIMARY KEY CHECK(valid=0)) STRICT;
CREATE TABLE item_placement_mismatches (
    item_id INTEGER PRIMARY KEY,
    invalid INTEGER NOT NULL DEFAULT 1 REFERENCES item_placement_guard(valid)
        DEFERRABLE INITIALLY DEFERRED
) STRICT;
CREATE TRIGGER item_places_insert_consistency AFTER INSERT ON item_places BEGIN
    DELETE FROM item_placement_mismatches WHERE item_id=NEW.item_id;
    INSERT INTO item_placement_mismatches(item_id)
    SELECT p.item_id FROM item_places p WHERE p.item_id=NEW.item_id
        AND (p.kind=0)<>EXISTS(SELECT 1 FROM item_ownership o WHERE o.item_id=p.item_id);
END;
CREATE TRIGGER item_places_update_consistency AFTER UPDATE ON item_places BEGIN
    DELETE FROM item_placement_mismatches WHERE item_id=NEW.item_id;
    INSERT INTO item_placement_mismatches(item_id)
    SELECT p.item_id FROM item_places p WHERE p.item_id=NEW.item_id
        AND (p.kind=0)<>EXISTS(SELECT 1 FROM item_ownership o WHERE o.item_id=p.item_id);
END;
CREATE TRIGGER item_places_delete_consistency AFTER DELETE ON item_places BEGIN
    DELETE FROM item_placement_mismatches WHERE item_id=OLD.item_id;
    INSERT INTO item_placement_mismatches(item_id)
    SELECT p.item_id FROM item_places p WHERE p.item_id=OLD.item_id
        AND (p.kind=0)<>EXISTS(SELECT 1 FROM item_ownership o WHERE o.item_id=p.item_id);
END;
CREATE TRIGGER item_places_immutable_identity BEFORE UPDATE OF item_id ON item_places
WHEN OLD.item_id<>NEW.item_id BEGIN
    SELECT RAISE(ABORT, 'item identity cannot change');
END;
CREATE TRIGGER item_ownership_insert_consistency AFTER INSERT ON item_ownership BEGIN
    DELETE FROM item_placement_mismatches WHERE item_id=NEW.item_id;
    INSERT INTO item_placement_mismatches(item_id)
    SELECT p.item_id FROM item_places p WHERE p.item_id=NEW.item_id
        AND (p.kind=0)<>EXISTS(SELECT 1 FROM item_ownership o WHERE o.item_id=p.item_id);
END;
CREATE TRIGGER item_ownership_update_consistency AFTER UPDATE ON item_ownership BEGIN
    DELETE FROM item_placement_mismatches WHERE item_id=NEW.item_id;
    INSERT INTO item_placement_mismatches(item_id)
    SELECT p.item_id FROM item_places p WHERE p.item_id=NEW.item_id
        AND (p.kind=0)<>EXISTS(SELECT 1 FROM item_ownership o WHERE o.item_id=p.item_id);
END;
CREATE TRIGGER item_ownership_delete_consistency AFTER DELETE ON item_ownership BEGIN
    DELETE FROM item_placement_mismatches WHERE item_id=OLD.item_id;
    INSERT INTO item_placement_mismatches(item_id)
    SELECT p.item_id FROM item_places p WHERE p.item_id=OLD.item_id
        AND (p.kind=0)<>EXISTS(SELECT 1 FROM item_ownership o WHERE o.item_id=p.item_id);
END;
CREATE TRIGGER item_ownership_immutable_identity BEFORE UPDATE OF item_id ON item_ownership
WHEN OLD.item_id<>NEW.item_id BEGIN
    SELECT RAISE(ABORT, 'item identity cannot change');
END;

-- Public key fingerprints bind persisted RNG ordinals to immutable local key versions.
-- Secret master keys never enter this table.
CREATE TABLE random_key_fingerprints(
 version INTEGER PRIMARY KEY CHECK(version BETWEEN 1 AND 4294967295),
 sha256 BLOB NOT NULL CHECK(length(CAST(sha256 AS BLOB))=32)
) STRICT;
CREATE TRIGGER random_key_no_update BEFORE UPDATE ON random_key_fingerprints BEGIN
    SELECT RAISE(ABORT, 'random key fingerprints are immutable');
END;
CREATE TRIGGER random_key_no_delete BEFORE DELETE ON random_key_fingerprints BEGIN
    SELECT RAISE(ABORT, 'random key fingerprints are immutable');
END;

-- Native loot/rare changes share the same transaction-ordered durable journal.
-- This is incremental authoring data, not a database copy of the world pack.
CREATE TABLE native_content_candidates_rows (
    revision INTEGER NOT NULL REFERENCES content_publications(revision),
    namespace INTEGER NOT NULL CHECK(namespace IN (46,47)),
    content_id INTEGER NOT NULL CHECK(content_id BETWEEN 1 AND 4294967295),
    schema_version INTEGER NOT NULL CHECK(schema_version BETWEEN 1 AND 65535),
    payload BLOB NOT NULL CHECK(length(CAST(payload AS BLOB)) BETWEEN 1 AND 16777216),
    PRIMARY KEY(revision,namespace,content_id)
) STRICT;
CREATE TABLE native_content_heads (
    namespace INTEGER NOT NULL,
    content_id INTEGER NOT NULL,
    revision INTEGER NOT NULL,
    PRIMARY KEY(namespace,content_id),
    FOREIGN KEY(revision,namespace,content_id)
      REFERENCES native_content_candidates_rows(revision,namespace,content_id)
) STRICT;

-- Checkpoints describe source-defined ACE continuations, not whole-conversation
-- transactions. Committed earlier stages are retained when a later stage fails.
CREATE TABLE npc_workflows (
    invocation BLOB PRIMARY KEY CHECK(length(CAST(invocation AS BLOB))=16),
    source_id INTEGER NOT NULL CHECK(source_id BETWEEN 1 AND 4294967295),
    version INTEGER NOT NULL CHECK(version>0),
    stage INTEGER NOT NULL CHECK(stage>=0),
    program_hash BLOB NOT NULL CHECK(length(CAST(program_hash AS BLOB))=32),
    content_generation BLOB NOT NULL CHECK(length(CAST(content_generation AS BLOB))=32),
    key_version INTEGER NOT NULL REFERENCES random_key_fingerprints(version),
    completed INTEGER NOT NULL CHECK(completed IN (0,1)),
    checkpoint BLOB NOT NULL CHECK(length(CAST(checkpoint AS BLOB)) BETWEEN 52 AND 4194356)
) STRICT;
CREATE INDEX npc_workflow_pending ON npc_workflows(source_id,invocation) WHERE NOT completed;

-- Fences source-defined NPC stage writers even when the old world-lock
-- connection is lost while its independent writer connection remains alive.
CREATE TABLE world_execution_epoch (
    singleton INTEGER PRIMARY KEY DEFAULT true CHECK(singleton),
    epoch INTEGER NOT NULL CHECK(epoch>=0)
) STRICT;
INSERT INTO world_execution_epoch VALUES(true,0);

-- Allegiance data is independent of inventory object IDs. Deferred references
-- allow an entire bounded subtree mutation to commit atomically.
CREATE TABLE allegiance_nodes (
    character_id INTEGER PRIMARY KEY REFERENCES players(object_id),
    account_id INTEGER NOT NULL REFERENCES accounts(id),
    patron_id INTEGER REFERENCES allegiance_nodes(character_id) DEFERRABLE INITIALLY DEFERRED,
    monarch_id INTEGER NOT NULL REFERENCES allegiance_nodes(character_id) DEFERRABLE INITIALLY DEFERRED,
    version INTEGER NOT NULL CHECK(version > 0),
    mutation_revision INTEGER NOT NULL CHECK(mutation_revision > 0),
    payload BLOB NOT NULL CHECK(length(CAST(payload AS BLOB)) <= 2097204),
    CHECK(patron_id IS NULL OR patron_id <> character_id),
    CHECK(patron_id IS NOT NULL OR monarch_id = character_id)
) STRICT;
CREATE INDEX allegiance_patron ON allegiance_nodes(patron_id);
CREATE INDEX allegiance_monarch ON allegiance_nodes(monarch_id);
CREATE TABLE allegiance_metadata (
    chat_room INTEGER NOT NULL UNIQUE CHECK(chat_room BETWEEN 2147483648 AND 4294967294),
    monarch_id INTEGER PRIMARY KEY REFERENCES allegiance_nodes(character_id) DEFERRABLE INITIALLY DEFERRED,
    version INTEGER NOT NULL CHECK(version > 0),
    mutation_revision INTEGER NOT NULL CHECK(mutation_revision > 0),
    payload BLOB NOT NULL CHECK(length(CAST(payload AS BLOB)) <= 2097204)
) STRICT;

-- Explicit staff account mutations are CAS-fenced and replayable. Normal login
-- auto-creation remains Player-only; this journal never stores password plaintext.
ALTER TABLE accounts ADD COLUMN revision INTEGER NOT NULL DEFAULT 1 CHECK (revision > 0);
CREATE TABLE staff_account_operations (
 operation_id BLOB PRIMARY KEY CHECK(length(CAST(operation_id AS BLOB))=16),
 fingerprint BLOB NOT NULL CHECK(length(CAST(fingerprint AS BLOB))=32),
 issuer INTEGER REFERENCES accounts(id),
 account_id INTEGER NOT NULL REFERENCES accounts(id),
 canonical_name TEXT NOT NULL CHECK(length(CAST(canonical_name AS BLOB)) BETWEEN 1 AND 200),
 result_revision INTEGER NOT NULL CHECK(result_revision>0),
 result_access INTEGER NOT NULL CHECK(result_access BETWEEN 0 AND 5),
 result_disabled INTEGER NOT NULL CHECK(result_disabled IN (0,1))
) STRICT;

-- ACE Character.TotalLogins is a signed Int32. New native characters start at 0;
-- a successful fenced Loading -> Online transition increments exactly once.
-- Existing native snapshots did not store this counter, so migration starts a
-- new native sequence history instead of deriving it from unrelated lease epochs.
ALTER TABLE character_ownership
    ADD COLUMN total_logins INTEGER NOT NULL DEFAULT 0 CHECK (total_logins BETWEEN 0 AND 2147483647);

-- ACE Character.IsPlussed is independent of game account access and privileges.
ALTER TABLE players ADD COLUMN is_plussed INTEGER NOT NULL DEFAULT false CHECK(is_plussed IN (0,1));

-- Invocation rows remain the operation journal. This row is the canonical
-- complete VM checkpoint for a source, ordered by explicit compare-and-swap.
CREATE TABLE npc_source_heads (
    source_id INTEGER PRIMARY KEY CHECK(source_id BETWEEN 1 AND 4294967295),
    version INTEGER NOT NULL CHECK(version>0),
    invocation BLOB NOT NULL REFERENCES npc_workflows(invocation),
    workflow_version INTEGER NOT NULL CHECK(workflow_version>0),
    world_epoch INTEGER NOT NULL CHECK(world_epoch>0),
    content_generation BLOB NOT NULL CHECK(length(CAST(content_generation AS BLOB))=32),
    source_cell INTEGER CHECK(source_cell BETWEEN 1 AND 4294967295),
    completed INTEGER NOT NULL CHECK(completed IN (0,1)),
    archived INTEGER NOT NULL CHECK(archived IN (0,1)),
    checkpoint BLOB NOT NULL CHECK(length(CAST(checkpoint AS BLOB)) BETWEEN 52 AND 4194356)
) STRICT;
CREATE INDEX npc_source_heads_archived ON npc_source_heads(source_id) WHERE archived;
CREATE INDEX npc_source_heads_pending ON npc_source_heads(source_id) WHERE NOT completed;
CREATE INDEX npc_source_heads_content_pin ON npc_source_heads(content_generation) WHERE NOT completed;
CREATE INDEX npc_workflows_source_history ON npc_workflows(source_id,invocation);

CREATE INDEX npc_source_heads_live_region ON npc_source_heads((source_cell >> 16),source_id) WHERE NOT archived;

-- Source gag properties remain inside the frozen player aggregate. This journal
-- fences exact retries against character login/logout and preserves the receipt.
CREATE TABLE staff_gag_operations (
 operation_id BLOB PRIMARY KEY CHECK(length(CAST(operation_id AS BLOB))=16),
 fingerprint BLOB NOT NULL CHECK(length(CAST(fingerprint AS BLOB))=32),
 issuer_account INTEGER NOT NULL REFERENCES accounts(id),
 character_id INTEGER NOT NULL REFERENCES character_ownership(character_id),
 mutation_revision TEXT NOT NULL CHECK(length(mutation_revision) BETWEEN 1 AND 20 AND mutation_revision NOT GLOB '*[^0-9]*' AND (length(mutation_revision)=1 OR substr(mutation_revision,1,1)<>'0') AND (length(mutation_revision)<20 OR mutation_revision<='18446744073709551615')),
 persisted_version INTEGER NOT NULL CHECK(persisted_version>0)
) STRICT;

-- Explicit world-row and ClothingBase changes, plus removals of any mapped
-- source record. The accepted pack remains the authority for preexisting rows.
ALTER TABLE content_publications ADD COLUMN expected_manifest_hash BLOB
    CHECK(expected_manifest_hash IS NULL OR length(CAST(expected_manifest_hash AS BLOB)) = 32);
CREATE TABLE mapped_content_candidates_rows (
    revision INTEGER NOT NULL REFERENCES content_publications(revision),
    namespace INTEGER NOT NULL CHECK(namespace = 1 OR namespace BETWEEN 16 AND 47 OR namespace = 50),
    content_id INTEGER NOT NULL CHECK(content_id BETWEEN 0 AND 4294967295),
    schema_version INTEGER NOT NULL CHECK(schema_version = 1),
    payload BLOB CHECK(payload IS NULL OR length(CAST(payload AS BLOB)) BETWEEN 1 AND 16777216),
    CHECK(payload IS NULL OR namespace BETWEEN 16 AND 45 OR namespace = 50),
    PRIMARY KEY(revision, namespace, content_id)
) STRICT;

CREATE TABLE mapped_content_heads (
    namespace INTEGER NOT NULL,
    content_id INTEGER NOT NULL,
    revision INTEGER NOT NULL,
    PRIMARY KEY(namespace,content_id),
    FOREIGN KEY(revision,namespace,content_id)
      REFERENCES mapped_content_candidates_rows(revision,namespace,content_id)
) STRICT;

-- Vendor stock has its own unplaced durable owner. The vendor aggregate must
-- already be durable at the version fenced by the operation; transient-only
-- vendors cannot receive stock under item_ownership's container FK.
CREATE TABLE vendor_stock_markers (
    vendor_id INTEGER PRIMARY KEY CHECK (vendor_id BETWEEN 1 AND 4294967295),
    marker_id INTEGER NOT NULL UNIQUE CHECK (marker_id BETWEEN 2147483648 AND 4294967294),
    version INTEGER NOT NULL CHECK (version > 0),
    stock_revision INTEGER NOT NULL CHECK (stock_revision > 0),
    source_revision INTEGER NOT NULL CHECK (source_revision > 0),
    source_hash BLOB NOT NULL CHECK (length(CAST(source_hash AS BLOB)) = 32),
    payload BLOB NOT NULL CHECK (length(CAST(payload AS BLOB)) BETWEEN 53 AND 131124)
) STRICT;

CREATE INDEX accounts_banned_name_idx ON accounts(canonical_name)
    WHERE ban_expires_unix_millis IS NOT NULL;

CREATE TABLE staff_account_ban_operations (
    operation_id BLOB PRIMARY KEY CHECK (length(CAST(operation_id AS BLOB)) = 16),
    fingerprint BLOB NOT NULL CHECK (length(CAST(fingerprint AS BLOB)) = 32),
    account_id INTEGER NOT NULL REFERENCES accounts(id),
    result_revision INTEGER NOT NULL CHECK (result_revision > 0),
    result_started_unix_millis INTEGER,
    result_expires_unix_millis INTEGER,
    result_issuer_account_id INTEGER,
    result_reason TEXT,
    CONSTRAINT account_ban_receipt_complete CHECK (
        (result_started_unix_millis IS NULL
            AND result_expires_unix_millis IS NULL
            AND result_issuer_account_id IS NULL
            AND result_reason IS NULL)
        OR (result_started_unix_millis IS NOT NULL
            AND result_expires_unix_millis IS NOT NULL
            AND result_started_unix_millis >= 0
            AND result_expires_unix_millis >= result_started_unix_millis
            AND (result_issuer_account_id IS NULL OR result_issuer_account_id > 0)
            AND (result_reason IS NULL OR length(CAST(result_reason AS BLOB)) BETWEEN 1 AND 2048))
    )
) STRICT;

-- Native SQL inserts enter the same durable journal as adapter batches.
CREATE VIEW content_candidates AS SELECT revision,wcid,class_name,weenie_type,payload FROM content_candidates_rows;
CREATE TRIGGER content_candidates_submit INSTEAD OF INSERT ON content_candidates BEGIN
    SELECT RAISE(ABORT, 'publication revisions are assigned by the journal') WHERE NEW.revision IS NOT NULL;
    UPDATE content_clock SET revision=revision+1 WHERE singleton;
    INSERT INTO content_publications(revision) SELECT revision FROM content_clock WHERE singleton;
    INSERT INTO content_candidates_rows(revision,wcid,class_name,weenie_type,payload)
        SELECT revision,NEW.wcid,NEW.class_name,NEW.weenie_type,NEW.payload FROM content_clock WHERE singleton;
END;
CREATE TRIGGER content_candidates_rows_count AFTER INSERT ON content_candidates_rows BEGIN
    UPDATE content_publications
       SET candidate_count=candidate_count+1, payload_bytes=payload_bytes+COALESCE(length(NEW.payload),0)
     WHERE revision=NEW.revision AND status='pending';
    SELECT RAISE(ABORT, 'publication is already decided') WHERE changes()<>1;
END;
CREATE TRIGGER content_candidates_rows_no_update BEFORE UPDATE ON content_candidates_rows BEGIN
    SELECT RAISE(ABORT, 'candidate rows are immutable');
END;
CREATE TRIGGER content_candidates_rows_no_delete BEFORE DELETE ON content_candidates_rows BEGIN
    SELECT RAISE(ABORT, 'candidate rows are immutable');
END;

CREATE VIEW native_content_candidates AS SELECT revision,namespace,content_id,schema_version,payload FROM native_content_candidates_rows;
CREATE TRIGGER native_content_candidates_submit INSTEAD OF INSERT ON native_content_candidates BEGIN
    SELECT RAISE(ABORT, 'publication revisions are assigned by the journal') WHERE NEW.revision IS NOT NULL;
    UPDATE content_clock SET revision=revision+1 WHERE singleton;
    INSERT INTO content_publications(revision) SELECT revision FROM content_clock WHERE singleton;
    INSERT INTO native_content_candidates_rows(revision,namespace,content_id,schema_version,payload)
        SELECT revision,NEW.namespace,NEW.content_id,NEW.schema_version,NEW.payload FROM content_clock WHERE singleton;
END;
CREATE TRIGGER native_content_candidates_rows_count AFTER INSERT ON native_content_candidates_rows BEGIN
    UPDATE content_publications
       SET candidate_count=candidate_count+1, payload_bytes=payload_bytes+COALESCE(length(NEW.payload),0)
     WHERE revision=NEW.revision AND status='pending';
    SELECT RAISE(ABORT, 'publication is already decided') WHERE changes()<>1;
END;
CREATE TRIGGER native_content_candidates_rows_no_update BEFORE UPDATE ON native_content_candidates_rows BEGIN
    SELECT RAISE(ABORT, 'candidate rows are immutable');
END;
CREATE TRIGGER native_content_candidates_rows_no_delete BEFORE DELETE ON native_content_candidates_rows BEGIN
    SELECT RAISE(ABORT, 'candidate rows are immutable');
END;

CREATE VIEW mapped_content_candidates AS SELECT revision,namespace,content_id,schema_version,payload FROM mapped_content_candidates_rows;
CREATE TRIGGER mapped_content_candidates_submit INSTEAD OF INSERT ON mapped_content_candidates BEGIN
    SELECT RAISE(ABORT, 'publication revisions are assigned by the journal') WHERE NEW.revision IS NOT NULL;
    UPDATE content_clock SET revision=revision+1 WHERE singleton;
    INSERT INTO content_publications(revision) SELECT revision FROM content_clock WHERE singleton;
    INSERT INTO mapped_content_candidates_rows(revision,namespace,content_id,schema_version,payload)
        SELECT revision,NEW.namespace,NEW.content_id,NEW.schema_version,NEW.payload FROM content_clock WHERE singleton;
END;
CREATE TRIGGER mapped_content_candidates_rows_count AFTER INSERT ON mapped_content_candidates_rows BEGIN
    UPDATE content_publications
       SET candidate_count=candidate_count+1, payload_bytes=payload_bytes+COALESCE(length(NEW.payload),0)
     WHERE revision=NEW.revision AND status='pending';
    SELECT RAISE(ABORT, 'publication is already decided') WHERE changes()<>1;
END;
CREATE TRIGGER mapped_content_candidates_rows_no_update BEFORE UPDATE ON mapped_content_candidates_rows BEGIN
    SELECT RAISE(ABORT, 'candidate rows are immutable');
END;
CREATE TRIGGER mapped_content_candidates_rows_no_delete BEFORE DELETE ON mapped_content_candidates_rows BEGIN
    SELECT RAISE(ABORT, 'candidate rows are immutable');
END;
