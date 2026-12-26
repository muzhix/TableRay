# Rust 核心引擎开发指南

修改 `engine/` 下任意 crate、SQLite 迁移、双库驱动、传输层或 UniFFI 绑定时遵守本指南。

## Crate 依赖边界（CI 强制校验）

依赖方向严格单向无环（由 `./scripts/check-boundaries.sh` 在 CI 阻断）：

- `tableray-domain`（`OPEN`）：纯无 I/O 领域契约、强类型方言扩展枚举与 SPI trait；保持零网络、零 `tokio`、零 `rustls`、零文件系统、零 SQLite。
- `tableray-transport`（`CLOSED`）：仅依赖 `domain`；集中承接双驱动共用的 `rustls` 四档 `ServerCertVerifier` 与 OpenSSH 隧道租约管理。
- `tableray-runtime`（`CLOSED`）：仅依赖 `domain`；绝不直接依赖 `mysql`、`postgres`、`transport` 或任何 Apple 平台框架（`Security.framework` / AppKit）。
- `tableray-mysql` / `tableray-postgres`（`CLOSED`）：仅依赖 `domain` 与 `transport`，双驱动彼此零依赖。
- `tableray-ffi` / `tableray-acceptance`：唯一允许同时依赖 `runtime`、`mysql`、`postgres` 进行组装的入口层。
- 跨 crate 调用仅经根 `lib.rs` 公开门面与 DTO，内部子模块一律 `pub(crate)`。

## 核心正确性契约

1. **原始值保真（`TypedValue`）**：直接从 `mysql_async` / `tokio-postgres` 协议行解码，保留 `NULL`、空串、`Unloaded`、`DbDefault`、大整数、`DECIMAL`/`NUMERIC`、原始精度时间、二进制与未知 OID 原始字节；PostgreSQL 单语句查询默认走 Extended Query 协议（`dev-landing.md §8.3`）。
2. **并发复核（[ADR-0001](../adr/0001-row-level-loaded-column-conflict-verification.md)）**：修改行与删除行均在独立短事务内按主键升序 `SELECT <已加载非生成列> ... FOR UPDATE` 回读，在引擎侧按 `TypedValue` 比对全已加载非生成列（跳过未修改 `Unloaded`），通过后仅更新改动列或删除匹配行；已删行报 `RowAlreadyDeleted`。
3. **写前落盘与待核实门控（[ADR-0002](../adr/0002-verification-items-and-object-write-gating.md)）**：变更提交前先持久化意图；应答前断线落盘 `verification_items(status='open')`；在 `tableray-runtime` 统一入口校验 `Object` 级硬阻断与 `Database` 级二次知情确认令牌。
4. **防竞态取消与事务态**：请求取消立即冻结该会话下一条派发，核验实例与 `session_gen` 后发取消指令（MySQL `KILL QUERY` / PG `CancelToken` 或 `pg_cancel_backend`），协议流彻底清理后解冻；PostgreSQL 通过 `ReadyForQuery` 精确追踪 `InTransactionAborted`。
5. **UniFFI 边界（[ADR-0003](../adr/0003-uniffi-pull-event-stream-and-opaque-batch-payload.md)）**：事件流采用拉取式长轮询 `async next_events(run_id, last_seq)`；结果按「512 行或 1 MiB 先到者、最多 2 批在途」背压传输，绝不逐格跨 FFI；改完接口后运行 `./scripts/gen-bindings.sh` 刷新绑定。

## 存储、传输与安全卫生

- **本地 SQLite 单写与不可变迁移**：写操作统一经 `runtime::storage` 单写通道（WAL 模式）；主键使用带前缀 ULID，时间戳使用 UTC RFC 3339；已合入迁移脚本（`V001__...sql`）视为不可变，变更一律追加新版本；升级前自动备份，检测库版本高于程序版本时拒绝写入。
- **凭据与日志净化**：握手传入的 `EphemeralCredential` 使用 `zeroize` 在握手结束或报错时立即擦除；`tracing` 仅记录白名单字段（`connection_id`、`config_revision`、`session_gen`、`run_id`、`task_id`、`verification_id`、`phase`、`duration_ms`、`row_count`、`error_category`），严禁打印 SQL 参数、行数据或密钥。
- **通道与只读护栏**：四档 `tls_policy` 严禁静默降级；OpenSSH 无口令/`ssh-agent` 用 `BatchMode=yes`，Keychain 托管口令改用一次性受控 `SSH_ASKPASS` + `SSH_ASKPASS_REQUIRE=force`（严禁入命令行参数或磁盘）；`ReadOnlyGuard` 握手后按方言下发只读会话指令；导出采用同目录 `0600` 临时文件 + `fsync` + 原子重命名。
- **异步与许可证**：严禁跨越 `.await` 持有 `std::sync::Mutex`；新增第三方 crate 须通过 `cargo-deny` 白名单检查（阻断 GPL/AGPL 进入静态链接包）并说明理由。
