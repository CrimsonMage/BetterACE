-- Preserve existing referenced player identities while releasing retired names and slots.
PRAGMA defer_foreign_keys=ON;
CREATE TABLE players_next (
    object_id INTEGER PRIMARY KEY REFERENCES character_ownership(character_id),
    account_id INTEGER NOT NULL REFERENCES accounts(id),
    name TEXT NOT NULL CHECK(length(CAST(name AS BLOB)) BETWEEN 1 AND 100),
    canonical_name TEXT NOT NULL,
    slot INTEGER NOT NULL CHECK(slot BETWEEN 0 AND 99),
    is_plussed INTEGER NOT NULL DEFAULT false CHECK(is_plussed IN (0,1)),
    delete_at INTEGER CHECK(delete_at >= 0),
    roster_revision INTEGER NOT NULL DEFAULT 0 CHECK(roster_revision >= 0),
    retired INTEGER NOT NULL DEFAULT false CHECK(retired IN (0,1)),
    CHECK(retired = 0 OR delete_at IS NOT NULL)
) STRICT;
INSERT INTO players_next (object_id,account_id,name,canonical_name,slot,is_plussed)
    SELECT object_id,account_id,name,canonical_name,slot,is_plussed FROM players;
DROP TABLE players;
ALTER TABLE players_next RENAME TO players;
CREATE UNIQUE INDEX player_active_name ON players(canonical_name) WHERE retired=0;
CREATE UNIQUE INDEX player_account ON players(account_id,slot) WHERE retired=0;
CREATE INDEX player_expiring_names ON players(canonical_name,delete_at)
    WHERE retired=0 AND delete_at IS NOT NULL;
-- A deferred DROP records missing-parent checks even after the same identities
-- are restored. Verify the finished schema, then clear those temporary checks.
CREATE TEMP TABLE roster_migration_check (
    foreign_key_violations INTEGER NOT NULL CHECK(foreign_key_violations=0)
);
INSERT INTO roster_migration_check SELECT count(*) FROM pragma_foreign_key_check;
DROP TABLE roster_migration_check;
PRAGMA defer_foreign_keys=OFF;
