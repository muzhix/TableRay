---
status: accepted
---

# S3a：MySQL 8.4.4 驱动选型（`mysql_async 0.36.x`）、四档 `rustls` 校验与流式多结果集验证

## Context

在 M0 技术尖刺 `S3a` 中，针对锁定容器镜像 `mysql:8.4.4` 与锁定工具链 `rustc 1.85.0`（Edition 2024），实测了 `mysql_async` + `tableray-transport`（`rustls 0.23` + `ring`）对以下五类核心契约的真实行为：
1. `caching_sha2_password` 认证与错误归一化（错密 → `Auth`、只读账号越权写入 → `Permission`）；
2. 四档 `tls_policy`（`VerifyFull` / `VerifyCa` / `RequiredNoVerify` / `Disabled`）正反例零静默降级；
3. `TypedValue` 原始精度保真（`BIGINT UNSIGNED` 最大值、`BIGINT` 最小值、`DECIMAL(30,6)` 尾零、中文/Emoji UTF-8、`DATETIME(6)`、`LONGBLOB` 非法 UTF-8 字节、`> 4 KiB` 切为 `Unloaded`、`EmptyString` vs `Null`）、空表列头保留、多结果集与部分失败保留前序结果集；
4. 独立 `Control` 会话 `KILL QUERY <CONNECTION_ID()>` 20 轮并发取消与并行会话 B 零受扰；
5. `SafetyProfile::ReadOnlyGuard` 下发 `SET SESSION transaction_read_only = ON` 并拦截服务端写操作（MySQL 1792）。

## Decision

1. **锁定 `mysql_async 0.36.x`（`minimal-rust` + `rustls-tls` + `ring` + `tls12`）与 Cargo `resolver = "3"`**：
   - 实测 `mysql_async 0.37.1` 依赖的 `mysql_common 0.37.3` 使用了 Rust 1.88 `let` 链与 `is_multiple_of` 且未声明 MSRV，无法在锁定 `rustc 1.85.0` 下编译；
   - `mysql_async 0.36.2` 兼容 `rustc 1.85.0`、支持 `with_disable_built_in_roots(true)`、与 `tableray-transport` 共用单一 `rustls 0.23` + `ring`，且 `cargo-deny`（`advisories` / `bans` / `licenses` / `sources`）全绿。
2. **在 `tableray-transport` 内以 StartTLS 加密预检闭环 `VerifyCa` 上游缺陷**：
   - `S3a` 实测发现 `mysql_async 0.36.2` 内部 `DangerousVerifier` 在 `skip_domain_validation == true` 时通过 `e.to_string().contains("NotValidForName")` 判断主机名不匹配，该字符串在 `rustls 0.23` 中已变为 `"certificate not valid for name"`，导致其原生 `VerifyCa` 永远拒绝 IP/别名连接。
   - 我们在 `tableray-transport::verify_mysql_starttls_and_extract_san` 中使用 TableRay 共用的 `rustls` `VerifyCaOnlyVerifier` 执行真实 MySQL StartTLS 握手，严格校验证书链与签名（不可信 CA 立即阻断），校验通过后提取已验证叶证书 SAN 传入 `SslOpts::with_danger_tls_hostname_override` 且正式会话仍保持 `accept_invalid_certs = false`，达成零 TOCTOU、零静默降级。
3. **多结果集必须逐行流式拉取（`query_result.stream()`）+ 尾包 `drop_result()` 检查**：
   - `S3a` 实测发现若调用 `query_result.collect::<Row>()`，在最后一个结果行之后 `mysql_async` 内部会调用 `next_set()` 触发第 2 个结果集的 `ERR` 包，从而把第 1 个已完成结果集一并丢弃；改为 `query_result.stream::<Row>()` 逐行入队并在循环末尾调用 `drop_result()` 捕获尾包错误，可精确满足 `blueprint.md §5.2` 部分失败保留前 `k-1` 个结果集的要求。

## Measured Evidence (`./scripts/test-dbs.sh --mysql`)

- 运行环境：`Linux x86_64`，`rustc 1.85.0`，Docker `mysql:8.4.4`（端口 `127.0.0.1:13306`，启用自签名 CA + 仅含 `DNS:localhost` SAN 的服务端证书）。
- 实测结果（耗时 `1.09s`，5/5 全部通过）：
  - `1/5` 认证与错误归一化：`caching_sha2_password` 错密映射为 `ErrorCategory::Auth`，`tableray_ro` 写入被拒并映射为 `ErrorCategory::Permission`。
  - `2/5` 四档 `tls_policy`：
    - `VerifyFull(localhost)` → PASS（`TLS_AES_256_GCM_SHA384`）
    - `VerifyFull(127.0.0.1)` → BLOCKED（主机名不匹配零降级）
    - `VerifyCa(127.0.0.1)` → PASS（`TLS_AES_256_GCM_SHA384`）
    - `VerifyCa(untrusted CA)` → BLOCKED（证书链无效零降级）
    - `RequiredNoVerify(127.0.0.1)` → PASS（`TLS_AES_256_GCM_SHA384`）
    - `Disabled(127.0.0.1)` → PASS（确认 `Ssl_cipher` 为空）
  - `3/5` 精度与多结果集：`u64::MAX`、`i64::MIN`、`12345678901234567890.000100`、`TableRay 中文测试 🚀`、`2026-12-26 12:34:56.654321`、`0xFF00FE80010203`、`6000 B Unloaded`、`EmptyString` vs `Null`、空表 3 列 0 行、`sp_multi_result_ok`（2 结果集）、`sp_multi_result_partial_err`（保留第 1 结果集 + 捕获第 2 结果集错误）全部通过。
  - `4/5` `KILL QUERY` 20 轮并发取消：会话 A 20/20 次中断并立即可复用执行 `SELECT 100`，并行会话 B 20/20 次零受扰。
  - `5/5` `ReadOnlyGuard`：使用 `tableray_rw` 账号开启护栏后 `INSERT` 被服务端以错误码 `1792` 拒绝。

## Consequences

- `tableray-mysql` 可正式进入 M1 真实只读流式读取与取消状态机实现；
- 若未来工具链升级至 Rust `1.88+` 且上游修复 `DangerousVerifier` 在 `rustls 0.23` 下的 `skip_domain_validation` 字符串匹配 bug，可移除 StartTLS 预检适配并保持外层契约不变。
