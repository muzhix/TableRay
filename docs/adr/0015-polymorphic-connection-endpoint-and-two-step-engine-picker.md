# ADR-0015: 多态 `ConnectionEndpoint`、本地文件身份与并发复核、OLAP 只读降级及两步式引擎选择

- **状态**：已采纳（`2027-01-02`，承接 [ADR-0014](0014-engine-kind-version-decoupling-and-tiered-degradation.md)）
- **关联文档**：[GLOSSARY.md](../../GLOSSARY.md) · [blueprint.md](../../blueprint.md) · [DESIGN.md](../../DESIGN.md) · [dev-landing.md](../../dev-landing.md) · [plan-multi-engine-phase2.md](../plan-multi-engine-phase2.md) · [ADR-0001](0001-row-level-loaded-column-conflict-verification.md) · [ADR-0002](0002-verification-items-and-object-write-gating.md)

## 背景

阶段一（`ADR-0014`）完成了引擎家族（`EngineKind`）与版本号的解耦，以及 `tableray-runtime` 零引擎分支的 6-SPI 架构。然而在阶段二向本地嵌入式引擎（SQLite / DuckDB / LibSQL）、同协议衍生库（MariaDB / CockroachDB / Amazon Redshift）与云端/独立协议引擎（ClickHouse / SQL Server）演进时，原有 `ConnectionProfile` 与 `connection_profiles` 表仍强假设所有数据库均为 TCP 网络主机（必填 `host`、`port`、`username`、`tls_policy`、`ssh_policy`），且 macOS 连接新建弹窗直接展示双项分段引擎选择器，无法承载多引擎与多形态端点表单。

## 决策

1. **引入强类型多态 `ConnectionEndpoint` 与 SQLite `V007` 不可变迁移**：
   - 将连接通道从扁平 TCP 字段演进为标签联合体 `ConnectionEndpoint`：
     - `Tcp { host, port, username, tls_policy, ssh_policy, credential_ref }`（适用于 MySQL、PostgreSQL、MariaDB、CockroachDB、Redshift、SQL Server）；
     - `LocalFile { file_path, open_read_only, create_if_missing, enable_foreign_keys, busy_timeout_ms }`（适用于 SQLite、DuckDB、LibSQL 本地模式）；
     - `CloudHttp { endpoint_url, username, tls_policy, credential_ref, extra_params }`（适用于 ClickHouse HTTP/HTTPS、LibSQL / Turso Hrana 远端模式）。
   - `ConnectionProfile::identity_or_security_changed` 覆盖全部 `endpoint` 字段，修改本地文件路径、打开只读标志、HTTP 端点 URL 或凭据引用均必须递增 `config_revision` 并作废旧草稿与计划。
   - **本地 SQLite `V007` 迁移**：遵循 `V006` 不可变迁移与外键安全重建模板（事务外 `PRAGMA foreign_keys = OFF` → 12 步表重建 → 事务内 `PRAGMA foreign_key_check` 断言 0 行 → 恢复 `ON`，迁移前自动 `0600` 备份），将 `connection_profiles` 端点唯一收口为 `endpoint_kind` + `endpoint_json` + `endpoint_summary`，原地无损将存量 TCP 列转换为标准 `Tcp` JSON，避免双源字段漂移。
   - **脱敏清单 `schema_v = 3`**：导出时强制剥离 `Tcp` / `SshPolicy` / `CloudHttp` 的全部 `credential_ref`；导入器向后兼容 `schema_v ∈ {1, 2, 3}`。

2. **多态 `ObjectIdentity` 的 `account_context` 规范与本地文件安全边界**：
   - `Tcp`：维持 `"{username}@{host}:{port}"` 与 1.0 字节级一致；
   - `LocalFile`：使用 `"local_file:<sha256_prefix_12(canonical_file_path)>"`（唯一绑定物理文件且避免在比较摘要/日志中泄露完整本机路径），默认 `database = "main"`、`schema = None`；
   - `CloudHttp`：使用 `"{username_or_token}@{endpoint_host_port}"`。
   - macOS 侧仅允许经系统 `NSOpenPanel` / `NSSavePanel` 传入用户显式选中的数据库文件路径，严禁 Rust 核心静默扫描用户目录。

3. **嵌入式库与非 OLTP 引擎的写入与并发复核边界**：
   - **SQLite（Tier 1）**：仅对含显式主键的单表开放图形行编辑；专用阻塞线程 `Apply` 会话执行 `BEGIN IMMEDIATE`（获取写锁等价于行锁序列化）→ 主键回读全部已加载非生成列 → 引擎侧逐格精确比对 `TypedValue`（满足 `ADR-0001`）→ `UPDATE`/`DELETE`/`INSERT` → `COMMIT`；`ReadOnlyGuard` 下同时使用 `SQLITE_OPEN_READ_ONLY` 与 `PRAGMA query_only = ON` 双重防御；SQLite 表重建类 DDL 统一标记 `HighRisk` 且首版封顶为 `PlanOnly`。
   - **OLAP / 无行锁引擎（DuckDB / ClickHouse / Amazon Redshift）**：严禁伪装行级锁定或后台下发高成本 `ALTER TABLE ... UPDATE` mutation，`CapabilityMatrix` 固定将 `row_edit` 封顶为 `ReadOnly`，`single_table_ddl` 封顶为 `PlanOnly` 或 `Unavailable`。
   - **同协议衍生库（MariaDB / CockroachDB / Redshift）**：优先在既有驱动 crate 内通过策略适配器复用线协议与流式解码（零复制协议栈），支持通过独立 `EngineKind` 入口直选，亦支持经 `MySQL` / `PostgreSQL` 入口连入后按探测到的 `ServerFlavor` 自动激活对应适配器。

4. **新建连接两步流与引擎目录驱动**：
   - 由 `tableray-domain` 提供静态+运行态合并的 `EngineCatalogEntry`（含分类、端点形态、默认端口、别名、URI schemes、是否编译启用），驱动 macOS 新建连接单 Sheet 两步流（`Step 1: 选择数据库引擎` → `Step 2: 按端点形态动态渲染的连接配置表单`），并提供纯 Rust `parse_connection_uri` 快捷导入（密码仅存内存与 Keychain，绝不落日志）。
   - 编辑既有连接配置时直接进入 `Step 2` 并锁定引擎身份徽章不可变，防止跨引擎修改破坏已绑定 `ObjectIdentity` 与历史快照。

## 备选方案与取舍

- **在 `connection_profiles` 同时保留 `host/port/username` 列与新增 `endpoint_json` 列**：容易造成读写路径双源漂移，借 `V007` 一次性收口到 `endpoint_kind` + `endpoint_json` + `endpoint_summary` 更干净且有全路径迁移测试兜底。
- **在新建连接时弹两层嵌套弹窗（先弹窗选引擎，关掉再弹配置窗）**：在 macOS 上易产生视觉闪烁与焦点丢失；改为单一模态 Sheet 内两步状态流转并附「← 更换引擎」按钮，体验更连贯且键盘闭环清晰。

## 后果

- 后续所有新增驱动（包括阶段三 ADBC / ODBC 桥接）均可直接复用 `ConnectionEndpoint`、`EngineCatalogEntry` 与两步式连接创建流，无需再改 SQLite 连接表结构或重写新建连接导航。
- `scripts/check-boundaries.sh` 的 `tableray-runtime` 零引擎分支守卫升级为通用正则 `\bEngineKind::[A-Z][A-Za-z0-9_]*\b`，永久覆盖全部未来引擎枚举值。
