-- TableRay Local SQLite Schema V007 (Immutable once shipped; never edit V001..V006).
-- ADR-0015: Consolidate `connection_profiles` transport fields into strongly-typed polymorphic
-- endpoint columns (`endpoint_kind`, `endpoint_json`, `endpoint_summary`) while losslessly
-- converting all existing TCP rows into canonical `ConnectionEndpoint::Tcp` JSON.
--
-- IMPORTANT: Caller (`open_and_migrate_db`) MUST disable `PRAGMA foreign_keys = OFF` outside
-- the transaction before running this script, verify `PRAGMA foreign_key_check` returns 0 rows
-- inside the transaction, and restore `PRAGMA foreign_keys = ON` after commit/rollback.

CREATE TABLE connection_profiles_v7 (
    connection_id        TEXT PRIMARY KEY,
    name                 TEXT NOT NULL,
    group_name           TEXT NOT NULL DEFAULT '',
    environment_tag_json TEXT NOT NULL,
    safety_profile       TEXT NOT NULL CHECK (safety_profile IN ('standard', 'protected', 'read_only_guard')),
    engine_kind          TEXT NOT NULL CHECK (length(trim(engine_kind)) > 0),
    endpoint_kind        TEXT NOT NULL CHECK (endpoint_kind IN ('tcp', 'local_file', 'cloud_http')),
    endpoint_json        TEXT NOT NULL,
    endpoint_summary     TEXT NOT NULL DEFAULT '',
    default_database     TEXT,
    timezone_policy      TEXT,
    config_revision      INTEGER NOT NULL DEFAULT 1,
    updated_at           TEXT NOT NULL
);

INSERT INTO connection_profiles_v7 (
    connection_id, name, group_name, environment_tag_json, safety_profile, engine_kind,
    endpoint_kind, endpoint_json, endpoint_summary,
    default_database, timezone_policy, config_revision, updated_at
)
SELECT
    connection_id,
    name,
    group_name,
    environment_tag_json,
    safety_profile,
    engine_kind,
    'tcp',
    json_object(
        'kind', 'tcp',
        'host', host,
        'port', port,
        'username', username,
        'tls_policy', CASE
            WHEN json_valid(tls_policy_json) THEN json(tls_policy_json)
            ELSE 'Disabled'
        END,
        'ssh_policy', CASE
            WHEN ssh_policy_json = '{"mode":"None"}' THEN json('{"mode":"none"}')
            WHEN json_valid(ssh_policy_json) THEN json(ssh_policy_json)
            ELSE json('{"mode":"none"}')
        END,
        'credential_ref', credential_ref
    ),
    host || ':' || port,
    default_database,
    timezone_policy,
    config_revision,
    updated_at
FROM connection_profiles;

DROP TABLE connection_profiles;
ALTER TABLE connection_profiles_v7 RENAME TO connection_profiles;
