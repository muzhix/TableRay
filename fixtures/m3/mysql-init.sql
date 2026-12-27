-- TableRay M3 Synthetic Fixtures for MySQL 8.4.4 (D07 / T02 / T06)
-- Strictly synthetic data; never references real databases or credentials.

CREATE DATABASE IF NOT EXISTS tableray_m3 CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_ai_ci;
USE tableray_m3;

CREATE TABLE IF NOT EXISTS orders_m3 (
    id BIGINT UNSIGNED NOT NULL PRIMARY KEY,
    status VARCHAR(32) NOT NULL DEFAULT 'pending',
    amount DECIMAL(18, 6) NOT NULL DEFAULT 0.000000,
    remark VARCHAR(255) NULL,
    total_cents_gen BIGINT GENERATED ALWAYS AS (CAST(amount * 100 AS SIGNED)) STORED,
    payload_json LONGTEXT NULL,
    raw_bin VARBINARY(64) NULL,
    created_at DATETIME(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6)
) ENGINE=InnoDB;

CREATE TABLE IF NOT EXISTS orders_myisam (
    id BIGINT NOT NULL PRIMARY KEY,
    note VARCHAR(64) NULL
) ENGINE=MyISAM;

CREATE TABLE IF NOT EXISTS logs_no_pk (
    event_time DATETIME(6) NOT NULL,
    message VARCHAR(128) NOT NULL
) ENGINE=InnoDB;

GRANT ALL PRIVILEGES ON tableray_m3.* TO 'tableray_rw'@'%';
GRANT SELECT ON tableray_m3.* TO 'tableray_ro'@'%';
FLUSH PRIVILEGES;
