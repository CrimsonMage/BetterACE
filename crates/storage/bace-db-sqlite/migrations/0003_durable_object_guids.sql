-- Only materialized durable objects need a translation. Existing references
-- retain their immutable alias and every original aggregate stays byte-identical.
CREATE TABLE object_guids (
    guid INTEGER PRIMARY KEY AUTOINCREMENT CHECK(guid > 4294967295),
    alias INTEGER NOT NULL UNIQUE REFERENCES entity_snapshots(object_id)
) STRICT;
INSERT INTO sqlite_sequence(name, seq) VALUES ('object_guids', 4294967295);
INSERT INTO object_guids(alias) SELECT object_id FROM entity_snapshots ORDER BY object_id;

CREATE TRIGGER assign_object_guid AFTER INSERT ON entity_snapshots
BEGIN
    INSERT INTO object_guids(alias) VALUES (NEW.object_id);
END;
CREATE TRIGGER immutable_snapshot_alias BEFORE UPDATE OF object_id ON entity_snapshots
WHEN OLD.object_id <> NEW.object_id
BEGIN
    SELECT RAISE(ABORT, 'snapshot aliases are pinned');
END;
CREATE TRIGGER pinned_object_guid_update BEFORE UPDATE ON object_guids
BEGIN
    SELECT RAISE(ABORT, 'object GUIDs are immutable');
END;
CREATE TRIGGER pinned_object_guid_delete BEFORE DELETE ON object_guids
BEGIN
    SELECT RAISE(ABORT, 'object GUIDs are pinned');
END;
CREATE TRIGGER pinned_object_guid_replace BEFORE INSERT ON object_guids
WHEN EXISTS(SELECT 1 FROM object_guids WHERE alias=NEW.alias)
  OR EXISTS(SELECT 1 FROM object_guids WHERE guid=NEW.guid)
BEGIN
    SELECT RAISE(ABORT, 'object GUID cannot be rebound');
END;
