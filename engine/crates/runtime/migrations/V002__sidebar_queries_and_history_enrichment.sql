-- TableRay Local SQLite Schema V002 (Immutable once shipped; append V003+ for future changes).
-- Adds persistent saved queries, recent local SQL file references, and richer query history metadata.

CREATE TABLE IF NOT EXISTS saved_queries (
    saved_query_id   TEXT PRIMARY KEY,
    connection_id    TEXT,
    dialect          TEXT NOT NULL CHECK (dialect IN ('mysql84', 'postgres17', 'any')),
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

CREATE INDEX IF NOT EXISTS idx_saved_queries_conn_pin
    ON saved_queries(connection_id, is_pinned DESC, updated_at DESC);

CREATE TABLE IF NOT EXISTS recent_sql_files (
    recent_file_id   TEXT PRIMARY KEY,
    connection_id    TEXT NOT NULL,
    file_path        TEXT NOT NULL,
    display_name     TEXT NOT NULL,
    last_opened_at   TEXT NOT NULL,
    UNIQUE(connection_id, file_path),
    FOREIGN KEY (connection_id) REFERENCES connection_profiles(connection_id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_recent_sql_files_conn_time
    ON recent_sql_files(connection_id, last_opened_at DESC);

ALTER TABLE query_history ADD COLUMN schema_name TEXT;
ALTER TABLE query_history ADD COLUMN row_count INTEGER;
ALTER TABLE query_history ADD COLUMN error_summary TEXT;
ALTER TABLE query_history ADD COLUMN verification_id TEXT;
