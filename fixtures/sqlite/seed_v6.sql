-- Synthetic V006 fixture seed (plain-text auditable SQL, zero real credentials)
-- Used by ME2-01 automated SQLite upgrade drill: v6 -> v7 with polymorphic endpoint conversion & FK protection.

INSERT INTO connection_profiles (
    connection_id, name, group_name, environment_tag_json, safety_profile, engine_kind,
    host, port, username, default_database, timezone_policy, tls_policy_json,
    ssh_policy_json, credential_ref, config_revision, updated_at
) VALUES (
    'conn_seed_v6_mysql', 'Seed V6 MySQL', 'fixtures',
    '{"name":"开发","symbol_name":"hammer.circle.fill","color_token":"Blue"}', 'standard', 'mysql',
    '127.0.0.1', 13306, 'fixture_mysql', 'sales_dev', 'UTC',
    '"Disabled"', '{"mode":"none"}', 'cred_v6_mysql', 3, '2027-01-02T09:00:00Z'
);

INSERT INTO connection_profiles (
    connection_id, name, group_name, environment_tag_json, safety_profile, engine_kind,
    host, port, username, default_database, timezone_policy, tls_policy_json,
    ssh_policy_json, credential_ref, config_revision, updated_at
) VALUES (
    'conn_seed_v6_pg', 'Seed V6 PG', 'fixtures',
    '{"name":"生产","symbol_name":"exclamationmark.shield.fill","color_token":"Red"}', 'read_only_guard', 'postgres',
    'db.example.internal', 5432, 'fixture_pg', 'sales_prod', 'UTC',
    '{"VerifyFull":{"custom_ca_pem":null}}', '{"mode":"none"}', NULL, 5, '2027-01-02T09:05:00Z'
);

INSERT INTO workspace_layouts (
    workspace_id, connection_id, open_documents_json, table_view_prefs_json,
    panel_geometry_json, updated_at
) VALUES
    ('ws_seed_v6_mysql', 'conn_seed_v6_mysql', '["orders"]', '{}', '{}', '2027-01-02T09:10:00Z'),
    ('ws_seed_v6_pg', 'conn_seed_v6_pg', '["public.orders"]', '{}', '{}', '2027-01-02T09:11:00Z');

INSERT INTO saved_queries (
    saved_query_id, connection_id, engine_kind, title, database_name, schema_name,
    sql_text, folder_name, is_pinned, created_at, updated_at, last_opened_at
) VALUES
    ('sq_seed_v6_mysql', 'conn_seed_v6_mysql', 'mysql', 'V6 MySQL 巡检', 'sales_dev', NULL,
     'SELECT 1;', '日常', 1, '2027-01-02T09:15:00Z', '2027-01-02T09:15:00Z', NULL);

INSERT INTO recent_sql_files (
    recent_file_id, connection_id, file_path, display_name, last_opened_at
) VALUES
    ('rf_seed_v6_pg', 'conn_seed_v6_pg', '/tmp/me2_pg_check.sql', 'me2_pg_check.sql', '2027-01-02T09:20:00Z');
