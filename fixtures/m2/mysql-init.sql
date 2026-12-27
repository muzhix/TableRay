-- Synthetic M2 MySQL 8.4.4 fixtures for T01 (lazy metadata, stable-key browse, no-PK, empty, restricted)
-- and T03 (zero-row, multi-resultset stored procedures, partial failure preservation).
SET NAMES utf8mb4;

CREATE DATABASE IF NOT EXISTS tableray_m2
  CHARACTER SET utf8mb4
  COLLATE utf8mb4_0900_ai_ci;

-- Paginated orders table with 35 deterministic rows for multi-page keyset/offset testing
CREATE TABLE IF NOT EXISTS tableray_m2.paged_orders (
    id BIGINT UNSIGNED PRIMARY KEY,
    order_no VARCHAR(64) NOT NULL,
    amount DECIMAL(20, 6) NOT NULL,
    status VARCHAR(32) NOT NULL,
    customer_note VARCHAR(255) NULL,
    payload_json MEDIUMTEXT NULL,
    created_at DATETIME(6) NOT NULL
) ENGINE=InnoDB;

DELETE FROM tableray_m2.paged_orders;
INSERT INTO tableray_m2.paged_orders (id, order_no, amount, status, customer_note, payload_json, created_at)
WITH RECURSIVE seq(n) AS (
    SELECT 1
    UNION ALL
    SELECT n + 1 FROM seq WHERE n < 35
)
SELECT
    CASE WHEN n = 35 THEN 18446744073709551615 ELSE 10000 + n END,
    CONCAT('M2-MY-', LPAD(n, 4, '0')),
    CAST(CONCAT(n * 10, '.000100') AS DECIMAL(20, 6)),
    CASE WHEN n MOD 3 = 0 THEN 'cancelled' WHEN n MOD 2 = 0 THEN 'paid' ELSE 'pending' END,
    CASE WHEN n = 1 THEN '' WHEN n = 2 THEN NULL ELSE CONCAT('订单备注 #', n) END,
    CASE WHEN n = 1 THEN CONCAT('{"line1":"中文多行JSON",\n"row":1,\n"pad":"', REPEAT('M', 9000), '"}')
         WHEN n = 2 THEN NULL
         ELSE CONCAT('{"row":', n, '}') END,
    TIMESTAMPADD(MICROSECOND, n * 123, '2026-12-27 08:00:00.000000')
FROM seq;

-- Table intentionally lacking a PRIMARY KEY (tests UnstableNoPrimaryKey warning)
CREATE TABLE IF NOT EXISTS tableray_m2.audit_logs_no_pk (
    event_code VARCHAR(32) NOT NULL,
    detail VARCHAR(128) NULL,
    logged_at DATETIME(6) NOT NULL
) ENGINE=InnoDB;

DELETE FROM tableray_m2.audit_logs_no_pk;
INSERT INTO tableray_m2.audit_logs_no_pk (event_code, detail, logged_at) VALUES
('LOGIN', 'synthetic-no-pk-1', '2026-12-27 08:01:00.000000'),
('QUERY', 'synthetic-no-pk-2', '2026-12-27 08:02:00.000000'),
('LOGOUT', NULL, '2026-12-27 08:03:00.000000');

-- Empty table (0 rows, full column headers)
CREATE TABLE IF NOT EXISTS tableray_m2.empty_invoices (
    invoice_id BIGINT PRIMARY KEY,
    invoice_no VARCHAR(64) NOT NULL,
    total_amount DECIMAL(18, 4) NOT NULL
) ENGINE=InnoDB;
DELETE FROM tableray_m2.empty_invoices;

-- Restricted table inaccessible to tableray_ro
CREATE TABLE IF NOT EXISTS tableray_m2.restricted_payroll (
    employee_id BIGINT PRIMARY KEY,
    band VARCHAR(16) NOT NULL
) ENGINE=InnoDB;
DELETE FROM tableray_m2.restricted_payroll;
INSERT INTO tableray_m2.restricted_payroll (employee_id, band) VALUES (1, 'L9');

-- Multi-resultset stored procedures for T03 acceptance
DELIMITER $$
DROP PROCEDURE IF EXISTS tableray_m2.sp_multi_ok$$
CREATE PROCEDURE tableray_m2.sp_multi_ok()
BEGIN
    SELECT id, order_no, amount FROM tableray_m2.paged_orders ORDER BY id ASC LIMIT 3;
    SELECT invoice_id, invoice_no, total_amount FROM tableray_m2.empty_invoices;
END$$

DROP PROCEDURE IF EXISTS tableray_m2.sp_multi_partial_fail$$
CREATE PROCEDURE tableray_m2.sp_multi_partial_fail()
BEGIN
    SELECT id, order_no FROM tableray_m2.paged_orders ORDER BY id ASC LIMIT 2;
    SIGNAL SQLSTATE '45000' SET MESSAGE_TEXT = 'M2 simulated second resultset failure';
END$$
DELIMITER ;

GRANT ALL PRIVILEGES ON tableray_m2.* TO 'tableray_rw'@'%';
GRANT SELECT ON tableray_m2.paged_orders TO 'tableray_ro'@'%';
GRANT SELECT ON tableray_m2.audit_logs_no_pk TO 'tableray_ro'@'%';
GRANT SELECT ON tableray_m2.empty_invoices TO 'tableray_ro'@'%';
GRANT EXECUTE ON PROCEDURE tableray_m2.sp_multi_ok TO 'tableray_ro'@'%';
GRANT EXECUTE ON PROCEDURE tableray_m2.sp_multi_partial_fail TO 'tableray_ro'@'%';
FLUSH PRIVILEGES;
