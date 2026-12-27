-- TableRay M3 Synthetic Fixtures for PostgreSQL 17.2 (D07 / T02 / T06)
-- Strictly synthetic data; never references real databases or credentials.

CREATE SCHEMA IF NOT EXISTS tableray_m3;

CREATE TABLE IF NOT EXISTS tableray_m3.orders_m3 (
    id BIGINT NOT NULL PRIMARY KEY,
    status TEXT NOT NULL DEFAULT 'pending',
    amount NUMERIC(18, 6) NOT NULL DEFAULT 0.000000,
    remark TEXT NULL,
    total_cents_gen BIGINT GENERATED ALWAYS AS ((amount * 100)::bigint) STORED,
    payload_json JSONB NULL,
    raw_bytea BYTEA NULL,
    created_at TIMESTAMPTZ(6) NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS tableray_m3.orders_partitioned (
    id BIGINT NOT NULL,
    note TEXT NULL,
    PRIMARY KEY (id)
) PARTITION BY RANGE (id);

CREATE TABLE IF NOT EXISTS tableray_m3.orders_partitioned_p1
    PARTITION OF tableray_m3.orders_partitioned
    FOR VALUES FROM (0) TO (100000);

CREATE TABLE IF NOT EXISTS tableray_m3.logs_no_pk (
    event_time TIMESTAMPTZ(6) NOT NULL,
    message TEXT NOT NULL
);

GRANT USAGE ON SCHEMA tableray_m3 TO tableray_rw, tableray_ro;
GRANT ALL PRIVILEGES ON ALL TABLES IN SCHEMA tableray_m3 TO tableray_rw;
GRANT SELECT ON ALL TABLES IN SCHEMA tableray_m3 TO tableray_ro;
