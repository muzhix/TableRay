-- Synthetic M1 MySQL 8.4.4 dual-environment & wide-table fixtures (zero real data)
SET NAMES utf8mb4;

CREATE DATABASE IF NOT EXISTS sales_dev
  CHARACTER SET utf8mb4
  COLLATE utf8mb4_0900_ai_ci;

CREATE DATABASE IF NOT EXISTS sales_test
  CHARACTER SET utf8mb4
  COLLATE utf8mb4_0900_ai_ci;

CREATE DATABASE IF NOT EXISTS tableray_m1
  CHARACTER SET utf8mb4
  COLLATE utf8mb4_0900_ai_ci;

-- Dev environment orders table
CREATE TABLE IF NOT EXISTS sales_dev.orders (
    id BIGINT UNSIGNED PRIMARY KEY,
    order_no VARCHAR(64) NOT NULL,
    amount DECIMAL(20, 6) NOT NULL,
    status VARCHAR(32) NOT NULL,
    customer_note VARCHAR(255) NULL,
    payload_json MEDIUMTEXT NULL,
    created_at DATETIME(6) NOT NULL
) ENGINE=InnoDB;

DELETE FROM sales_dev.orders;
INSERT INTO sales_dev.orders (id, order_no, amount, status, customer_note, payload_json, created_at) VALUES
(
    9007199254740993,
    'DEV-2026-0001',
    1288.500000,
    'pending',
    '开发环境样本 · 中文备注',
    CONCAT('{"env":"dev","order_no":"DEV-2026-0001","items":[', REPEAT('{"sku":"DEV-SKU","name":"中文商品","price":"12.50"},', 120), '{"sku":"END","price":"0.00"}]}'),
    '2026-12-26 09:00:00.123456'
),
(
    18446744073709551615,
    'DEV-2026-0002',
    0.000000,
    'paid',
    '',
    NULL,
    '2026-12-26 09:05:00.000000'
),
(
    1003,
    'DEV-2026-0003',
    999999999999.999999,
    'cancelled',
    NULL,
    '{"env":"dev","short":true}',
    '2026-12-26 09:10:00.654321'
);

-- Test environment identically-named orders table (disambiguation target)
CREATE TABLE IF NOT EXISTS sales_test.orders (
    id BIGINT UNSIGNED PRIMARY KEY,
    order_no VARCHAR(64) NOT NULL,
    amount DECIMAL(20, 6) NOT NULL,
    status VARCHAR(32) NOT NULL,
    customer_note VARCHAR(255) NULL,
    payload_json MEDIUMTEXT NULL,
    created_at DATETIME(6) NOT NULL
) ENGINE=InnoDB;

DELETE FROM sales_test.orders;
INSERT INTO sales_test.orders (id, order_no, amount, status, customer_note, payload_json, created_at) VALUES
(
    9007199254740993,
    'TEST-2026-0001',
    4520.000100,
    'paid',
    '测试环境同名订单 · 禁止误选',
    CONCAT('{"env":"test","order_no":"TEST-2026-0001","note":"测试库多行中文JSON","blob":"', REPEAT('T', 6000), '"}'),
    '2026-12-26 10:00:00.123456'
),
(
    18446744073709551615,
    'TEST-2026-0002',
    1234567890.000100,
    'pending',
    '',
    CONCAT('{"env":"test","kind":"large_json_128k","pad":"', REPEAT('J', 131072), '"}'),
    '2026-12-26 10:15:00.000000'
),
(
    1003,
    'TEST-2026-0003',
    0.000000,
    'cancelled',
    NULL,
    NULL,
    '2026-12-26 10:20:00.999999'
);

-- Restricted table (explicitly inaccessible to tableray_ro for Permission vs Empty differentiation)
CREATE TABLE IF NOT EXISTS tableray_m1.restricted_secrets (
    id BIGINT PRIMARY KEY,
    secret_label VARCHAR(64) NOT NULL
) ENGINE=InnoDB;

DELETE FROM tableray_m1.restricted_secrets;
INSERT INTO tableray_m1.restricted_secrets (id, secret_label) VALUES (1, 'synthetic-restricted-row');

-- Empty table in M1 schema
CREATE TABLE IF NOT EXISTS tableray_m1.empty_orders (
    id BIGINT PRIMARY KEY,
    order_no VARCHAR(64) NOT NULL,
    amount DECIMAL(20, 6) NULL
) ENGINE=InnoDB;

-- Scratch table for run_tag cleanup verification
CREATE TABLE IF NOT EXISTS tableray_m1.d02_scratch (
    run_tag VARCHAR(64) PRIMARY KEY,
    note VARCHAR(128) NOT NULL
) ENGINE=InnoDB;

-- 200-column wide table built dynamically via stored procedure
DELIMITER $$
DROP PROCEDURE IF EXISTS tableray_m1.init_wide_200_cols$$
CREATE PROCEDURE tableray_m1.init_wide_200_cols()
BEGIN
    DECLARE i INT DEFAULT 1;
    DECLARE ddl LONGTEXT DEFAULT 'CREATE TABLE IF NOT EXISTS tableray_m1.wide_200_cols (id BIGINT PRIMARY KEY';
    WHILE i <= 199 DO
        IF i IN (5, 50, 150) THEN
            SET ddl = CONCAT(ddl, ', col_', LPAD(i, 3, '0'), ' MEDIUMTEXT NULL');
        ELSEIF i MOD 2 = 0 THEN
            SET ddl = CONCAT(ddl, ', col_', LPAD(i, 3, '0'), ' INT NULL');
        ELSE
            SET ddl = CONCAT(ddl, ', col_', LPAD(i, 3, '0'), ' TEXT NULL');
        END IF;
        SET i = i + 1;
    END WHILE;
    SET ddl = CONCAT(ddl, ') ENGINE=InnoDB ROW_FORMAT=DYNAMIC');
    SET @stmt_sql = ddl;
    PREPARE stmt FROM @stmt_sql;
    EXECUTE stmt;
    DEALLOCATE PREPARE stmt;
END$$
DELIMITER ;

CALL tableray_m1.init_wide_200_cols();
DELETE FROM tableray_m1.wide_200_cols;
INSERT INTO tableray_m1.wide_200_cols (id, col_001, col_005, col_050, col_150, col_199) VALUES
(1, 'wide-row-1', REPEAT('X', 8192), '{"wide_col":50}', REPEAT('Y', 16384), 'tail-1'),
(2, 'wide-row-2', '', NULL, 'short', 'tail-2');

-- Grants: tableray_rw gets full privileges; tableray_ro gets SELECT EXCEPT restricted_secrets
GRANT ALL PRIVILEGES ON sales_dev.* TO 'tableray_rw'@'%';
GRANT ALL PRIVILEGES ON sales_test.* TO 'tableray_rw'@'%';
GRANT ALL PRIVILEGES ON tableray_m1.* TO 'tableray_rw'@'%';

GRANT SELECT ON sales_dev.* TO 'tableray_ro'@'%';
GRANT SELECT ON sales_test.* TO 'tableray_ro'@'%';
GRANT SELECT ON tableray_m1.empty_orders TO 'tableray_ro'@'%';
GRANT SELECT ON tableray_m1.wide_200_cols TO 'tableray_ro'@'%';

FLUSH PRIVILEGES;
