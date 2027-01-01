-- Never infer a free projectile from a missing snapshot. Only new reservations
-- above the shared dynamic high-water mark may enter this exclusive namespace.
CREATE TABLE projectile_aliases (
    alias INTEGER PRIMARY KEY CHECK(alias BETWEEN 2147483648 AND 4294967294),
    epoch INTEGER NOT NULL CHECK(epoch BETWEEN 1 AND 2147483647),
    instance INTEGER NOT NULL CHECK(instance BETWEEN 0 AND 65535)
) STRICT;
CREATE INDEX projectile_previous_owner ON projectile_aliases(epoch,alias)
    WHERE instance < 65535;

CREATE TRIGGER projectile_excludes_snapshot BEFORE INSERT ON entity_snapshots
WHEN EXISTS (SELECT 1 FROM projectile_aliases WHERE alias=NEW.object_id)
BEGIN
    SELECT RAISE(ABORT, 'projectile alias reserved');
END;
CREATE TRIGGER projectile_exclusive BEFORE INSERT ON projectile_aliases
WHEN EXISTS (SELECT 1 FROM entity_snapshots WHERE object_id=NEW.alias)
    OR EXISTS (SELECT 1 FROM projectile_aliases WHERE alias=NEW.alias)
    OR NEW.instance <> 0 OR NEW.epoch <> (SELECT epoch FROM world_execution_epoch WHERE singleton)
BEGIN
    SELECT RAISE(ABORT, 'invalid projectile reservation');
END;
CREATE TRIGGER projectile_renew BEFORE UPDATE ON projectile_aliases
WHEN NEW.alias <> OLD.alias OR NEW.instance <> OLD.instance + 1
    OR NEW.epoch < OLD.epoch OR NEW.epoch <> (SELECT epoch FROM world_execution_epoch WHERE singleton)
BEGIN
    SELECT RAISE(ABORT, 'invalid projectile renewal');
END;
CREATE TRIGGER projectile_pinned BEFORE DELETE ON projectile_aliases
BEGIN
    SELECT RAISE(ABORT, 'projectile aliases stay reserved');
END;
