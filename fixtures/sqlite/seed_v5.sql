-- Synthetic V005 fixture seed (plain-text auditable SQL, zero real credentials)
-- Used by ME1-03 automated SQLite upgrade drill: v5 -> v6 with FK cascade protection.

INSERT INTO connection_profiles (
    connection_id, name, group_name, environment_tag_json, safety_profile, dialect,
    host, port, username, default_database, timezone_policy, tls_policy_json,
    ssh_policy_json, credential_ref, config_revision, updated_at
) VALUES (
    'conn_seed_v5_mysql', 'Seed V5 MySQL', 'fixtures',
    '{"name":"开发","symbol_name":"hammer.circle.fill","color_token":"Blue"}', 'standard', 'mysql84',
    '127.0.0.1', 13306, 'fixture_mysql', 'sales_dev', 'UTC',
    '"Disabled"', '{"mode":"None"}', NULL, 2, '2027-01-01T08:00:00Z'
);

INSERT INTO connection_profiles (
    connection_id, name, group_name, environment_tag_json, safety_profile, dialect,
    host, port, username, default_database, timezone_policy, tls_policy_json,
    ssh_policy_json, credential_ref, config_revision, updated_at
) VALUES (
    'conn_seed_v5_pg', 'Seed V5 PG', 'fixtures',
    '{"name":"测试","symbol_name":"checkmark.seal.fill","color_token":"Teal"}', 'protected', 'postgres17',
    '127.0.0.1', 15432, 'fixture_pg', 'sales_test', 'UTC',
    '"Disabled"', '{"mode":"None"}', NULL, 4, '2027-01-01T08:05:00Z'
);

INSERT INTO workspace_layouts (
    workspace_id, connection_id, open_documents_json, table_view_prefs_json,
    panel_geometry_json, updated_at
) VALUES
    ('ws_seed_v5_mysql', 'conn_seed_v5_mysql', '["orders"]', '{}', '{}', '2027-01-01T08:10:00Z'),
    ('ws_seed_v5_pg', 'conn_seed_v5_pg', '["public.orders"]', '{}', '{}', '2027-01-01T08:11:00Z');

INSERT INTO saved_queries (
    saved_query_id, connection_id, dialect, title, database_name, schema_name,
    sql_text, folder_name, is_pinned, created_at, updated_at, last_opened_at
) VALUES
    ('sq_seed_v5_mysql', 'conn_seed_v5_mysql', 'mysql84', 'MySQL 订单巡检', 'sales_dev', NULL,
     'SELECT id FROM `orders` LIMIT 10;', '日常', 1, '2027-01-01T08:15:00Z', '2027-01-01T08:15:00Z', NULL),
    ('sq_seed_v5_pg', 'conn_seed_v5_pg', 'postgres17', 'PG 订单巡检', 'sales_test', 'public',
     'SELECT id FROM "public"."orders" LIMIT 10;', '日常', 0, '2027-01-01T08:16:00Z', '2027-01-01T08:16:00Z', NULL),
    ('sq_seed_v5_any', NULL, 'any', '通用心跳查询', NULL, NULL,
     'SELECT 1;', '通用', 1, '2027-01-01T08:17:00Z', '2027-01-01T08:17:00Z', NULL);

INSERT INTO recent_sql_files (
    recent_file_id, connection_id, file_path, display_name, last_opened_at
) VALUES
    ('rf_seed_v5_mysql', 'conn_seed_v5_mysql', '/tmp/me1_mysql_check.sql', 'me1_mysql_check.sql', '2027-01-01T08:20:00Z'),
    ('rf_seed_v5_pg', 'conn_seed_v5_pg', '/tmp/me1_pg_check.sql', 'me1_pg_check.sql', '2027-01-01T08:21:00Z');

INSERT INTO schema_snapshots (
    snapshot_id, connection_id, config_revision, account_context,
    database_name, schema_name, dialect, dialect_version,
    snapshot_revision, schema_digest, payload_json, captured_at
) VALUES (
    'snap_seed_v5_mysql', 'conn_seed_v5_mysql', 2, 'fixture_mysql@127.0.0.1:13306',
    'sales_dev', NULL, 'mysql84', '8.4.4',
    1, 'seed-v5-digest',
    '{"schema_v":1,"snapshot_id":"snap_seed_v5_mysql","endpoint":{"connection_id":"conn_seed_v5_mysql","config_revision":2,"account_context":"fixture_mysql@127.0.0.1:13306","dialect":"MySql84","dialect_version":"8.4.4","database":"sales_dev","schema":null}}',
    '2027-01-01T08:25:00Z'
);

INSERT INTO verification_items (
    verification_id, source_kind, source_ref_id, scope_kind, scope_target_json,
    expected_summary_json, status, resolution_note, created_at, resolved_at
) VALUES (
    'ver_seed_v5_open', 'task_job', 'task_seed_v5_01', 'object',
    '{"Object":{"target":{"connection_id":"conn_seed_v5_mysql","config_revision":2,"account_context":"fixture_mysql@127.0.0.1:13306","database":"sales_dev","schema":null,"object_type":"Table","object_name":"orders"}}}',
    '{"summary":"v5 open verification item"}', 'open', NULL,
    '2027-01-01T08:30:00Z', NULL
);
