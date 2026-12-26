-- Synthetic M0 PostgreSQL 17.2 verification fixtures (zero real data)

CREATE SCHEMA IF NOT EXISTS audit;

DO $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM pg_type WHERE typname = 'order_status_enum') THEN
        CREATE TYPE public.order_status_enum AS ENUM ('pending', 'paid', 'cancelled');
    END IF;
    IF NOT EXISTS (SELECT 1 FROM pg_type WHERE typname = 'money_amount') THEN
        CREATE TYPE public.money_amount AS (currency VARCHAR(8), amount NUMERIC(20, 6));
    END IF;
END
$$;

CREATE TABLE IF NOT EXISTS public.type_matrix (
    id BIGINT PRIMARY KEY,
    i64_col BIGINT NOT NULL,
    num_col NUMERIC(30, 6) NOT NULL,
    txt_col TEXT NULL,
    ts_col TIMESTAMP(6) WITHOUT TIME ZONE NOT NULL,
    tstz_col TIMESTAMPTZ(6) NOT NULL,
    bytea_col BYTEA NULL,
    uuid_col UUID NULL,
    jsonb_col JSONB NULL,
    status_enum public.order_status_enum NULL,
    amount_comp public.money_amount NULL,
    large_txt TEXT NULL
);

TRUNCATE TABLE public.type_matrix;

INSERT INTO public.type_matrix (
    id, i64_col, num_col, txt_col, ts_col, tstz_col, bytea_col, uuid_col, jsonb_col, status_enum, amount_comp, large_txt
) VALUES
(
    1,
    -9223372036854775808,
    12345678901234567890.000100,
    'TableRay 中文测试 🚀',
    '2026-12-26 12:34:56.654321',
    '2026-12-26 04:34:56.123456+00',
    E'\\xFF00FE80010203',
    '019402e5-8c4a-7a3b-9f12-1234567890ab',
    '{"env":"test","note":"中文多行\nJSON","amount":"99.500000"}'::jsonb,
    'paid',
    ROW('USD', 1234.560000)::public.money_amount,
    repeat('B', 6000)
),
(
    2,
    42,
    0.000000,
    '',
    '2000-01-01 00:00:00.000000',
    '2000-01-01 00:00:00.000000+00',
    NULL,
    NULL,
    NULL,
    'pending',
    NULL,
    NULL
),
(
    3,
    9007199254740993,
    -99999999999999999999.999999,
    NULL,
    '2037-12-31 23:59:59.999999',
    '2037-12-31 23:59:59.999999+00',
    E'\\x',
    '00000000-0000-0000-0000-000000000000',
    '[]'::jsonb,
    NULL,
    NULL,
    'short'
);

CREATE TABLE IF NOT EXISTS public.empty_table (
    id BIGINT PRIMARY KEY,
    label VARCHAR(64) NOT NULL,
    created_at TIMESTAMPTZ(6) NULL
);

CREATE TABLE IF NOT EXISTS public.orders (
    id BIGINT PRIMARY KEY,
    origin_schema TEXT NOT NULL DEFAULT 'public'
);

CREATE TABLE IF NOT EXISTS audit.orders (
    id BIGINT PRIMARY KEY,
    origin_schema TEXT NOT NULL DEFAULT 'audit'
);

TRUNCATE TABLE public.orders, audit.orders;
INSERT INTO public.orders (id, origin_schema) VALUES (1001, 'public');
INSERT INTO audit.orders (id, origin_schema) VALUES (1001, 'audit');

CREATE TABLE IF NOT EXISTS public.scratch_runs (
    run_tag TEXT PRIMARY KEY,
    payload TEXT NOT NULL
);

-- Dedicated synthetic RW & RO test accounts (SCRAM-SHA-256)
DO $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'tableray_rw') THEN
        CREATE ROLE tableray_rw LOGIN PASSWORD 'tableray_m0_rw_pass';
    END IF;
    IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'tableray_ro') THEN
        CREATE ROLE tableray_ro LOGIN PASSWORD 'tableray_m0_ro_pass';
    END IF;
END
$$;

GRANT USAGE, CREATE ON SCHEMA public, audit TO tableray_rw;
GRANT ALL PRIVILEGES ON ALL TABLES IN SCHEMA public, audit TO tableray_rw;
GRANT USAGE ON TYPE public.order_status_enum, public.money_amount TO tableray_rw;

GRANT USAGE ON SCHEMA public, audit TO tableray_ro;
GRANT SELECT ON ALL TABLES IN SCHEMA public, audit TO tableray_ro;
GRANT USAGE ON TYPE public.order_status_enum, public.money_amount TO tableray_ro;
