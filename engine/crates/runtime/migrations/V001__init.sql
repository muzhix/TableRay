-- TableRay Local SQLite Schema V001 (Immutable once shipped; append V002+ for future changes).
-- Aligns strictly with blueprint.md §10 (all 9 tables, prefixed ULID primary keys, UTC RFC 3339 timestamps).

CREATE TABLE IF NOT EXISTS connection_profiles (
    connection_id      TEXT PRIMARY KEY,
    name               TEXT NOT NULL,
    group_name         TEXT NOT NULL DEFAULT '',
    environment_tag_json TEXT NOT NULL,
    safety_profile     TEXT NOT NULL CHECK (safety_profile IN ('standard', 'protected', 'read_only_guard')),
    dialect            TEXT NOT NULL CHECK (dialect IN ('mysql84', 'postgres17')),
    host               TEXT NOT NULL,
    port               INTEGER NOT NULL,
    username           TEXT NOT NULL,
    default_database   TEXT,
    timezone_policy    TEXT,
    tls_policy_json    TEXT NOT NULL,
    ssh_policy_json    TEXT NOT NULL,
    credential_ref     TEXT,
    config_revision    INTEGER NOT NULL DEFAULT 1,
    updated_at         TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS workspace_layouts (
    workspace_id          TEXT PRIMARY KEY,
    connection_id         TEXT NOT NULL UNIQUE,
    open_documents_json   TEXT NOT NULL,
    table_view_prefs_json TEXT NOT NULL,
    panel_geometry_json   TEXT NOT NULL,
    updated_at            TEXT NOT NULL,
    FOREIGN KEY (connection_id) REFERENCES connection_profiles(connection_id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS schema_snapshots (
    snapshot_id       TEXT PRIMARY KEY,
    connection_id     TEXT NOT NULL,
    config_revision   INTEGER NOT NULL,
    account_context   TEXT NOT NULL,
    database_name     TEXT NOT NULL,
    schema_name       TEXT,
    dialect           TEXT NOT NULL CHECK (dialect IN ('mysql84', 'postgres17')),
    dialect_version   TEXT NOT NULL,
    snapshot_revision INTEGER NOT NULL,
    schema_digest     TEXT NOT NULL,
    payload_json      TEXT NOT NULL,
    captured_at       TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_schema_snapshots_lookup
    ON schema_snapshots(connection_id, database_name, schema_name, snapshot_revision DESC);

CREATE TABLE IF NOT EXISTS change_plans (
    plan_id                TEXT PRIMARY KEY,
    plan_kind              TEXT NOT NULL CHECK (plan_kind IN ('row_edit', 'ddl', 'migration')),
    target_identity_json   TEXT NOT NULL,
    base_snapshot_revision INTEGER NOT NULL,
    plan_status            TEXT NOT NULL,
    risk_summary_json      TEXT NOT NULL,
    steps_json             TEXT NOT NULL,
    created_at             TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS task_jobs (
    task_id       TEXT PRIMARY KEY,
    task_kind     TEXT NOT NULL CHECK (task_kind IN ('row_apply', 'ddl_apply', 'export', 'import', 'script_run')),
    connection_id TEXT NOT NULL,
    plan_id       TEXT,
    scope_summary TEXT NOT NULL,
    status        TEXT NOT NULL CHECK (status IN ('running', 'succeeded', 'failed', 'cancelled', 'pending_verification')),
    progress_json TEXT NOT NULL,
    started_at    TEXT NOT NULL,
    finished_at   TEXT
);

CREATE INDEX IF NOT EXISTS idx_task_jobs_status
    ON task_jobs(status, started_at DESC);

CREATE TABLE IF NOT EXISTS execution_receipts (
    receipt_id         TEXT PRIMARY KEY,
    task_id            TEXT NOT NULL,
    step_index         INTEGER NOT NULL,
    phase              TEXT NOT NULL,
    affected_summary   TEXT NOT NULL,
    error_category     TEXT,
    server_code        INTEGER,
    sqlstate           TEXT,
    safe_to_retry      INTEGER NOT NULL DEFAULT 0,
    verification_guide TEXT,
    recorded_at        TEXT NOT NULL,
    FOREIGN KEY (task_id) REFERENCES task_jobs(task_id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS verification_items (
    verification_id       TEXT PRIMARY KEY,
    source_kind           TEXT NOT NULL CHECK (source_kind IN ('task_job', 'query_run')),
    source_ref_id         TEXT NOT NULL,
    scope_kind            TEXT NOT NULL CHECK (scope_kind IN ('object', 'database')),
    scope_target_json     TEXT NOT NULL,
    expected_summary_json TEXT NOT NULL,
    status                TEXT NOT NULL CHECK (status IN ('open', 'verified_by_readback', 'manually_cleared')),
    resolution_note       TEXT,
    created_at            TEXT NOT NULL,
    resolved_at           TEXT
);

CREATE INDEX IF NOT EXISTS idx_verification_items_open
    ON verification_items(status, scope_kind, created_at DESC);

CREATE TABLE IF NOT EXISTS query_history (
    history_id       TEXT PRIMARY KEY,
    connection_id    TEXT NOT NULL,
    database_name    TEXT NOT NULL,
    sql_text         TEXT NOT NULL,
    execution_status TEXT NOT NULL,
    duration_ms      INTEGER NOT NULL,
    executed_at      TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_query_history_conn_time
    ON query_history(connection_id, executed_at DESC);

CREATE TABLE IF NOT EXISTS format_migrations (
    schema_version INTEGER PRIMARY KEY,
    applied_at     TEXT NOT NULL,
    backup_uri     TEXT,
    checksum       TEXT NOT NULL
);
