-- Synthetic V004 fixture seed (plain-text auditable SQL, zero real credentials)
-- Used by M5-10 automated SQLite upgrade drill: v4 -> v5 with automatic 0600 backup.

INSERT INTO connection_profiles (
    connection_id, name, group_name, environment_tag_json, safety_profile, dialect,
    host, port, username, default_database, timezone_policy, tls_policy_json,
    ssh_policy_json, credential_ref, config_revision, updated_at
) VALUES (
    'conn_seed_v4_pg', 'Seed V4 Test PG17', 'fixtures',
    '{"name":"测试","color_token":"EnvironmentTest"}', 'standard', 'postgres17',
    '127.0.0.1', 5432, 'fixture_pg', 'sales_test', 'UTC',
    '"Disabled"', '{"mode":"None"}', NULL, 3, '2026-12-01T10:00:00Z'
);

INSERT INTO saved_queries (
    saved_query_id, connection_id, dialect, title, database_name, schema_name,
    sql_text, folder_name, is_pinned, created_at, updated_at, last_opened_at
) VALUES (
    'sq_seed_v4_01', 'conn_seed_v4_pg', 'postgres17', '订单巡检', 'sales_test', 'public',
    'SELECT id, status FROM "public"."orders" LIMIT 20;', '日常', 1,
    '2026-12-01T10:05:00Z', '2026-12-01T10:05:00Z', '2026-12-01T10:10:00Z'
);

INSERT INTO task_jobs (
    task_id, task_kind, connection_id, plan_id, scope_summary, status,
    progress_json, started_at, finished_at
) VALUES (
    'task_seed_v4_imp', 'import', 'conn_seed_v4_pg', NULL, 'sales_test.public.orders', 'succeeded',
    '{"total":100,"done":100}', '2026-12-01T10:15:00Z', '2026-12-01T10:16:00Z'
);

INSERT INTO import_resume_metadata (
    task_id, payload_json, updated_at
) VALUES (
    'task_seed_v4_imp', '{"committed_rows":100,"failed_rows":0}', '2026-12-01T10:16:00Z'
);
