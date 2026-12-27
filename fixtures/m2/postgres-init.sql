-- Synthetic M2 PostgreSQL 17.2 fixtures for T01 (multi-schema disambiguation, lazy metadata,
-- stable-key pagination, no-PK, empty, restricted) and T03 (multi-statement, PG InTransactionAborted).

CREATE SCHEMA IF NOT EXISTS audit_m2;
CREATE SCHEMA IF NOT EXISTS tableray_m2;

-- Identically-named `orders` table in `tableray_m2` and `audit_m2` schemas (3-level namespace disambiguation,
-- intentionally leaving M0's `public.orders` and `audit.orders` untouched)
CREATE TABLE IF NOT EXISTS tableray_m2.orders (
    id BIGINT PRIMARY KEY,
    order_no VARCHAR(64) NOT NULL,
    amount NUMERIC(20, 6) NOT NULL,
    status VARCHAR(32) NOT NULL,
    customer_note TEXT NULL,
    payload_json JSONB NULL,
    created_at TIMESTAMPTZ(6) NOT NULL
);

TRUNCATE TABLE tableray_m2.orders;
INSERT INTO tableray_m2.orders (id, order_no, amount, status, customer_note, payload_json, created_at) VALUES
(9007199254740993, 'PG-PUBLIC-0001', 1288.500000, 'paid', 'tableray_m2 模式订单', jsonb_build_object('schema', 'tableray_m2', 'note', '中文多行JSON', 'pad', repeat('A', 6000)), '2026-12-27 08:00:00.123456+00'),
(9223372036854775807, 'PG-PUBLIC-0002', 0.000000, 'pending', '', NULL, '2026-12-27 08:05:00.000000+00');

CREATE TABLE IF NOT EXISTS audit_m2.orders (
    id BIGINT PRIMARY KEY,
    order_no VARCHAR(64) NOT NULL,
    amount NUMERIC(20, 6) NOT NULL,
    status VARCHAR(32) NOT NULL,
    customer_note TEXT NULL,
    payload_json JSONB NULL,
    created_at TIMESTAMPTZ(6) NOT NULL
);

TRUNCATE TABLE audit_m2.orders;
INSERT INTO audit_m2.orders (id, order_no, amount, status, customer_note, payload_json, created_at) VALUES
(9007199254740993, 'PG-AUDIT-0001', 9999.000100, 'archived', 'audit_m2 模式同名订单 · 禁止误选', jsonb_build_object('schema', 'audit_m2', 'note', '审计多行中文JSON', 'pad', repeat('B', 6000)), '2026-12-27 09:00:00.654321+00');

-- Paginated orders table with 35 deterministic rows
CREATE TABLE IF NOT EXISTS tableray_m2.paged_orders (
    id BIGINT PRIMARY KEY,
    order_no VARCHAR(64) NOT NULL,
    amount NUMERIC(20, 6) NOT NULL,
    status VARCHAR(32) NOT NULL,
    customer_note TEXT NULL,
    payload_json TEXT NULL,
    created_at TIMESTAMPTZ(6) NOT NULL
);

TRUNCATE TABLE tableray_m2.paged_orders;
INSERT INTO tableray_m2.paged_orders (id, order_no, amount, status, customer_note, payload_json, created_at)
SELECT
    CASE WHEN n = 35 THEN 9223372036854775807 ELSE 10000 + n END,
    'M2-PG-' || lpad(n::text, 4, '0'),
    ((n * 10)::text || '.000100')::NUMERIC(20, 6),
    CASE WHEN n % 3 = 0 THEN 'cancelled' WHEN n % 2 = 0 THEN 'paid' ELSE 'pending' END,
    CASE WHEN n = 1 THEN '' WHEN n = 2 THEN NULL ELSE 'PG订单备注 #' || n END,
    CASE WHEN n = 1 THEN '{"line1":"PG中文多行JSON",' || E'\n' || '"row":1,' || E'\n' || '"pad":"' || repeat('P', 9000) || '"}'
         WHEN n = 2 THEN NULL
         ELSE '{"row":' || n || '}' END,
    TIMESTAMPTZ '2026-12-27 08:00:00+00' + (n * INTERVAL '123 microseconds')
FROM generate_series(1, 35) AS n;

-- Table intentionally lacking a PRIMARY KEY
CREATE TABLE IF NOT EXISTS tableray_m2.audit_logs_no_pk (
    event_code VARCHAR(32) NOT NULL,
    detail TEXT NULL,
    logged_at TIMESTAMPTZ(6) NOT NULL
);
TRUNCATE TABLE tableray_m2.audit_logs_no_pk;
INSERT INTO tableray_m2.audit_logs_no_pk (event_code, detail, logged_at) VALUES
('LOGIN', 'pg-no-pk-1', '2026-12-27 08:01:00+00'),
('QUERY', 'pg-no-pk-2', '2026-12-27 08:02:00+00'),
('LOGOUT', NULL, '2026-12-27 08:03:00+00');

-- Empty table (0 rows, full column headers)
CREATE TABLE IF NOT EXISTS tableray_m2.empty_invoices (
    invoice_id BIGINT PRIMARY KEY,
    invoice_no VARCHAR(64) NOT NULL,
    total_amount NUMERIC(18, 4) NOT NULL
);
TRUNCATE TABLE tableray_m2.empty_invoices;

-- Restricted table inaccessible to tableray_ro
CREATE TABLE IF NOT EXISTS tableray_m2.restricted_payroll (
    employee_id BIGINT PRIMARY KEY,
    band VARCHAR(16) NOT NULL
);
TRUNCATE TABLE tableray_m2.restricted_payroll;
INSERT INTO tableray_m2.restricted_payroll (employee_id, band) VALUES (1, 'L9');

-- Scratch table for transaction commit/rollback/aborted tests
CREATE TABLE IF NOT EXISTS tableray_m2.tx_scratch (
    tag TEXT PRIMARY KEY,
    val INT NOT NULL
);
TRUNCATE TABLE tableray_m2.tx_scratch;

-- Grants
GRANT USAGE, CREATE ON SCHEMA audit_m2, tableray_m2 TO tableray_rw;
GRANT ALL PRIVILEGES ON ALL TABLES IN SCHEMA audit_m2, tableray_m2 TO tableray_rw;

GRANT USAGE ON SCHEMA audit_m2, tableray_m2 TO tableray_ro;
GRANT SELECT ON tableray_m2.orders, audit_m2.orders, tableray_m2.paged_orders, tableray_m2.audit_logs_no_pk, tableray_m2.empty_invoices TO tableray_ro;
REVOKE ALL ON tableray_m2.restricted_payroll FROM tableray_ro;
