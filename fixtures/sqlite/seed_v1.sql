-- Synthetic V001 fixture seed (plain-text auditable SQL, zero real credentials)
-- Used by M5-10 automated SQLite upgrade drill: v1 -> v5 with automatic 0600 backup.

INSERT INTO connection_profiles (
    connection_id, name, group_name, environment_tag_json, safety_profile, dialect,
    host, port, username, default_database, timezone_policy, tls_policy_json,
    ssh_policy_json, credential_ref, config_revision, updated_at
) VALUES (
    'conn_seed_v1_dev', 'Seed V1 Dev MySQL', 'fixtures',
    '{"name":"开发","color_token":"EnvironmentDev"}', 'standard', 'mysql84',
    '127.0.0.1', 3306, 'fixture_user', 'sales_dev', 'UTC',
    '"Disabled"', '{"mode":"None"}', NULL, 2, '2026-01-15T08:00:00Z'
);

INSERT INTO workspace_layouts (
    workspace_id, connection_id, open_documents_json, table_view_prefs_json,
    panel_geometry_json, updated_at
) VALUES (
    'ws_seed_v1', 'conn_seed_v1_dev', '["orders"]', '{}', '{}', '2026-01-15T08:05:00Z'
);

INSERT INTO verification_items (
    verification_id, source_kind, source_ref_id, scope_kind, scope_target_json,
    expected_summary_json, status, resolution_note, created_at, resolved_at
) VALUES (
    'ver_seed_v1_open', 'task_job', 'task_seed_v1_01', 'object',
    '{"Object":{"target":{"connection_id":"conn_seed_v1_dev","config_revision":2,"account_context":"fixture_user@127.0.0.1:3306","database":"sales_dev","schema":null,"object_type":"Table","object_name":"orders"}}}',
    '{"summary":"synthetic pending verification"}', 'open', NULL,
    '2026-01-15T08:10:00Z', NULL
);
