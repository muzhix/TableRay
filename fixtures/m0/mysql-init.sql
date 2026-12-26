-- Synthetic M0 MySQL 8.4.4 verification fixtures (zero real data)
SET NAMES utf8mb4;

CREATE DATABASE IF NOT EXISTS tableray_m0
  CHARACTER SET utf8mb4
  COLLATE utf8mb4_0900_ai_ci;

USE tableray_m0;

CREATE TABLE IF NOT EXISTS type_matrix (
    id BIGINT PRIMARY KEY,
    u64_col BIGINT UNSIGNED NOT NULL,
    i64_col BIGINT NOT NULL,
    dec_col DECIMAL(30, 6) NOT NULL,
    txt_col VARCHAR(255) NULL,
    dt_col DATETIME(6) NOT NULL,
    ts_col TIMESTAMP(6) NOT NULL,
    json_col JSON NULL,
    blob_col LONGBLOB NULL,
    large_txt MEDIUMTEXT NULL
) ENGINE=InnoDB;

DELETE FROM type_matrix;

INSERT INTO type_matrix (
    id, u64_col, i64_col, dec_col, txt_col, dt_col, ts_col, json_col, blob_col, large_txt
) VALUES
(
    1,
    18446744073709551615,
    -9223372036854775808,
    12345678901234567890.000100,
    'TableRay 中文测试 🚀',
    '2026-12-26 12:34:56.654321',
    '2026-12-26 04:34:56.123456',
    '{"env":"test","note":"中文多行\\nJSON","amount":"99.500000"}',
    X'FF00FE80010203',
    REPEAT('A', 6000)
),
(
    2,
    0,
    42,
    0.000000,
    '',
    '2000-01-01 00:00:00.000000',
    '2000-01-01 00:00:00.000000',
    NULL,
    NULL,
    NULL
),
(
    3,
    9007199254740993,
    9007199254740993,
    -99999999999999999999.999999,
    NULL,
    '2037-12-31 23:59:59.999999',
    '2037-12-31 23:59:59.999999',
    '[]',
    X'',
    'short'
);

CREATE TABLE IF NOT EXISTS empty_table (
    id BIGINT PRIMARY KEY,
    label VARCHAR(64) NOT NULL,
    created_at DATETIME(6) NULL
) ENGINE=InnoDB;

CREATE TABLE IF NOT EXISTS scratch_runs (
    run_tag VARCHAR(64) PRIMARY KEY,
    payload VARCHAR(255) NOT NULL
) ENGINE=InnoDB;

DELIMITER $$
DROP PROCEDURE IF EXISTS sp_multi_result_ok$$
CREATE PROCEDURE sp_multi_result_ok()
BEGIN
    SELECT id, txt_col FROM type_matrix WHERE id IN (1, 2) ORDER BY id ASC;
    SELECT COUNT(*) AS total_rows FROM type_matrix;
END$$

DROP PROCEDURE IF EXISTS sp_multi_result_partial_err$$
CREATE PROCEDURE sp_multi_result_partial_err()
BEGIN
    SELECT id, u64_col FROM type_matrix WHERE id = 1;
    SIGNAL SQLSTATE '45000' SET MESSAGE_TEXT = 'simulated second resultset failure';
END$$
DELIMITER ;

-- Dedicated synthetic RW & RO test accounts (caching_sha2_password)
CREATE USER IF NOT EXISTS 'tableray_rw'@'%' IDENTIFIED WITH caching_sha2_password BY 'tableray_m0_rw_pass';
GRANT ALL PRIVILEGES ON tableray_m0.* TO 'tableray_rw'@'%';
GRANT PROCESS ON *.* TO 'tableray_rw'@'%';

CREATE USER IF NOT EXISTS 'tableray_ro'@'%' IDENTIFIED WITH caching_sha2_password BY 'tableray_m0_ro_pass';
GRANT SELECT ON tableray_m0.* TO 'tableray_ro'@'%';

FLUSH PRIVILEGES;
