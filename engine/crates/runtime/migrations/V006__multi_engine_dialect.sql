-- TableRay Local SQLite Schema V006 (Immutable once shipped; never edit V001..V005).
-- ADR-0014: Replace hardcoded dialect CHECK constraints with open non-empty `engine_kind`
-- column across `connection_profiles`, `schema_snapshots`, and `saved_queries`, normalizing
-- legacy slugs `'mysql84' -> 'mysql'` and `'postgres17' -> 'postgres'`.
--
-- IMPORTANT: Caller (`open_and_migrate_db`) MUST disable `PRAGMA foreign_keys = OFF` outside
-- the transaction before running this script, verify `PRAGMA foreign_key_check` returns 0 rows
-- inside the transaction, and restore `PRAGMA foreign_keys = ON` after commit/rollback.

-- 1. Rebuild `connection_profiles` (`dialect` -> `engine_kind`)
CREATE TABLE connection_profiles_v6 (
    connection_id        TEXT PRIMARY KEY,
    name                 TEXT NOT NULL,
    group_name           TEXT NOT NULL DEFAULT '',
    environment_tag_json TEXT NOT NULL,
    safety_profile       TEXT NOT NULL CHECK (safety_profile IN ('standard', 'protected', 'read_only_guard')),
    engine_kind          TEXT NOT NULL CHECK (length(trim(engine_kind)) > 0),
    host                 TEXT NOT NULL,
    port                 INTEGER NOT NULL,
    username             TEXT NOT NULL,
    default_database     TEXT,
    timezone_policy      TEXT,
    tls_policy_json      TEXT NOT NULL,
    ssh_policy_json      TEXT NOT NULL,
    credential_ref       TEXT,
    config_revision      INTEGER NOT NULL DEFAULT 1,
    updated_at           TEXT NOT NULL
);

INSERT INTO connection_profiles_v6 (
    connection_id, name, group_name, environment_tag_json, safety_profile, engine_kind,
    host, port, username, default_database, timezone_policy, tls_policy_json,
    ssh_policy_json, credential_ref, config_revision, updated_at
)
SELECT
    connection_id, name, group_name, environment_tag_json, safety_profile,
    CASE dialect
        WHEN 'mysql84' THEN 'mysql'
        WHEN 'postgres17' THEN 'postgres'
        ELSE dialect
    END,
    host, port, username, default_database, timezone_policy, tls_policy_json,
    ssh_policy_json, credential_ref, config_revision, updated_at
FROM connection_profiles;

DROP TABLE connection_profiles;
ALTER TABLE connection_profiles_v6 RENAME TO connection_profiles;

-- 2. Rebuild `schema_snapshots` (`dialect` -> `engine_kind`) and recreate its indexes
CREATE TABLE schema_snapshots_v6 (
    snapshot_id       TEXT PRIMARY KEY,
    connection_id     TEXT NOT NULL,
    config_revision   INTEGER NOT NULL,
    account_context   TEXT NOT NULL,
    database_name     TEXT NOT NULL,
    schema_name       TEXT,
    engine_kind       TEXT NOT NULL CHECK (length(trim(engine_kind)) > 0),
    dialect_version   TEXT NOT NULL,
    snapshot_revision INTEGER NOT NULL,
    schema_digest     TEXT NOT NULL,
    payload_json      TEXT NOT NULL,
    captured_at       TEXT NOT NULL
);

INSERT INTO schema_snapshots_v6 (
    snapshot_id, connection_id, config_revision, account_context,
    database_name, schema_name, engine_kind, dialect_version,
    snapshot_revision, schema_digest, payload_json, captured_at
)
SELECT
    snapshot_id, connection_id, config_revision, account_context,
    database_name, schema_name,
    CASE dialect
        WHEN 'mysql84' THEN 'mysql'
        WHEN 'postgres17' THEN 'postgres'
        ELSE dialect
    END,
    dialect_version, snapshot_revision, schema_digest, payload_json, captured_at
FROM schema_snapshots;

DROP TABLE schema_snapshots;
ALTER TABLE schema_snapshots_v6 RENAME TO schema_snapshots;

CREATE INDEX IF NOT EXISTS idx_schema_snapshots_lookup
    ON schema_snapshots(connection_id, database_name, schema_name, snapshot_revision DESC);

CREATE INDEX IF NOT EXISTS idx_schema_snapshots_captured_at
    ON schema_snapshots(captured_at DESC);

-- 3. Rebuild `saved_queries` (`dialect` -> `engine_kind`, preserving `'any'`) and recreate index + FK
CREATE TABLE saved_queries_v6 (
    saved_query_id   TEXT PRIMARY KEY,
    connection_id    TEXT,
    engine_kind      TEXT NOT NULL CHECK (length(trim(engine_kind)) > 0),
    title            TEXT NOT NULL,
    database_name    TEXT,
    schema_name      TEXT,
    sql_text         TEXT NOT NULL,
    folder_name      TEXT NOT NULL DEFAULT '',
    is_pinned        INTEGER NOT NULL DEFAULT 0,
    created_at       TEXT NOT NULL,
    updated_at       TEXT NOT NULL,
    last_opened_at   TEXT,
    FOREIGN KEY (connection_id) REFERENCES connection_profiles(connection_id) ON DELETE CASCADE
);

INSERT INTO saved_queries_v6 (
    saved_query_id, connection_id, engine_kind, title, database_name, schema_name,
    sql_text, folder_name, is_pinned, created_at, updated_at, last_opened_at
)
SELECT
    saved_query_id, connection_id,
    CASE dialect
        WHEN 'mysql84' THEN 'mysql'
        WHEN 'postgres17' THEN 'postgres'
        ELSE dialect
    END,
    title, database_name, schema_name,
    sql_text, folder_name, is_pinned, created_at, updated_at, last_opened_at
FROM saved_queries;

DROP TABLE saved_queries;
ALTER TABLE saved_queries_v6 RENAME TO saved_queries;

CREATE INDEX IF NOT EXISTS idx_saved_queries_conn_pin
    ON saved_queries(connection_id, is_pinned DESC, updated_at DESC);
