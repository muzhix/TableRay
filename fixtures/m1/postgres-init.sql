-- Synthetic M1 PostgreSQL 17.2 multi-schema & wide-table fixtures (zero real data)

CREATE SCHEMA IF NOT EXISTS sales_dev;
CREATE SCHEMA IF NOT EXISTS sales_test;
CREATE SCHEMA IF NOT EXISTS tableray_m1;

CREATE TABLE IF NOT EXISTS sales_dev.orders (
    id BIGINT PRIMARY KEY,
    order_no VARCHAR(64) NOT NULL,
    amount NUMERIC(20, 6) NOT NULL,
    status VARCHAR(32) NOT NULL,
    customer_note TEXT NULL,
    payload_json TEXT NULL,
    created_at TIMESTAMPTZ(6) NOT NULL
);

TRUNCATE TABLE sales_dev.orders;
INSERT INTO sales_dev.orders (id, order_no, amount, status, customer_note, payload_json, created_at) VALUES
(
    9007199254740993,
    'DEV-PG-0001',
    1288.500000,
    'pending',
    '开发环境 PG 样本 · 中文备注',
    '{"env":"dev","dialect":"postgres17","pad":"' || repeat('D', 6000) || '"}',
    '2026-12-26 09:00:00.123456+00'
),
(
    9223372036854775807,
    'DEV-PG-0002',
    0.000000,
    'paid',
    '',
    NULL,
    '2026-12-26 09:05:00.000000+00'
),
(
    1003,
    'DEV-PG-0003',
    -999999999999.999999,
    'cancelled',
    NULL,
    '{"env":"dev","short":true}',
    '2026-12-26 09:10:00.654321+00'
);

CREATE TABLE IF NOT EXISTS sales_test.orders (
    id BIGINT PRIMARY KEY,
    order_no VARCHAR(64) NOT NULL,
    amount NUMERIC(20, 6) NOT NULL,
    status VARCHAR(32) NOT NULL,
    customer_note TEXT NULL,
    payload_json TEXT NULL,
    created_at TIMESTAMPTZ(6) NOT NULL
);

TRUNCATE TABLE sales_test.orders;
INSERT INTO sales_test.orders (id, order_no, amount, status, customer_note, payload_json, created_at) VALUES
(
    9007199254740993,
    'TEST-PG-0001',
    4520.000100,
    'paid',
    '测试环境 PG 同名订单 · 禁止误选',
    '{"env":"test","dialect":"postgres17","note":"测试库多行中文JSON","blob":"' || repeat('P', 6000) || '"}',
    '2026-12-26 10:00:00.123456+00'
),
(
    9223372036854775807,
    'TEST-PG-0002',
    1234567890.000100,
    'pending',
    '',
    '{"env":"test","kind":"large_json_128k","pad":"' || repeat('Q', 131072) || '"}',
    '2026-12-26 10:15:00.000000+00'
),
(
    1003,
    'TEST-PG-0003',
    0.000000,
    'cancelled',
    NULL,
    NULL,
    '2026-12-26 10:20:00.999999+00'
);

CREATE TABLE IF NOT EXISTS tableray_m1.restricted_secrets (
    id BIGINT PRIMARY KEY,
    secret_label TEXT NOT NULL
);

TRUNCATE TABLE tableray_m1.restricted_secrets;
INSERT INTO tableray_m1.restricted_secrets (id, secret_label) VALUES (1, 'synthetic-restricted-row');

CREATE TABLE IF NOT EXISTS tableray_m1.empty_orders (
    id BIGINT PRIMARY KEY,
    order_no VARCHAR(64) NOT NULL,
    amount NUMERIC(20, 6) NULL
);

CREATE TABLE IF NOT EXISTS tableray_m1.d02_scratch (
    run_tag TEXT PRIMARY KEY,
    note TEXT NOT NULL
);

-- 200-column wide table
DO $$
DECLARE
    i INT;
    ddl TEXT := 'CREATE TABLE IF NOT EXISTS tableray_m1.wide_200_cols (id BIGINT PRIMARY KEY';
BEGIN
    FOR i IN 1..199 LOOP
        IF i IN (5, 50, 150) THEN
            ddl := ddl || format(', col_%s TEXT NULL', lpad(i::text, 3, '0'));
        ELSE
            ddl := ddl || format(', col_%s VARCHAR(64) NULL', lpad(i::text, 3, '0'));
        END IF;
    END LOOP;
    ddl := ddl || ')';
    EXECUTE ddl;
END
$$;

TRUNCATE TABLE tableray_m1.wide_200_cols;
INSERT INTO tableray_m1.wide_200_cols (id, col_001, col_005, col_050, col_150, col_199) VALUES
(1, 'wide-row-1', repeat('X', 8192), '{"wide_col":50}', repeat('Y', 16384), 'tail-1'),
(2, 'wide-row-2', '', NULL, 'short', 'tail-2');

-- Grants: tableray_rw gets full privileges; tableray_ro gets SELECT EXCEPT restricted_secrets
GRANT USAGE, CREATE ON SCHEMA sales_dev, sales_test, tableray_m1 TO tableray_rw;
GRANT ALL PRIVILEGES ON ALL TABLES IN SCHEMA sales_dev, sales_test, tableray_m1 TO tableray_rw;

GRANT USAGE ON SCHEMA sales_dev, sales_test, tableray_m1 TO tableray_ro;
GRANT SELECT ON ALL TABLES IN SCHEMA sales_dev, sales_test TO tableray_ro;
GRANT SELECT ON tableray_m1.empty_orders, tableray_m1.wide_200_cols TO tableray_ro;
REVOKE ALL ON tableray_m1.restricted_secrets FROM tableray_ro;
