-- Synthetic M5 / T05 MySQL 8.4.4 dual-environment schema-compare fixtures (zero real data).
-- Apply AFTER `./scripts/dev-dbs.sh up`. Safe to re-run: databases are dropped and recreated.

DROP DATABASE IF EXISTS t05_dev;
DROP DATABASE IF EXISTS t05_test;

CREATE DATABASE t05_dev
  CHARACTER SET utf8mb4
  COLLATE utf8mb4_0900_ai_ci;

CREATE DATABASE t05_test
  CHARACTER SET utf8mb4
  COLLATE utf8mb4_0900_ai_ci;

-- Desired (dev): remark + buyer_phone; AUTO_INCREMENT=1001; table comment v2; FK + view uncovered.
CREATE TABLE t05_dev.customers (
    customer_no VARCHAR(64) NOT NULL,
    PRIMARY KEY (customer_no)
) ENGINE=InnoDB;

CREATE TABLE t05_dev.orders (
    id BIGINT NOT NULL AUTO_INCREMENT,
    order_no VARCHAR(64) NOT NULL,
    buyer_phone VARCHAR(32) NULL,
    remark VARCHAR(255) NULL COMMENT 'Customer remark',
    PRIMARY KEY (id),
    KEY idx_orders_phone (buyer_phone),
    CONSTRAINT fk_orders_customer FOREIGN KEY (order_no) REFERENCES t05_dev.customers (customer_no)
) ENGINE=InnoDB AUTO_INCREMENT=1001 COMMENT='Orders table v2';

CREATE VIEW t05_dev.v_active_orders AS
SELECT id, order_no FROM t05_dev.orders;

CREATE TABLE t05_dev.audit_logs (
    id BIGINT NOT NULL AUTO_INCREMENT,
    message VARCHAR(200) NOT NULL,
    PRIMARY KEY (id)
) ENGINE=InnoDB;

INSERT INTO t05_dev.customers (customer_no) VALUES ('ORD-DEV-001');
INSERT INTO t05_dev.orders (order_no, buyer_phone, remark)
VALUES ('ORD-DEV-001', '13800000001', '开发库合成备注');

-- Target (test): customer_phone + legacy_code BIGINT; AUTO_INCREMENT=88888; table comment v1.
CREATE TABLE t05_test.customers (
    customer_no VARCHAR(64) NOT NULL,
    PRIMARY KEY (customer_no)
) ENGINE=InnoDB;

CREATE TABLE t05_test.orders (
    id BIGINT NOT NULL AUTO_INCREMENT,
    order_no VARCHAR(64) NOT NULL,
    customer_phone VARCHAR(32) NULL,
    legacy_code BIGINT NULL,
    PRIMARY KEY (id),
    KEY idx_orders_phone (customer_phone)
) ENGINE=InnoDB AUTO_INCREMENT=88888 COMMENT='Orders table v1';

INSERT INTO t05_test.customers (customer_no) VALUES ('ORD-TEST-001');
INSERT INTO t05_test.orders (order_no, customer_phone, legacy_code)
VALUES ('ORD-TEST-001', '13900000001', 42);

GRANT ALL PRIVILEGES ON t05_dev.* TO 'tableray_rw'@'%';
GRANT ALL PRIVILEGES ON t05_test.* TO 'tableray_rw'@'%';
GRANT SELECT ON t05_dev.* TO 'tableray_ro'@'%';
GRANT SELECT ON t05_test.* TO 'tableray_ro'@'%';
FLUSH PRIVILEGES;
