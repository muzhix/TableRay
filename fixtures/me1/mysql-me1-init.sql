-- TableRay ME1 Multi-Version Synthetic Test Fixture (MySQL 5.7.44 / 8.0 / 8.4 / 9.1 & MariaDB 11.4)
-- Strictly avoids 8.0-only collations (`utf8mb4_0900_ai_ci`) and expression defaults.

CREATE DATABASE IF NOT EXISTS `tableray_me1`
  CHARACTER SET utf8mb4
  COLLATE utf8mb4_unicode_ci;

USE `tableray_me1`;

DROP TABLE IF EXISTS `orders`;

CREATE TABLE `orders` (
  `id` BIGINT UNSIGNED NOT NULL AUTO_INCREMENT,
  `order_no` VARCHAR(64) NOT NULL,
  `amount` DECIMAL(12, 2) NOT NULL,
  `status` VARCHAR(32) NOT NULL DEFAULT 'pending',
  `note` VARCHAR(255) NULL,
  `total_cents` BIGINT GENERATED ALWAYS AS (CAST(`amount` * 100 AS SIGNED)) STORED,
  PRIMARY KEY (`id`),
  UNIQUE KEY `uk_orders_order_no` (`order_no`),
  KEY `idx_orders_status` (`status`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci COMMENT='ME1 synthetic orders';

INSERT INTO `orders` (`id`, `order_no`, `amount`, `status`, `note`) VALUES
  (1001, 'ME1-ORD-001', 128.50, 'pending', 'initial seed row 1'),
  (1002, 'ME1-ORD-002', 256.75, 'paid', NULL),
  (1003, 'ME1-ORD-003', 0.00, 'draft', '');
