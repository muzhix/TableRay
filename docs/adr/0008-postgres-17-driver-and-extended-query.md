---
status: accepted
---

# S3b：PostgreSQL 17.2 驱动选型（`tokio-postgres 0.7.x` + `tokio-postgres-rustls 0.13.x`）、Extended Query 未知 OID 解码与事务中止态验证

## Context

在 M0 技术尖刺 `S3b` 中，针对锁定容器镜像 `postgres:17.2` 与锁定工具链 `rustc 1.85.0`（Edition 2024），实测了 `tokio-postgres 0.7.x` + `tokio-postgres-rustls 0.13.x` 直接复用 `tableray-transport`（`rustls 0.23` + `ring`）对以下五类核心契约的真实行为：
1. `SCRAM-SHA-256` 认证、错误归一化（错密 → `Auth`、只读账号越权写入 → `Permission`）与四档 `tls_policy` 零静默降级；
2. Extended Query（`prepare` + `query_raw` `RowStream`）流式读取、二进制 `NUMERIC`/`TIMESTAMP`/`TIMESTAMPTZ`/`BYTEA`/`UUID`/`JSONB` 零损解码、自定义枚举与复合类型（未知 OID）原始字节保真、空表列头保留及多 Schema（`public` vs `audit`）同名表隔离；
3. 协议级 `CancelToken::cancel_query`（经同等 TLS 通道，20 轮并发取消且并行会话 B 零受扰）+ 独立 `Control` 会话 `pg_cancel_backend(pid)` 回退路径；
4. 显式事务报错后精确进入 `TransactionState::InTransactionAborted`（`SQLSTATE 25P02`）及 `ROLLBACK` 恢复至 `AutoCommit`；
5. `SafetyProfile::ReadOnlyGuard` 下发 `SET SESSION CHARACTERISTICS AS TRANSACTION READ ONLY` 并被服务端以 `SQLSTATE 25006` 拒绝写入。

## Decision

1. **采纳 `tokio-postgres 0.7.19` + `tokio-postgres-rustls 0.13.0`**：
   - `tokio-postgres 0.7.19` 直接消费 `tableray-transport::build_tls_client_plan` 生成的 `rustls::ClientConfig`（经 `MakeRustlsConnect::new`），四档 `tls_policy` 正反例与 MySQL 8.4 完全同构且零静默降级；
   - `0.7.19` 包含对 `RUSTSEC-2026-0178`（畸形 `DataRow` 越界 panic）的安全修复，同时原生兼容 `rustc 1.85.0`。
2. **以通用 `RawPgCell`（`FromSql::accepts(_) == true`）统一承接 Extended Query 二进制解码与未知 OID**：
   - 所有标准单语句查询默认走 Extended Query（`prepare` + `query_raw`），通过 `RawPgCell` 零崩溃获取每一列的原始 wire bytes；
   - 对 `NUMERIC` 直接按 PostgreSQL 二进制 `base-10000` 线格式解码为精确字符串并保留 `dscale` 尾零（不经过 `f64`），对 `TIMESTAMP`/`TIMESTAMPTZ` 按 2000-01-01 微秒纪元精确还原，对自定义枚举/复合类型/未知 OID 统一落入 `TypedValue::Unknown { raw_bytes, dialect_type }`。
3. **取消通道以 `CancelToken` 为首选、`pg_cancel_backend(pid)` 为受控回退**：
   - 协议级 `CancelToken` 携带 `(backend_pid, secret_key)` 并复用与主会话一致的 `TlsClientPlan`，可天然避免代理重用 PID 风险；独立 `Control` 会话 `pg_cancel_backend` 作为可验证备选路径同步跑通。
4. **工具链追踪项（`RUSTSEC-2026-0385`）**：
   - `tokio-postgres 0.7.19` → `postgres-protocol 0.6.13` → `digest 0.11` 引入 `ctutils 0.4.2`（`ctutils >= 0.4.4` 修复该常时分支侧信道通告但要求 `rustc 1.87+`）。在 `rustc 1.85.0` 锁定期间于 `engine/deny.toml` 显式登记带原因豁免；待下一次工具链升级至 `rustc 1.88+` 时同步升级 `ctutils`（及 `mysql_async 0.37+`）并移除该豁免。

## Measured Evidence (`./scripts/test-dbs.sh --pg`)

- 运行环境：`Linux x86_64`，`rustc 1.85.0`，Docker `postgres:17.2`（端口 `127.0.0.1:15432`，开启 `ssl=on` 与 `scram-sha-256`，使用自签名 CA + 仅含 `DNS:localhost` SAN 的服务端证书）。
- 实测结果（耗时 `2.66s～2.95s`，5/5 全部通过）：
  - `1/5` 认证、RO 账号与四档 `tls_policy`：
    - `SCRAM-SHA-256` 错密映射 `ErrorCategory::Auth`，`tableray_ro` 写被拒映射 `ErrorCategory::Permission`；
    - `VerifyFull(localhost)` → PASS（`TLS_AES_256_GCM_SHA384`）
    - `VerifyFull(127.0.0.1)` → BLOCKED（主机名不匹配零降级）
    - `VerifyCa(127.0.0.1)` → PASS（`TLS_AES_256_GCM_SHA384`）
    - `VerifyCa(untrusted CA)` → BLOCKED（证书链无效零降级）
    - `RequiredNoVerify(127.0.0.1)` → PASS（`TLS_AES_256_GCM_SHA384`）
    - `Disabled(127.0.0.1)` → PASS（确认 `pg_stat_ssl.ssl = false`）
  - `2/5` Extended Query 与未知 OID：`i64::MIN`、`12345678901234567890.000100`、`-99999999999999999999.999999`、`TableRay 中文测试 🚀`、`TIMESTAMP(6)`、`TIMESTAMPTZ(6)`、`BYTEA (0xFF00FE80010203)`、`UUID`、`JSONB`、自定义枚举 `order_status_enum` → `Unknown`、自定义复合类型 `money_amount` → `Unknown`、`6000 B Unloaded`、`EmptyString` vs `Null`、空表 3 列 0 行、`public.orders` vs `audit.orders` 全部精确通过。
  - `3/5` 取消测试：`CancelToken` 20/20 轮中断 `pg_sleep(10)` 返回 `57014` 且会话 A 立即可复用、并行会话 B 20/20 轮零受扰；`pg_cancel_backend(pid)` 回退同步通过。
  - `4/5` `InTransactionAborted`：`BEGIN` → `SELECT 1/0` 切入 `InTransactionAborted` → 后续 `SELECT 1` 报 `25P02` → `ROLLBACK` 恢复 `AutoCommit` 并正常查询。
  - `5/5` `ReadOnlyGuard`：`tableray_rw` 开启护栏后 `INSERT` 被服务端以 `SQLSTATE 25006` 拒绝。

## Consequences

- `tableray-postgres` 可正式进入 M1 真实只读流式读取与取消状态机实现；
- 双引擎（MySQL 8.4.4 + PostgreSQL 17.2）均已通过无界面真实容器全矩阵验证，证明核心引擎完全独立于 macOS / AppKit / Keychain。
