# TableRay 多数据库与多版本演进详细方案（Rust 核心引擎三阶段路线）

| 元信息 | 内容 |
|---|---|
| **文档定位** | 架构演进设计方案（规划草案，实施各阶段前须先同步上游权威文档与对应 ADR） |
| **编制日期** | `2027-01-02` |
| **权威层级** | `blueprint.md > DESIGN.md > dev-landing.md > plan-*.md > code`（本文档落地前须按阶段回写上游文档） |
| **关联文档** | [blueprint.md](file:///Users/hanbd/Code/project-tableray/TableRay/blueprint.md) · [DESIGN.md](file:///Users/hanbd/Code/project-tableray/TableRay/DESIGN.md) · [dev-landing.md](file:///Users/hanbd/Code/project-tableray/TableRay/dev-landing.md) · [GLOSSARY.md](file:///Users/hanbd/Code/project-tableray/TableRay/GLOSSARY.md) · [docs/agents/rust-engine.md](file:///Users/hanbd/Code/project-tableray/TableRay/docs/agents/rust-engine.md) |
| **关联 ADR** | [ADR-0001](file:///Users/hanbd/Code/project-tableray/TableRay/docs/adr/0001-row-level-loaded-column-conflict-verification.md) · [ADR-0002](file:///Users/hanbd/Code/project-tableray/TableRay/docs/adr/0002-verification-items-and-object-write-gating.md) · [ADR-0003](file:///Users/hanbd/Code/project-tableray/TableRay/docs/adr/0003-uniffi-pull-event-stream-and-opaque-batch-payload.md) · [ADR-0007](file:///Users/hanbd/Code/project-tableray/TableRay/docs/adr/0007-mysql-8-4-driver-and-tls-verification.md) · [ADR-0008](file:///Users/hanbd/Code/project-tableray/TableRay/docs/adr/0008-postgres-17-driver-and-extended-query.md) · [ADR-0012](file:///Users/hanbd/Code/project-tableray/TableRay/docs/adr/0012-schema-compare-spi-and-plan-only-boundary.md) · [ADR-0013](file:///Users/hanbd/Code/project-tableray/TableRay/docs/adr/0013-dialect-sql-dump-and-export-codecs.md) |

---

## 1. 目标与核心原则

### 1.1 问题背景

TableRay 1.0 首发聚焦 **MySQL 8.4** 与 **PostgreSQL 17** 两个固定基线版本，以单人/小团队可控的验证成本达成了高危写入零失误、行级并发复核、精确事务状态与跨环境结构比较。但在真实生产与研发场景中，开发者普遍面对：

1. **同引擎多版本并存**：线上与历史环境广泛存在 MySQL 5.7 / 8.0 / 8.4 / 9.x、MariaDB 10.x / 11.x、PostgreSQL 12–18；
2. **多数据库日常切换**：本地调试常用 SQLite / DuckDB，分析场景常用 ClickHouse / Redshift，企业与云原生场景涉及 SQL Server、CockroachDB、Snowflake、BigQuery 等。

本方案借鉴 TablePlus（线协议复用 + 原生轻量）、DBDelve（纯 Rust 主力驱动 + 通用桥接兜底）与 DataGrip（支持等级分层 + 深度方言隔离）的业界最佳实践，制定**不牺牲 TableRay 数据保真与写入安全红线**的三阶段演进方案。

### 1.2 演进总览（三阶段路线）

```mermaid
flowchart LR
    P0["当前 1.0 基线\nMySQL 8.4 + PG 17\n强类型双驱动"] --> P1["阶段一: 解耦与多版本\nEngineKind + ServerVersion\nFeatureFlags + 分层安全降级\n覆盖 MySQL 5.7~9.x / PG 12~18"]
    P1 --> P2["阶段二: 高 ROI 原生扩展\n2A: SQLite / DuckDB / LibSQL\n2B: MariaDB / Cockroach / Redshift\n2C: ClickHouse / SQL Server"]
    P2 --> P3["阶段三: 通用桥接与边界治理\nADBC / ODBC 长尾只读与查询\n独立非关系型契约评估"]
```

| 阶段 | 核心目标 | 覆盖引擎范围 | 对既有架构影响 | 验收门槛 |
|---|---|---|---|---|
| **阶段一** | 方言与版本彻底解耦，清零 `tableray-runtime` 硬编码分支，落地分层降级 | MySQL 5.7 / 8.0 / 8.4 / 9.x；PostgreSQL 12–18 | 领域模型升级 + SQLite `V006` 迁移 + SPI 补全 | 双引擎多版本 Docker 矩阵全绿 + 旧库零损升级 |
| **阶段二** | 按投入产出比（ROI）分批引入嵌入式库、同协议衍生库与独立协议库 | SQLite、DuckDB、LibSQL、MariaDB、CockroachDB、Redshift、ClickHouse、SQL Server | 新增 `ConnectionEndpoint` 多态连接与独立 `CLOSED` 驱动 crate | 按 Tier 1 / Tier 2 分级门禁验收 |
| **阶段三** | 引入通用列式/标准桥接覆盖长尾库，划清非关系型引擎架构边界 | Snowflake、BigQuery、Db2、Oracle 等长尾库（经 ADBC / ODBC） | 可选编译 feature / 隔离驱动进程 + `ReadOnly` 默认基线 | 进程隔离防崩溃 + 许可证审计通过 |

### 1.3 不可突破的全局红线

无论扩展到何种数据库或版本，以下 TableRay 根基契约保持不变：

1. **原始 `TypedValue` 保真**：所有写入、并发复核（[ADR-0001](file:///Users/hanbd/Code/project-tableray/TableRay/docs/adr/0001-row-level-loaded-column-conflict-verification.md)）与导出只基于驱动解码的原始 `TypedValue`，严禁由 UI 格式化显示文本反推 SQL。
2. **完整 `ObjectIdentity` 绑定**：所有展示、草稿、比较与提交计划必须绑定 `connection_id`、`config_revision`、`account_context`、`database`、可选 `schema`（模式命名空间）、`object_type` 与 `object_name`。
3. **写前落盘与待核实门控**：未知提交一律进入持久化 `VerificationItem`（[ADR-0002](file:///Users/hanbd/Code/project-tableray/TableRay/docs/adr/0002-verification-items-and-object-write-gating.md)），绝不自动重放。
4. **安全降级优于盲目写入**：对不具备行级锁定回读（`SELECT ... FOR UPDATE`）、事务原子性或精确目录内省能力的引擎/版本，必须通过 `CapabilityMatrix` 显式降级为 `ReadOnly` / `PlanOnly` / `Unavailable` 并附原因，绝不“硬猜 DDL 或覆盖写入”。
5. **Crate DAG 与许可证红线**：`tableray-domain` 维持零 I/O、`tableray-runtime` 维持零具体驱动依赖；所有新增 Rust crate 必须通过 `cargo-deny`（严格阻断 GPL / AGPL 依赖进入静态链接包）。
6. **明暗与高对比度外观一致性**：所有新增连接表单、引擎徽标、能力降级横幅与工作区视图必须严格遵循 [DESIGN.md](file:///Users/hanbd/Code/project-tableray/TableRay/DESIGN.md) §2.2 与 §3.1，原生支持「跟随系统 / 浅色 / 深色 / 提高对比度」实时切换。

---

## 2. 现状代码审计与必须清理的技术债

通过对仓库现状的逐项盘点，当前阻碍多版本与多数据库扩展的并非底层驱动库本身（`mysql_async` 与 `tokio-postgres` 在线协议层均天然跨版本兼容），而是以下 **5 处结构性耦合**：

### 2.1 `Dialect` 枚举把“引擎家族”与“版本号”焊死

- [engine/crates/domain/src/identity.rs](file:///Users/hanbd/Code/project-tableray/TableRay/engine/crates/domain/src/identity.rs#L27-L40)：当前定义为 `enum Dialect { MySql84, Postgres17 }`。若按此模式扩展，每增一个版本或衍生库都会引发全仓库 `match` 爆炸。
- [engine/crates/mysql/src/metadata.rs](file:///Users/hanbd/Code/project-tableray/TableRay/engine/crates/mysql/src/metadata.rs#L30) 与 [engine/crates/postgres/src/metadata.rs](file:///Users/hanbd/Code/project-tableray/TableRay/engine/crates/postgres/src/metadata.rs#L33)：仅靠 `server_version.starts_with("8.4.")` / `starts_with("17.")` 计算 `baseline_verified`，缺乏结构化版本号与特性位（Feature Flags）抽象。

### 2.2 `tableray-runtime` 残留多处 `Dialect` 硬编码分支

尽管 [ADR-0013](file:///Users/hanbd/Code/project-tableray/TableRay/docs/adr/0013-dialect-sql-dump-and-export-codecs.md) 已将 SQL 转储抽象为 `DialectSqlDumpEmitter` SPI，但 `tableray-runtime` 中仍有 4 类位置直接 `match Dialect::MySql84 / Postgres17`：

| 文件位置 | 硬编码内容 | 解耦方向 |
|---|---|---|
| [runtime/src/schema/plan.rs](file:///Users/hanbd/Code/project-tableray/TableRay/engine/crates/runtime/src/schema/plan.rs#L174-L764) | 单表 DDL 生成（`ALTER TABLE`、默认值格式化、`CONCURRENTLY` 非事务检查、标识符引号） | 抽离为无 I/O 的 `DialectDdlPlanner` SPI |
| [runtime/src/transfer/export.rs](file:///Users/hanbd/Code/project-tableray/TableRay/engine/crates/runtime/src/transfer/export.rs#L168-L1755) / `sql_codec.rs` / `copy_as.rs` | 标识符加引号、`DROP TABLE ... CASCADE`、`LIKE`/`ILIKE`、默认 schema `"public"` | 抽离为 `DialectSyntax` SPI（由各驱动 crate 实现并注入） |
| [runtime/src/lib.rs](file:///Users/hanbd/Code/project-tableray/TableRay/engine/crates/runtime/src/lib.rs#L1515) | 默认 schema 补全判断（假设仅 PG 有 schema） | 改为查询 `DriverDescriptor::uses_schema_namespace` 与 `default_schema_name` |
| [runtime/src/storage/mod.rs](file:///Users/hanbd/Code/project-tableray/TableRay/engine/crates/runtime/src/storage/mod.rs#L1407-L1503) & `m5.rs` | SQLite 字符串映射仅认 `"mysql84"` / `"postgres17"` | 升级为标准引擎 slug（`"mysql"` / `"postgres"` / `"sqlite"` ...）并保留旧值读取兼容 |

### 2.3 本地 SQLite 表的 `CHECK` 约束锁死旧枚举值

- [V001__init.sql](file:///Users/hanbd/Code/project-tableray/TableRay/engine/crates/runtime/migrations/V001__init.sql#L10)：`connection_profiles.dialect CHECK (dialect IN ('mysql84', 'postgres17'))`
- [V001__init.sql](file:///Users/hanbd/Code/project-tableray/TableRay/engine/crates/runtime/migrations/V001__init.sql#L40)：`schema_snapshots.dialect CHECK (dialect IN ('mysql84', 'postgres17'))`
- [V002__sidebar_queries_and_history_enrichment.sql](file:///Users/hanbd/Code/project-tableray/TableRay/engine/crates/runtime/migrations/V002__sidebar_queries_and_history_enrichment.sql#L7)：`saved_queries.dialect CHECK (dialect IN ('mysql84', 'postgres17', 'any'))`

因已合入迁移脚本不可变，必须通过追加新版本迁移脚本（`V006__...sql`）安全重建约束并迁移存量数据。

### 2.4 现有 MySQL / PG 驱动中的高危版本敏感 SQL

以下查询在非 8.4 / 非 17 版本或衍生库上会直接报错，必须在阶段一改为按 `ServerVersion` / `EngineFeatureFlags` 路由：

| 引擎 | 代码位置 | 当前 SQL / 系统变量 | 实际版本/变体兼容断层 |
|---|---|---|---|
| MySQL | [mysql/src/session.rs](file:///Users/hanbd/Code/project-tableray/TableRay/engine/crates/mysql/src/session.rs#L313) | `@@GLOBAL.server_uuid` | **MariaDB 无此变量**，握手直接报错；MariaDB 需改查 `@@GLOBAL.server_id` + `@@GLOBAL.gtid_domain_id` |
| MySQL | [mysql/src/session.rs](file:///Users/hanbd/Code/project-tableray/TableRay/engine/crates/mysql/src/session.rs#L331)、[mysql/src/metadata.rs](file:///Users/hanbd/Code/project-tableray/TableRay/engine/crates/mysql/src/metadata.rs#L25) | `@@SESSION.transaction_read_only` | **MySQL <= 5.7.19** 无此变量，需回退 `@@SESSION.tx_read_only`（MySQL 8.0+ 已移除 `tx_read_only`） |
| MySQL | [mysql/src/schema.rs](file:///Users/hanbd/Code/project-tableray/TableRay/engine/crates/mysql/src/schema.rs#L200-L201)、[L739-L746](file:///Users/hanbd/Code/project-tableray/TableRay/engine/crates/mysql/src/schema.rs#L739-L746) | `STATISTICS.EXPRESSION`、`IS_VISIBLE` | **MySQL 8.0+** 新增列；MySQL 5.7 / MariaDB 查询会报 `Unknown column` |
| MySQL | [mysql/src/schema.rs](file:///Users/hanbd/Code/project-tableray/TableRay/engine/crates/mysql/src/schema.rs#L344)、[L913-L922](file:///Users/hanbd/Code/project-tableray/TableRay/engine/crates/mysql/src/schema.rs#L913-L922) | `information_schema.CHECK_CONSTRAINTS` | **MySQL 8.0.16+** 新增（MariaDB 10.2+ 支持）；MySQL 5.7 无此表 |
| PG | [postgres/src/metadata.rs](file:///Users/hanbd/Code/project-tableray/TableRay/engine/crates/postgres/src/metadata.rs#L326)、[postgres/src/schema.rs](file:///Users/hanbd/Code/project-tableray/TableRay/engine/crates/postgres/src/schema.rs#L123) | `pg_attribute.attgenerated` | **PG 12+** 新增；PG 10/11 无此列（Redshift 亦无） |
| PG | [postgres/src/schema.rs](file:///Users/hanbd/Code/project-tableray/TableRay/engine/crates/postgres/src/schema.rs#L201)、[L874](file:///Users/hanbd/Code/project-tableray/TableRay/engine/crates/postgres/src/schema.rs#L874) | `pg_index.indnkeyatts` | **PG 11+** 新增（配合 `INCLUDE` 列）；PG 10 及更早无此列 |
| PG | [postgres/src/metadata.rs](file:///Users/hanbd/Code/project-tableray/TableRay/engine/crates/postgres/src/metadata.rs#L327)、[postgres/src/schema.rs](file:///Users/hanbd/Code/project-tableray/TableRay/engine/crates/postgres/src/schema.rs#L122) | `pg_attribute.attidentity` | **PG 10+** 新增；旧版 PG / 部分衍生库无此列 |
| PG | [postgres/src/schema.rs](file:///Users/hanbd/Code/project-tableray/TableRay/engine/crates/postgres/src/schema.rs#L58) | `pg_class.relrowsecurity` | 部分 PG 协议兼容库（Redshift、旧版 Greenplum）缺失或语义不同 |

### 2.5 `ConnectionProfile` 对“TCP 网络库”的强假设

[engine/crates/domain/src/connection.rs](file:///Users/hanbd/Code/project-tableray/TableRay/engine/crates/domain/src/connection.rs#L76-L95) 当前将 `host`、`port`、`username`、`tls_policy`、`ssh_policy` 设为必填顶层字段，无法自然表达：
- 本地文件库（SQLite / DuckDB：`file_path`、只读打开、外键开关、只读快照模式）；
- 云端 HTTP/Token 引擎（ClickHouse HTTP / LibSQL Turso / Snowflake / ADBC 连接参数）。

---

## 3. 阶段一：方言与版本解耦 + MySQL / PostgreSQL 多版本与分层安全降级

> **阶段目标**：不新增第三方数据库驱动的前提下，彻底重构领域抽象与 SPI，让现有 MySQL 与 PostgreSQL 双驱动稳定支持 **MySQL 5.7 / 8.0 / 8.4 / 9.x** 与 **PostgreSQL 12–18**，并为阶段二接入新引擎铺平零侵入路径。

### 3.1 领域模型重构（`tableray-domain`）

#### 3.1.1 用 `EngineKind` + `ServerIdentity` 替代带版本号的 `Dialect`

```rust
/// 稳定的引擎家族标识（永不嵌入版本号）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineKind {
    #[serde(alias = "MySql84", alias = "mysql84")]
    MySql,
    #[serde(alias = "Postgres17", alias = "postgres17")]
    Postgres,
    // 阶段二起平滑追加（无需破坏旧持久化数据）：
    // MariaDb, Sqlite, DuckDb, LibSql, CockroachDb, Redshift, ClickHouse, Mssql
    // 阶段三按需追加：
    // Adbc, Odbc
}

/// 握手后动态探测得到的服务端发行变体
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServerFlavor {
    MySqlCommunityOrEnterprise,
    MariaDb,
    TiDb,
    SingleStore,
    PostgresOfficial,
    CockroachDb,
    AmazonRedshift,
    Greenplum,
    Unknown(String),
}

/// 结构化语义版本（PG 由 server_version_num 推导，MySQL 由 VERSION() 解析）
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ServerVersion {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
    pub raw: String,
    pub flavor: ServerFlavor,
}
```

#### 3.1.2 支持等级（`SupportTier`）与细粒度特性位（`EngineFeatureFlags`）

借鉴 DataGrip *Complete vs Basic* 与 TableRay 原有 `baseline_verified`，将二值布尔升级为三档显式契约（同时在 FFI 层向后兼容输出 `baseline_verified = (tier == SupportTier::Tier1Verified)`）：

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SupportTier {
    /// 已在自动化集成与故障注入矩阵中完成全链路验证（MySQL 8.0 / 8.4，PG 14–17）
    Tier1Verified,
    /// 同协议兼容版本或衍生库：查询/浏览/导出完整可用，未验证写操作或 DDL 按特性位安全降级
    Tier2CompatibleDegraded,
    /// 通用桥接或未知版本/变体：默认仅开放查询、浏览与只读检查，结构编辑与比较降级为 PlanOnly/Unavailable
    Tier3ReadOnlyFallback,
}

/// 运行时探测的细粒度服务端特性集（驱动内部用于 SQL 路由，runtime 用于安全降级）
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineFeatureFlags {
    pub uses_schema_namespace: bool,
    pub supports_row_level_for_update: bool,
    pub supports_transactional_ddl: bool,
    pub supports_check_constraints_catalog: bool,
    pub supports_generated_columns: bool,
    pub supports_expression_indexes: bool,
    pub supports_invisible_indexes: bool,
    pub supports_include_indexes: bool,
    pub supports_identity_columns: bool,
    pub supports_rls_metadata: bool,
    pub supports_server_cancel_handle: bool,
    pub supports_consistent_read_snapshot: bool,
}
```

#### 3.1.3 `CapabilityMatrix` 分层安全降级规则

| 能力项 | Tier 1（MySQL 8.0/8.4、PG 14–17） | Tier 2（MySQL 5.7/9.x、PG 12/13/18） | Tier 3（未知变体/桥接/极旧版本） | `ReadOnlyGuard` 封顶 |
|---|---|---|---|---|
| `browse_data` | `ReadOnly` | `ReadOnly` | `ReadOnly` | `ReadOnly` |
| `execute_query` | `Executable` | `Executable` | `Executable` | `Executable`（服务端只读事务） |
| `row_edit` | `Verifiable` / `Executable` | 具备 `supports_row_level_for_update` 时允许（UI 显式提示非基线版本），否则 `ReadOnly` | `ReadOnly` | `ReadOnly` |
| `single_table_ddl` | `Executable` | 仅已验证规则可执行，缺目录字段时降级 `PlanOnly`（仅生成 SQL 预览） | `PlanOnly` / `Unavailable` | `PlanOnly` |
| `cross_env_compare` | `PlanOnly`（导出迁移计划） | 同主版本范围允许 `PlanOnly` 并标注“未验证基线”；缺失核心目录视图时 `Unavailable` | `Unavailable` | `PlanOnly` |
| `export_data` | `Executable` | `Executable`（缺一致快照时回退普通只读流并注明） | `Executable` | `Executable` |
| `import_data` | `Executable` | `Executable`（参数化批量写） | `Unavailable` | `Unavailable` |

> **关键设计**：降级完全由 `tableray-runtime` 依据 `CapabilityMatrix` 统一执行门控，UI 只读取五态矩阵渲染状态与禁用原因，严禁 Swift 侧自行判断版本号。

### 3.2 纯无 I/O SPI 补全（彻底清空 `tableray-runtime` 的方言硬编码）

在 [ADR-0013](file:///Users/hanbd/Code/project-tableray/TableRay/docs/adr/0013-dialect-sql-dump-and-export-codecs.md) 的 `DialectSqlDumpEmitter` 旁，补齐 3 个与驱动解耦的纯函数 SPI，并统一由 `DriverRegistry` 注入 `CoreEngineFacade`：

```rust
/// 1. 静态语法与标识符能力（替代 runtime 中所有 quote / LIKE / schema 默认值分支）
pub trait DialectSyntax: Send + Sync {
    fn engine_kind(&self) -> EngineKind;
    fn uses_schema_namespace(&self) -> bool;
    fn default_schema_name(&self) -> Option<&'static str>;
    fn quote_identifier(&self, ident: &str) -> String;
    fn qualify_object(&self, target: &ObjectIdentity) -> String;
    fn case_insensitive_like_op(&self) -> &'static str; // MySQL "LIKE", PG "ILIKE"
    fn split_sql_statements(&self, sql: &str) -> Result<Vec<SqlStatementSpan>, EngineError>;
}

/// 2. 单表 DDL 计划编译器（将 runtime/src/schema/plan.rs 中的方言 SQL 迁回各驱动 crate）
pub trait DialectDdlPlanner: Send + Sync {
    fn engine_kind(&self) -> EngineKind;
    fn compile_table_ddl_plan(
        &self,
        snapshot: &TableSchemaSnapshot,
        draft: &TableSchemaDraft,
        server_version: &ServerVersion,
        features: &EngineFeatureFlags,
    ) -> Result<CompiledDdlPlan, EngineError>;
}

/// 3. 结构比较规范化器（将 domain/compare.rs 中方言差异规则下沉为可注册插件）
pub trait DialectSchemaNormalizer: Send + Sync {
    fn engine_kind(&self) -> EngineKind;
    fn normalize_table(&self, table: &TableSchemaSnapshot) -> NormalizedTableSchema;
    fn emit_migration_step(&self, diff: &TableSchemaDiffStep) -> Result<String, EngineError>;
}
```

**收益**：此后 `tableray-runtime` 内零 `match EngineKind`，新增任何新数据库只需实现驱动 crate 的 `DatabaseDriver` + 上述纯 SPI，并在 `tableray-ffi` / `tableray-acceptance` 的 `DriverRegistry` 注册一行即可。

### 3.3 MySQL 与 PostgreSQL 驱动版本路由改造明细

#### A. `tableray-mysql` 版本探测与路由表

1. **握手探测顺序（单次轻量查询 + 安全回退）**：
   - 先执行 `SELECT VERSION(), CONNECTION_ID(), CURRENT_USER(), @@SESSION.time_zone`（全版本 MySQL 5.7+ 与 MariaDB 10.x+ 通用）。
   - 解析 `ServerVersion` 与 `ServerFlavor`（含 `MariaDB` 字符串识别为 `ServerFlavor::MariaDb`；提取 `major.minor.patch`）。
   - **实例身份标识**：
     - MySQL（非 MariaDB）：查 `SELECT COALESCE(@@GLOBAL.server_uuid, '')`；
     - MariaDB / 无 `server_uuid` 变体：回退查 `SELECT CONCAT('sid:', @@GLOBAL.server_id)`，保证取消控制会话同实例校验不崩溃。
   - **只读会话护栏（`ReadOnlyGuard`）**：
     - MySQL `>= 5.7.20` / 8.0 / 8.4 / 9.x / MariaDB `>= 10.0`：`SET SESSION transaction_read_only = ON` 并回查 `@@SESSION.transaction_read_only`；
     - MySQL `5.7.0–5.7.19`：路由至 `SET SESSION tx_read_only = ON` 并回查 `@@SESSION.tx_read_only`。
2. **目录快照 SQL 版本路由（[mysql/src/schema.rs](file:///Users/hanbd/Code/project-tableray/TableRay/engine/crates/mysql/src/schema.rs)）**：
   - `STATISTICS` 查询：
     - `features.supports_expression_indexes && features.supports_invisible_indexes`（MySQL `>= 8.0.13`）：保留当前完整列（含 `EXPRESSION`、`IS_VISIBLE`）；
     - 否则（MySQL 5.7 / 早期 8.0 / MariaDB）：改用不含 `EXPRESSION` 与 `IS_VISIBLE` 的兼容 SQL，默认 `is_visible = true, expression = None`。
   - `CHECK_CONSTRAINTS` 查询：
     - `features.supports_check_constraints_catalog`（MySQL `>= 8.0.16` / MariaDB `>= 10.2`）：正常查询；
     - 否则：跳过查询并在 `UncoveredSchemaList` 注明当前版本不支持 `CHECK_CONSTRAINTS` 视图。
   - **认证插件提示**：MySQL 8.4 默认禁用 `mysql_native_password`，而 MySQL 5.7 默认使用它；在错误归因中针对旧版认证/TLS 1.2 握手失败给出清晰诊断指引，但不静默降级 `TlsPolicy`。

#### B. `tableray-postgres` 版本探测与路由表

1. **握手探测**：
   - 单次查询：`SELECT current_setting('server_version'), current_setting('server_version_num')::int, version(), current_user, current_setting('default_transaction_read_only')`。
   - 利用整型 `server_version_num`（如 `120020`、`140015`、`170002`）做精确阈值判定，避免字符串比较陷阱；利用 `version()` 识别 `CockroachDB` / `Redshift` / `Greenplum`。
2. **目录快照与列内省路由（[postgres/src/metadata.rs](file:///Users/hanbd/Code/project-tableray/TableRay/engine/crates/postgres/src/metadata.rs) & [schema.rs](file:///Users/hanbd/Code/project-tableray/TableRay/engine/crates/postgres/src/schema.rs)）**：
   - `server_version_num >= 120000`（PG 12+）：`attgenerated`、`attidentity`、`indnkeyatts`、`relrowsecurity` 全量可用（当前 SQL 直接工作）；
   - `110000 <= server_version_num < 120000`（PG 11）：省略 `a.attgenerated`（以空串常量替代），标记 `supports_generated_columns = false`；
   - `100000 <= server_version_num < 110000`（PG 10）：同时省略 `ix.indnkeyatts`（回退用 `ix.indnatts`），标记 `supports_include_indexes = false`；
   - `< 100000` 或未知 PG 衍生库：回退到标准 `information_schema` 只读采集，并将 `CapabilityMatrix` 自动置为 `Tier3ReadOnlyFallback`。
   - **PG 18+ 前瞻适配**：对 `server_version_num >= 180000` 的新特性（如虚拟生成列 `attgenerated = 'v'`），将其与存储生成列 `'s'` 统一识别为不可直接覆盖的生成列并归入 `UncoveredSchemaList`，防止行级编辑误写。

### 3.4 本地 SQLite 不可变迁移（`V006`）与序列化兼容

遵守 `docs/agents/rust-engine.md` 的不可变迁移与升级前自动备份规则：

1. 新增迁移文件 `engine/crates/runtime/migrations/V006__multi_engine_dialect.sql`：
   - 升级前由 `storage` 自动备份既有 SQLite 文件（`*.v5.bak`，权限 `0600`）；
   - 使用 SQLite 标准 12 步表重建流程移除 `connection_profiles`、`schema_snapshots`、`saved_queries` 上的 `CHECK (dialect IN ('mysql84', 'postgres17'))` 硬编码限制，改为非空校验 `CHECK (length(trim(dialect)) > 0)`（合法值由 Rust 引擎强类型校验，彻底消除未来每加一个数据库就要重建 SQLite 表的维护负担）；
   - 同步将存量数据归一化：`'mysql84' -> 'mysql'`、`'postgres17' -> 'postgres'`；
   - 重建索引并执行 `PRAGMA foreign_key_check` 校验完整性。
2. **`SanitizedProfileBundle` 导入导出兼容**：
   - `schema_v` 升级为 `2`（导出写入 `"mysql"` / `"postgres"`）；
   - 通过 `#[serde(alias = "MySql84")]` / `#[serde(alias = "Postgres17")]` 保证 1.0 导出的 `schema_v = 1` 配置文件可无缝导入。
3. **UniFFI 契约演进**：
   - `FfiEngineKind` 替代 `FfiDialect`；`FfiCapabilityMatrix` 新增 `support_tier: FfiSupportTier`、`server_flavor: String`、`degraded_reasons: Vec<String>`，并保留 `baseline_verified: bool` 字段降低 Swift 侧改造风险。

### 3.5 macOS 原生界面适配（遵守 `DESIGN.md`）

- **连接配置表单**：引擎选择器改为显示通用家族名称（`MySQL`、`PostgreSQL`），不再在创建表单写死 `8.4` / `17`；连接测试成功后在结果卡片展示探测到的真实版本与支持档位（如 `MySQL 8.0.40 · 已验证基线` 或 `MySQL 5.7.44 · 兼容降级`）。
- **非基线版本透明提示**：当 `support_tier != Tier1Verified` 时，在工作区副栏/状态区使用 [DESIGN.md](file:///Users/hanbd/Code/project-tableray/TableRay/DESIGN.md) 定义的语义色分级透明度胶囊展示「兼容模式」与具体受限项；禁用按钮悬浮/点击展示引擎返回的 `CapabilityLevel::Unavailable { reason }`。
- **消除 Swift 侧方言语法拼接**：将 [TableChangePreviewSupport.swift](file:///Users/hanbd/Code/project-tableray/TableRay/apps/macos/Packages/TableRayApp/Sources/TableRayApp/DataGrid/TableChangePreviewSupport.swift) 中的标识符引号与字节字面量拼接下沉到 Rust `DialectSyntax` / `DialectSqlDumpEmitter`，确保 Swift 壳层零方言语法规则重复实现。

### 3.6 阶段一验收矩阵

| 验收项 | Docker 测试镜像 | 验证重点 |
|---|---|---|
| MySQL 基线与多版本 | `mysql:5.7.44`、`mysql:8.0.40`、`mysql:8.4.4`、`mysql:9.1` | 握手识别、`ReadOnlyGuard`（`tx_read_only` vs `transaction_read_only`）、目录快照不报缺列、5.7 降级标记准确 |
| PostgreSQL 基线与多版本 | `postgres:12`、`postgres:14`、`postgres:16`、`postgres:17.2` | `server_version_num` 路由、生成列与 `INCLUDE` 索引解析、Extended Query 解码、取消代次 |
| 存储升级回归 | 冻结 `V005` 样本库 | 自动备份、`V006` 迁移零数据丢失、`schema_v=1` 配置导入兼容 |
| 架构门禁 | `./scripts/check.sh` | `tableray-runtime` 零 `EngineKind` 硬编码分支、Crate DAG 与 UniFFI 绑定同步 |

---

## 4. 阶段二：按 ROI 梯度扩展原生引擎（嵌入式 → 同协议衍生 → 独立协议）

阶段二细分为 **2A / 2B / 2C** 三个可独立发布的子里程碑，每个引擎对应独立 `CLOSED` crate，严格受 [scripts/check-boundaries.sh](file:///Users/hanbd/Code/project-tableray/TableRay/scripts/check-boundaries.sh) 守卫。

### 4.1 前置基础：`ConnectionEndpoint` 多态化与安全边界

为同时承载 TCP 网络库、本地文件库与 HTTP 云库，在 `tableray-domain` 与 `V007` 迁移中引入强类型端点模型（对既有 TCP 连接完全兼容）：

```rust
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ConnectionEndpoint {
    Tcp {
        host: String,
        port: u16,
        username: String,
        tls_policy: TlsPolicy,
        ssh_policy: SshPolicy,
        credential_ref: Option<String>,
    },
    LocalFile {
        /// 规范化后的绝对路径（禁止隐式相对路径）
        file_path: String,
        open_read_only: bool,
        create_if_missing: bool,
        /// SQLite WAL / busy_timeout 等安全选项
        busy_timeout_ms: u32,
    },
    CloudHttp {
        endpoint_url: String,
        username: Option<String>,
        tls_policy: TlsPolicy,
        credential_ref: Option<String>,
        /// 附加路由属性（如 ClickHouse database、LibSQL auth_token 槽位）
        extra_params: BTreeMap<String, String>,
    },
}
```

- **`ObjectIdentity` 与 `account_context` 约定**：
  - `LocalFile`：`account_context = format!("local_file:{}", canonical_path_hash_or_basename)`，`database = "main"`（支持 `ATTACH` 时映射到附着库名），`schema = None`。
  - `CloudHttp`：`account_context = format!("{}@{}", user_or_token_id, endpoint_host)`。
  - **路径变更即视为身份变更**：修改 `file_path` / `endpoint_url` 必须递增 `config_revision` 并作废旧草稿与计划。
- **macOS 文件访问与安全边界**：
  - Swift 侧通过 `NSOpenPanel` 获取用户显式选中的 `.sqlite` / `.db` / `.duckdb` 路径后传递给 Rust；严禁 Rust 静默扫描用户目录或个人数据库文件。

### 4.2 子阶段 2A：本地嵌入式引擎（SQLite / DuckDB / LibSQL）

> **ROI 最高**：零网络部署、开发者刚需、无 TLS/SSH 复杂度，且 `rusqlite` 已在仓库依赖白名单中。

| 维度 | `tableray-sqlite`（首发 Tier 1） | `tableray-duckdb`（Tier 2 起步） | `tableray-libsql`（Tier 2） |
|---|---|---|---|
| **底层 Crate** | `rusqlite`（`bundled`，MIT）+ 独立专用阻塞工作线程（避免阻塞 Tokio executor） | `duckdb`（`bundled`，MIT）+ 独立阻塞线程 | `libsql`（MIT）或自研轻量 Hrana HTTP 客户端 |
| **类型与 `TypedValue` 映射** | 动态类型亲和性 + 严格按存储类（`Null`/`Integer`/`Real`/`Text`/`Blob`）保留原始值，不强转 | 映射 `HUGEINT` / `DECIMAL` / `TIMESTAMP_NS` / `LIST` / `STRUCT`（复杂嵌套类型以只读规范 JSON/原始表示呈现，防误写） | 与 SQLite 同源 |
| **会话隔离与取消** | `Browse`/`Query`/`Apply` 各自持有独立连接句柄；启用 `PRAGMA foreign_keys = ON`（可显式展示）；`DriverCancelHandle` 封装 `rusqlite::InterruptHandle`（原语级中断！） | 同一文件单进程内共享 `Connection::try_clone()`（遵守 DuckDB 单进程读写锁语义）；通过 `interrupt()` 取消 | 本地文件走 SQLite 中断；远端 Hrana 走 HTTP 取消令牌 |
| **行级并发复核（ADR-0001）** | 独立 `Apply` 连接执行 `BEGIN IMMEDIATE`（获取写锁，等价于行锁序列化）→ 按主键/`rowid` 回读全已加载非生成列 → 精确比对 `TypedValue` → `UPDATE`/`DELETE` → `COMMIT` | OLAP 场景为主，首版 `row_edit` 仅在显式主键单表开启或默认 `ReadOnly`，避免大列存块重写风险 | 远端 Hrana 若不支持显式交互式锁事务则降级 `ReadOnly` |
| **单表 DDL 与结构快照** | 解析 `sqlite_master` + `PRAGMA table_xinfo` / `index_list` / `index_xinfo` / `foreign_key_list`；SQLite 不支持原位修改列类型/约束，涉及表重建的变更先标记为 `PlanOnly` 或明确高风险 12 步重建预览 | 查询 `duckdb_tables()` / `duckdb_columns()` / `duckdb_constraints()`，首版单表 DDL 设为 `PlanOnly` | 复用 `tableray-sqlite` 元数据模型 |
| **`ReadOnlyGuard` 纵深防御** | 打开连接使用 `SQLITE_OPEN_READ_ONLY` + `PRAGMA query_only = ON` | 打开连接使用 `AccessMode::ReadOnly` | 服务端/客户端双重只读校验 |

### 4.3 子阶段 2B：同协议衍生库（MariaDB / CockroachDB / Amazon Redshift）

> **核心工程原则：抽离共享协议层，严禁复制粘贴整套驱动 crate！**

#### 共享协议层拆分（避免双份代码漂移）

```mermaid
flowchart TB
    DOM["tableray-domain (OPEN)"]
    TR["tableray-transport (CLOSED)"]

    MYSQL_CORE["tableray-mysql-core\n(mysql_async 连接/流式解码/取消/Apply)"]
    PG_CORE["tableray-pg-core\n(tokio-postgres 连接/Extended Query/解码/取消)"]

    MYSQL["tableray-mysql\n(MySQL 5.7~9.x Catalog + DDL + Dump)"]
    MARIADB["tableray-mariadb\n(MariaDB 10.6~11.x Catalog + DDL + Dump)"]
    PG["tableray-postgres\n(PG 12~18 Catalog + DDL + Dump)"]
    CRDB["tableray-cockroach\n(CockroachDB Catalog + 事务重试提示)"]
    RS["tableray-redshift\n(Redshift SVV Catalog + 只读/查询)"]

    MYSQL_CORE --> DOM
    MYSQL_CORE --> TR
    PG_CORE --> DOM
    PG_CORE --> TR

    MYSQL --> MYSQL_CORE
    MARIADB --> MYSQL_CORE
    PG --> PG_CORE
    CRDB --> PG_CORE
    RS --> PG_CORE
```

> **实现轻量化提示**：在衍生库差异尚小时，也可以先在 `tableray-mysql` / `tableray-postgres` 内部通过 `pub(crate) trait CatalogAdapter` 做同 crate 策略分派；待代码体量超过约 1,500 行或需要独立编译 feature 时，再物理拆分为 `tableray-mariadb` / `tableray-cockroach` / `tableray-redshift`。

#### 各衍生库关键差异与降级契约

| 衍生库 | 协议复用 | 核心目录与语义差异 | 默认支持档位与降级策略 |
|---|---|---|---|
| **MariaDB (10.6 / 10.11 / 11.4)** | MySQL 线协议 | 无 `@@GLOBAL.server_uuid`；`JSON` 实质为 `LONGTEXT` + `CHECK (json_valid(...))`；支持独立 `SEQUENCE` 与 `UUID` 原生类型；`STATISTICS` 无 `EXPRESSION`/`IS_VISIBLE` | **Tier 1/2**：行编辑、导出导入完整支持；`SEQUENCE` / 系统版本表归入 `UncoveredSchemaList` |
| **CockroachDB (23.x / 24.x)** | PG v3 线协议 | `version()` 含 `CockroachDB`；部分 `pg_catalog` 字段缺失或性能差，需结合 `crdb_internal`；分布式序列化冲突（`SQLSTATE 40001`）需显式分类为可安全重检错误（仍遵守不自动重放原则） | **Tier 2**：查询/浏览/行编辑支持；DDL 与跨环境比较默认 `PlanOnly` |
| **Amazon Redshift** | PG v3 线协议 | 基于老旧 PG 8.x 改造，无 `attgenerated`/`attidentity`/`indnkeyatts`/`relrowsecurity`；不支持行级 `SELECT ... FOR UPDATE`；元数据需查 `SVV_TABLES` / `SVV_COLUMNS` / `PG_TABLE_DEF` | **Tier 2（分析型只读优先）**：`browse_data` / `execute_query` / `export_data` 完整可用；`row_edit` 固定降级 `ReadOnly`，`single_table_ddl` 与 `cross_env_compare` 固定 `Unavailable`/`PlanOnly` |

### 4.4 子阶段 2C：高价值独立协议 / HTTP 分析库（ClickHouse / SQL Server）

#### 1. `tableray-clickhouse`（HTTP + 原生列式/流式协议）
- **驱动选型**：基于 `reqwest`（`rustls-tls`，与 `tableray-transport` 共享四档 `ServerCertVerifier`）封装轻量 ClickHouse HTTP 客户端（或 `clickhouse` crate，MIT/Apache-2.0），优先采用 `JSONCompactEachRowWithNamesAndTypes` 或 `RowBinaryWithNamesAndTypes` 流式读取，实现恒定内存背压批次（512 行 / 1 MiB）。
- **取消机制**：每次查询携带确定性 `query_id = format!("tr_{}_{}", session_gen, run_id)`，取消时向服务端发送 `KILL QUERY WHERE query_id = '...' SYNC`。
- **类型与安全契约**：完整保留 `Int128`/`Int256`/`UInt64`/`Decimal256`/`DateTime64(9)`/`LowCardinality`/`Nullable`/`Array`/`Map` 的原始精度；因 ClickHouse 为 OLAP 引擎、无传统 OLTP 行锁与原地更新语义，`CapabilityMatrix` 默认 `row_edit = ReadOnly`（禁止伪装行编辑去下发高成本 `ALTER TABLE ... UPDATE` mutation），仅开放查询、浏览、批量流式导入与导出。

#### 2. `tableray-mssql`（Microsoft SQL Server，TDS 协议）
- **驱动选型**：`tiberius`（MIT/Apache-2.0）+ `tokio-util` + 复用 `tableray-transport` 的 `rustls` TLS 校验与 OpenSSH 隧道（注意禁用不安全的旧 TLS 降级）。
- **命名空间与 `ObjectIdentity`**：天然契合 TableRay 现有的三层模型 `database.schema.table`（默认 `schema = Some("dbo")`），与 PostgreSQL 共享对象树 UI 逻辑！
- **并发复核与事务**：`Apply` 会话使用 `SET TRANSACTION ISOLATION LEVEL READ COMMITTED; BEGIN TRAN;` + `SELECT ... WITH (UPDLOCK, ROWLOCK) WHERE <pk>` 实现与 ADR-0001 等价的行级锁定回读与精确 `TypedValue` 比对。
- **元数据内省**：直查 `sys.tables`、`sys.schemas`、`sys.columns`、`sys.types`、`sys.indexes`、`sys.index_columns`、`sys.foreign_keys`、`sys.check_constraints`，原生覆盖 SQL Server 2017 / 2019 / 2022。
- **取消机制**：利用 TDS Attention Packet 或独立控制连接执行 `KILL <@@SPID>`（核验 `@@SERVERNAME` 与 `session_gen`）。

---

## 5. 阶段三：通用长尾桥接（ADBC / ODBC）与非关系型边界治理

### 5.1 为什么不手写 20 个冷门驱动：ADBC 优先 + ODBC 兜底

面对 Snowflake、BigQuery、IBM Db2、Oracle、SAP HANA、Databricks SQL、Amazon Athena 等长尾企业与数仓系统，自行维护十余套专有二进制/云认证 SDK 会彻底拖垮客户端团队。业界 Rust 客户端的演进最佳实践是**标准化通用桥接**：

| 维度 | **Apache Arrow ADBC**（首选主线） | **ODBC (`odbc-api` + `unixODBC`)**（传统企业兜底） |
|---|---|---|
| **数据流模型** | **Arrow 列式批次流（C Data Interface）**，零拷贝直接切分为 TableRay 512 行/1 MiB `TypedBatch` | 行式缓冲绑定，需二次转换与类型猜测 |
| **驱动生态** | Snowflake、BigQuery、PostgreSQL、SQLite、DuckDB、Flight SQL（Databricks / Dremio / ClickHouse）均有官方 Arrow ADBC 驱动 | Db2、Oracle、SAP HANA、Informix、Access、Teradata 等传统企业库覆盖最全 |
| **许可证友好度** | Apache-2.0（完全兼容 `cargo-deny`） | `odbc-api`（MIT）；动态加载用户本机安装的第三方 `.dylib`（不静态链接进 TableRay） |
| **稳定性风险** | 原生 C/Go 动态库若 segfault 会拖垮宿主进程 | 第三方 ODBC 驱动质量参差不齐，极易内存越界或崩溃 |

### 5.2 崩溃隔离与安全基线设计（防第三方驱动拖垮主进程）

吸收 DataGrip “独立驱动进程”经验，打破“单进程静态链接一切”的边界只在阶段三的可选外部驱动上做受控特例：

1. **进程隔离（Driver Worker Helper）**：
   - 阶段一、二的纯 Rust / 嵌入式主力驱动仍保留**进程内静态链接**（保持冷启动 ≤ 1.5s、零端口暴露）；
   - 阶段三加载外部 `.dylib`（ADBC / ODBC）时，由主引擎按需拉起无网络监听的本地子进程 `tableray-bridge-worker`，通过 **匿名 Unix Domain Socket / stdin-stdout 二进制帧** 通信（不暴露任何 TCP 端口，随主进程退出自动回收）。
   - 一旦外部驱动触发段错误或内存泄漏，仅该连接会话报错提示，**绝不导致 TableRay 主界面崩溃或丢失其他标签的编辑草稿**。
2. **默认 `Tier3ReadOnlyFallback` 能力封顶**：
   - 所有经 ADBC / ODBC 接入的连接，默认只开放 `browse_data`、`execute_query` 与 `export_data`；
   - `row_edit`、`single_table_ddl`、`cross_env_compare` 一律默认 `ReadOnly` / `Unavailable`，避免在缺乏事务语义和精确主键锁定的驱动上产生不可控误写。
3. **显式用户信任与安全护栏**：
   - 外部驱动路径仅允许由用户经系统文件面板显式选择或指向受控驱动目录；加载前校验文件归属与架构（`arm64`），并在 UI 明确标注「外部驱动（隔离进程运行）」。

### 5.3 非关系型数据库（Redis / MongoDB / Elasticsearch）的架构边界决策

虽然 TablePlus 将 Redis、MongoDB、Elasticsearch 放在同一张“新建连接”网格里，但从工程与用户体验看，**绝不应把非关系型引擎强行塞进关系型 `DriverSession` + `NSTableView` 契约**：

- **根本模型冲突**：
  - Redis 是 Key-Value / Hash / ZSet / Stream + TTL 内存模型，没有表、列、主键、SQL 事务和 `TableSchemaSnapshot`；
  - MongoDB / Elasticsearch 是嵌套文档 / 倒排索引模型，无固定列结构与关系型 DDL。
- **架构建议**：
  - **阶段一～三保持 TableRay 为专注“关系型 + 分析型表格数据库”的极致工具**，避免 UI 退化成拼凑式万能箱；
  - 若未来确有立项需求支持 Redis 或 MongoDB，应在 `tableray-domain` 中另立正交契约（如 `KeyValueSession` / `DocumentSession`）与专属 macOS 工作区视图，**只复用**连接中心（`ConnectionProfile`）、`EnvironmentTag` / `SafetyProfile`、Keychain 凭据、`tableray-transport`（TLS/SSH）和任务审计框架，绝不污染关系型 SPI。

---

## 6. Crate 拓扑演进与工程护栏

### 6.1 目标 Crate 依赖 DAG（由 `scripts/check-boundaries.sh` 强制校验）

```mermaid
flowchart LR
    DOM["tableray-domain (OPEN)\nEngineKind / ServerVersion / FeatureFlags\nConnectionEndpoint / CapabilityMatrix / SPI"]
    TR["tableray-transport (CLOSED)\nrustls 四档校验 / OpenSSH 隧道"]
    RT["tableray-runtime (CLOSED)\n会话 / 计划 / 比较 / 导入导出 / SQLite\n零具体驱动依赖"]

    M["tableray-mysql\n(+ MariaDB Adapter)"]
    P["tableray-postgres\n(+ Cockroach / Redshift Adapter)"]
    SL["tableray-sqlite\n(Stage 2A)"]
    DK["tableray-duckdb\n(Stage 2A, feature)"]
    CH["tableray-clickhouse\n(Stage 2C, feature)"]
    MS["tableray-mssql\n(Stage 2C, feature)"]
    BR["tableray-bridge-client\n(Stage 3, ADBC/ODBC IPC)"]

    FFI["tableray-ffi\nDriverRegistry 组装"]
    ACC["tableray-acceptance\n无界面多库回归"]

    TR --> DOM
    RT --> DOM
    M --> DOM
    M --> TR
    P --> DOM
    P --> TR
    SL --> DOM
    DK --> DOM
    CH --> DOM
    CH --> TR
    MS --> DOM
    MS --> TR
    BR --> DOM

    FFI --> RT
    FFI --> M
    FFI --> P
    FFI --> SL
    FFI --> DK
    FFI --> CH
    FFI --> MS
    FFI --> BR

    ACC --> RT
    ACC --> M
    ACC --> P
    ACC --> SL
```

### 6.2 编译体积、冷启动与许可证守卫

1. **Cargo Feature 分层装配**：
   - 默认编译启用 `engine-mysql`、`engine-postgres`、`engine-sqlite`（覆盖 80%+ 日常需求，二进制体积增量可控、冷启动仍 $\le 1.5\text{ s}$）；
   - `engine-duckdb`（C++ 静态库较大，约 20–30 MiB）、`engine-clickhouse`、`engine-mssql`、`engine-bridge` 设为独立 Cargo feature，CI 分别验证最小集与全量集构建，并跟踪应用包体积与空闲内存（$\le 180\text{ MiB}$）。
2. **`cargo-deny` 许可证预审**：
   - 严禁引入 GPL / AGPL 依赖（如 `libmysqlclient`、`mysqlclient-sys`）；
   - 阶段二推荐依赖（`rusqlite` MIT、`duckdb` MIT、`tiberius` MIT/Apache-2.0、`reqwest` MIT/Apache-2.0）与阶段三依赖（`adbc_*` Apache-2.0、`odbc-api` MIT）均符合合规白名单。
3. **CI 双轨测试分层策略**（控制执行时长与维护成本）：
   - **PR 阻断门禁（快轨道，约 3–5 分钟）**：MySQL 8.4 + PostgreSQL 17 + SQLite 内存/临时文件 + `check.sh` 全部静态守卫；
   - **Nightly / 发版门禁（全版本矩阵）**：MySQL 5.7 / 8.0 / 8.4 / 9.x + MariaDB 11.4 + PostgreSQL 12 / 14 / 16 / 17 + ClickHouse + SQL Server 容器全量集成与故障注入回归。

---

## 7. 上游文档同步清单与实施开发卡规划

按 `AGENTS.md` 权威顺序（`blueprint.md > DESIGN.md > dev-landing.md > plan-*.md > code`），**进入每个阶段的编码前，必须先完成对应的上游文档与 ADR 更新**：

### 7.1 待同步上游文档与新 ADR 清单

| 阶段 | 需同步上游文档 | 需新增 ADR |
|---|---|---|
| **阶段一** | `blueprint.md`（更新引擎范围、支持分层与降级语义）、`GLOSSARY.md`（新增「引擎家族」「支持等级」术语）、`dev-landing.md`（更新 Crate SPI 与测试矩阵） | `ADR-0014`：引擎家族与服务端版本解耦及三档能力降级契约 |
| **阶段二** | `blueprint.md`（补充本地文件端点与各引擎写入/DDL 边界）、`DESIGN.md`（补充多引擎选择网格图标与本地文件选择交互规范）、`dev-landing.md`（新增驱动 crate DAG 与 Cargo features） | `ADR-0015`：多态 `ConnectionEndpoint`（TCP / LocalFile / CloudHttp）与嵌入式库并发复核语义 |
| **阶段三** | `blueprint.md`（补充外部驱动隔离进程安全边界与非关系型边界声明）、`dev-landing.md`（新增 `tableray-bridge-worker` 运行时拓扑） | `ADR-0016`：外部 ADBC / ODBC 驱动的子进程 IPC 隔离与只读基线 |

### 7.2 建议开发卡拆解（单卡聚焦、可独立验收）

#### 阶段一（预计 5 张开发卡）
1. **`ME1-01` 领域契约与 SPI 抽离**：在 `tableray-domain` 引入 `EngineKind`、`ServerVersion`、`ServerFlavor`、`SupportTier`、`EngineFeatureFlags`、`DialectSyntax`、`DialectDdlPlanner`、`DialectSchemaNormalizer`。
2. **`ME1-02` 清零 `tableray-runtime` 方言分支**：将 `schema/plan.rs`、`transfer/export.rs`、`sql_codec.rs`、`copy_as.rs`、`lib.rs` 迁移到 SPI 注册表。
3. **`ME1-03` SQLite `V006` 迁移与兼容层**：落地不可变迁移 `V006__multi_engine_dialect.sql`、自动备份验证、`schema_v=1/2` 导出导入互操作测试。
4. **`ME1-04` MySQL & PG 多版本探测与目录路由**：实现握手探测、版本化 SQL 路由与 `CapabilityMatrix` 分层降级，补齐 MySQL 5.7/8.0/8.4/9.x 与 PG 12–17 容器验收。
5. **`ME1-05` UniFFI 与 macOS 界面同步**：刷新绑定，移除 Swift 侧方言语法拼接，更新连接表单与「兼容降级」语义提示（完成浅色/深色/提高对比度验证）。

#### 阶段二（按子阶段递增交付）
6. **`ME2-01` 多态 `ConnectionEndpoint` 与 `V007` 迁移**：扩展 `ConnectionProfile` 支持 `LocalFile` / `CloudHttp`，保持 `config_revision` 与脱敏导出契约。
7. **`ME2-02` `tableray-sqlite` 驱动与 macOS 本地文件接入**：完整交付 SQLite 浏览、查询、行级编辑（`BEGIN IMMEDIATE` 复核）、结构快照与只读护栏。
8. **`ME2-03` `tableray-duckdb` 嵌入式分析驱动**：可选 feature 交付 DuckDB 本地文件浏览、查询与导出。
9. **`ME2-04` 同协议衍生库适配器**：交付 MariaDB 10.6/11.4、CockroachDB、Amazon Redshift 变体识别、目录适配与降级验收。
10. **`ME2-05` `tableray-clickhouse` HTTP 流式驱动**：实现流式查询、取消与只读分析体验。
11. **`ME2-06` `tableray-mssql` TDS 驱动**：实现 `tiberius` + `rustls` 连接、三层命名空间浏览、行级锁定复核与取消。

#### 阶段三（按需启动）
12. **`ME3-01` `tableray-bridge-worker` 隔离进程与 IPC 协议**：建立基于本地管道/匿名 UDS 的崩溃隔离框架。
13. **`ME3-02` ADBC 列式桥接驱动**：接入 Arrow ADBC C Data Interface，零拷贝转为 `TypedBatch`（默认 `Tier3ReadOnlyFallback`）。
14. **`ME3-03` ODBC 企业兜底驱动**：接入 `odbc-api` + 用户显式驱动管理面板与架构/安全校验。

---

## 8. 风险台账与缓解措施

| 风险 | 影响 | 缓解措施 |
|---|---|---|
| 旧版本/衍生库元数据差异导致误判结构缺失，进而在跨环境比较中生成破坏性 `DROP` | 极高（数据安全红线） | 缺失目录视图或权限不足一律记入 `UncoveredSchemaList` / `SchemaPermissionGap`，并在非 Tier 1 版本禁止自动比较或显式降级为 `Unavailable` |
| 引入 DuckDB / 多驱动导致 `.app` 安装包体积与冷启动耗时超标 | 中 | 通过 Cargo feature 分层构建；阶段二起在 CI 纳入包体积与冷启动回归监控 |
| SQLite / DuckDB 文件路径权限在 macOS 下重启后失效或误写系统库 | 中高 | 仅允许 `NSOpenPanel` 显式授权路径；`ReadOnlyGuard` 使用引擎原生只读打开标志；开发/测试严禁访问个人文件 |
| 第三方 ODBC / ADBC 动态库触发段错误拖垮主进程 | 高 | 阶段三强制隔离到 `tableray-bridge-worker` 子进程，主进程永不 `dlopen` 外部驱动 |
| Swift 侧与 Rust 侧重复维护多引擎方言逻辑导致行为漂移 | 中 | 阶段一彻底将语法引号、字面量格式化与能力判断收敛至 Rust SPI，Swift 仅消费结果 |
