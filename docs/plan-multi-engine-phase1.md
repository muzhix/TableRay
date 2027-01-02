# TableRay 多引擎演进阶段一详细技术方案与实施计划（plan-multi-engine-phase1.md）

> **阶段一（`ME1`）· 方言与版本解耦 + MySQL / PostgreSQL 多版本与分层安全降级**：在不引入新增第三方数据库驱动的前提下，彻底重构 `tableray-domain` 领域契约与无 I/O SPI，清零 `tableray-runtime` 全部方言硬编码分支，完成本地 SQLite `V006` 不可变迁移与 `schema_v=1/2` 配置兼容，改造 `tableray-mysql` 与 `tableray-postgres` 实现版本探测、目录 SQL 路由与三档 `SupportTier` 分层安全降级，并同步收敛 UniFFI 边界与 macOS 原生界面——使既有双驱动稳定覆盖 **MySQL 5.7 / 8.0 / 8.4 / 9.x** 与 **PostgreSQL 12–18**，为阶段二零侵入接入 SQLite / DuckDB / 衍生库 / ClickHouse / SQL Server 铺平架构底座。

| 元信息 | 内容 |
|---|---|
| **阶段编号** | `ME1`（多引擎演进阶段一 · 解耦与多版本） |
| **文档版本** | `Plan ME1 V1.1`（已完成 `/grill-with-docs` 两轮设计评审并同步 `GLOSSARY.md` 与 `ADR-0014`） |
| **编制日期** | `2027-01-02` |
| **权威层级** | `blueprint.md > DESIGN.md > dev-landing.md > plan-*.md > code`（实施代码前须先完成 `ME1-00` 剩余上游文档同步） |
| **上游路线图** | [multi-engine-evolution-roadmap.md](multi-engine-evolution-roadmap.md)（§2、§3、§6、§7） |
| **依据权威文档** | [blueprint.md](../blueprint.md) · [DESIGN.md](../DESIGN.md) · [dev-landing.md](../dev-landing.md) · [GLOSSARY.md](../GLOSSARY.md) · [AGENTS.md](../AGENTS.md) |
| **协作指南** | [rust-engine.md](agents/rust-engine.md) · [macos-app.md](agents/macos-app.md) · [verification.md](agents/verification.md) |
| **关联 ADR** | [ADR-0001](adr/0001-row-level-loaded-column-conflict-verification.md) · [ADR-0002](adr/0002-verification-items-and-object-write-gating.md) · [ADR-0003](adr/0003-uniffi-pull-event-stream-and-opaque-batch-payload.md) · [ADR-0004](adr/0004-thin-xcodeproj-with-local-swiftpm-app-package.md) · [ADR-0007](adr/0007-mysql-8-4-driver-and-tls-verification.md) · [ADR-0008](adr/0008-postgres-17-driver-and-extended-query.md) · [ADR-0012](adr/0012-schema-compare-spi-and-plan-only-boundary.md) · [ADR-0013](adr/0013-dialect-sql-dump-and-export-codecs.md) · [ADR-0014](adr/0014-engine-kind-version-decoupling-and-tiered-degradation.md) |
| **参考工时** | `65～105 h`（单人 + AI 协作口径，不含阶段二新驱动引入） |
| **阶段状态** | `ME1-00 已完成（GLOSSARY.md、ADR-0014、blueprint.md、DESIGN.md、dev-landing.md 全部同步完毕）；可启动 ME1-01 领域契约与 SPI 编码` |

> 本文档受 [AGENTS.md](../AGENTS.md) 约束，既是阶段一的详细工程技术方案，也是本阶段的动态执行台账；每完成一张开发卡，须在第 7 节原位更新完成状态、实测证据、验收文档链接与阻断项。

---

## 1. 阶段定位、现状代码审计与范围边界

### 1.1 核心目标与交付价值

1. **打破“引擎家族 = 固定版本号”的模型焊死**：将 `Dialect { MySql84, Postgres17 }` 演进为稳定的引擎家族枚举 `EngineKind` + 运行时探测的 `ServerVersion` / `ServerFlavor` + 细粒度 `EngineFeatureFlags` + 三档 `SupportTier`。
2. **彻底清空 `tableray-runtime` 方言硬编码并由 CI 永久锁死**：沿用 [ADR-0012](adr/0012-schema-compare-spi-and-plan-only-boundary.md) 与 [ADR-0013](adr/0013-dialect-sql-dump-and-export-codecs.md) 的纯同步 SPI 模式，补齐 `DialectSyntax` 与 `DialectDdlPlanner` 两大无 I/O SPI，并将全部适配器收口为统一注册表；同步在 `scripts/check-boundaries.sh` 增加静态阻断守卫。
3. **双引擎平滑覆盖多版本并严守安全降级**：让 `tableray-mysql` 稳定支持 **MySQL 5.7 / 8.0 / 8.4 / 9.x**（并安全识别 MariaDB 等变体不崩溃），让 `tableray-postgres` 稳定支持 **PostgreSQL 12–18**（含 PG 18 虚拟生成列与旧版目录兼容回退）；一切不支持能力通过 `CapabilityMatrix` 显式降级为 `ReadOnly` / `PlanOnly` / `Unavailable` 并附原因。
4. **存储与配置零损升级**：通过不可变 `V006` SQLite 迁移移除旧 `CHECK` 枚举锁死，保障已有 `V001–V005` 本地数据、关联外键子表与 `schema_v=1` 无密码连接清单无缝升级。
5. **消除 macOS 壳层方言语法重复**：将 `TableChangePreviewSupport.swift` 中的手工引号与字节字面量拼接下沉到 Rust 引擎，更新连接表单与「兼容降级」视觉表达（全面遵守 `DESIGN.md §2.2 & §3.1` 明暗/高对比度实时切换红线）。

### 1.2 现状代码耦合实盘审计清单

经逐文件扫描当前仓库（`engine/crates/`、`apps/macos/`、`scripts/`），除路线图 §2 提及的核心项外，阶段一须精准消解的全部耦合点汇总如下：

| 层次 | 实盘文件与位置 | 当前耦合内容 | 阶段一解耦落点 |
|---|---|---|---|
| **Domain** | [domain/src/identity.rs](../engine/crates/domain/src/identity.rs#L27-L40) | `enum Dialect { MySql84, Postgres17 }` 将版本号焊死在枚举变体 | 替换为 `EngineKind { MySql, Postgres }`（带 `serde(alias)` 兼容旧 JSON） |
| **Domain** | [domain/src/capability.rs](../engine/crates/domain/src/capability.rs#L6-L62) | 仅有二值 `baseline_verified: bool`，缺少版本结构体、变体与降级原因列表 | 扩展 `ServerFlavor`、`ServerVersion`、`SupportTier`、`EngineFeatureFlags`、`degraded_reasons`，保留 `baseline_verified` 派生字段 |
| **Domain** | [domain/src/sql_lexer.rs](../engine/crates/domain/src/sql_lexer.rs#L189-L412) | 词法切分直接 `match Dialect::MySql84 / Postgres17`（`#` 注释、反引号、`$$`、嵌套注释、`\` 元命令） | 抽离纯配置 `SqlLexerProfile`，由 `DialectSyntax::lexer_profile()` 提供，`split_sql_statements` 按 profile 运行 |
| **Domain** | [domain/src/compare.rs](../engine/crates/domain/src/compare.rs#L772-L908) | `validate_compare_compatibility` 写死 `(8, 4)` / `(17, 0)`；`format_column_default_clause` 与 `compute_database_schema_digest` 直接匹配旧枚举 | 升级版本兼容门控支持多版本同主次比较与 `SupportTier` 约束；保留黄金快照摘要确定性兼容策略 |
| **Domain** | [domain/src/export.rs](../engine/crates/domain/src/export.rs#L145) | `quick_dump` 写死 `dialect == Dialect::MySql84` 决定 `disable_foreign_key_checks` | 收口至 `DialectSqlDumpEmitter::default_disable_foreign_key_checks()` 或 `EngineKind` 元数据 |
| **Runtime (1)** | [runtime/src/schema/plan.rs](../engine/crates/runtime/src/schema/plan.rs#L174-L1396) | 约 30+ 处 `match Dialect`，包含 MySQL/PG 建表、改列、索引、`CONCURRENTLY`、注释与事务提示 | 迁出为 `DialectDdlPlanner` SPI，由 `tableray-mysql` 与 `tableray-postgres` 各自实现 |
| **Runtime (2)** | [runtime/src/schema/apply.rs](../engine/crates/runtime/src/schema/apply.rs#L167), [L288-L296](../engine/crates/runtime/src/schema/apply.rs#L288-L296) | 写死 PG 走事务 DDL + 非事务 `CONCURRENTLY` 分段；读回失败兜底写死 `DialectTableMeta` 构造 | 改查 `DialectDdlPlanner::supports_transactional_ddl()` 与 `DialectSyntax::empty_table_meta_fallback()` |
| **Runtime (3)** | [runtime/src/schema/compare.rs](../engine/crates/runtime/src/schema/compare.rs#L41) | `match_by_table_name_only` 假设仅 MySQL 无 schema 命名空间 | 改查 `!syntax.uses_schema_namespace()` |
| **Runtime (4)** | [runtime/src/grid/plan.rs](../engine/crates/runtime/src/grid/plan.rs#L403-L545) | 写死引号、全限定表名、参数占位符（`?` vs `$1`）与空 `INSERT` 语法 | 改查 `DialectSyntax` SPI，并同步在 Rust 侧生成 `RowChangePlan.readable_preview_sql` |
| **Runtime (5)** | [runtime/src/session/mod.rs](../engine/crates/runtime/src/session/mod.rs#L1226) | 切库重连判断写死 `connect_template.dialect == Dialect::Postgres17` | 改查 `DriverDescriptor::requires_reconnect_on_database_switch` |
| **Runtime (6)** | [runtime/src/transfer/export.rs](../engine/crates/runtime/src/transfer/export.rs#L168-L1752) | 写死默认 `"public"`、`DROP TABLE ... CASCADE`、`LIKE`/`ILIKE`、引号与显示名 | 改查 `DialectSyntax` 与 `DialectSqlDumpEmitter` |
| **Runtime (7)** | [runtime/src/transfer/sql_codec.rs](../engine/crates/runtime/src/transfer/sql_codec.rs#L285-L603) & [copy_as.rs](../engine/crates/runtime/src/transfer/copy_as.rs#L99) | 写死显示名、`wrap_mysql_table_data_tx` 及默认 schema `"public"` | 改查 `DialectSyntax` 与 `DialectSqlDumpEmitter::wraps_table_data_in_tx()` |
| **Runtime (8)** | [runtime/src/lib.rs](../engine/crates/runtime/src/lib.rs#L95-L184), [L1515](../engine/crates/runtime/src/lib.rs#L1515) | `CoreEngineFacade` 持有散落的多组 `HashMap<Dialect, ...>`；`list_profile_tables` 写死 PG schema 聚合 | 统一收口为 `DialectAdapterRegistry`；schema 聚合改查 `syntax.uses_schema_namespace()` |
| **Runtime (9)** | [runtime/src/storage/mod.rs](../engine/crates/runtime/src/storage/mod.rs#L1407-L1503) & [m5.rs](../engine/crates/runtime/src/storage/m5.rs#L18-L19) | SQLite 字符串仅映射 `"mysql84"` / `"postgres17"` | 统一调用 `EngineKind::as_slug()` 与 `EngineKind::from_slug_compat()` |
| **Runtime (10)** | [runtime/src/connection/mod.rs](../engine/crates/runtime/src/connection/mod.rs#L84-L120) | 无密码清单导出写死 `schema_v = 1`，导入硬拒绝非 `1` 版本 | 导出升级为 `schema_v = 2`，导入兼容 `schema_v ∈ {1, 2}` |
| **SQLite** | [V001__init.sql](../engine/crates/runtime/migrations/V001__init.sql#L10), [L40](../engine/crates/runtime/migrations/V001__init.sql#L40) & [V002](../engine/crates/runtime/migrations/V002__sidebar_queries_and_history_enrichment.sql#L7) | 3 张表 `CHECK (dialect IN ('mysql84', 'postgres17'[, 'any']))` 锁死旧值，且 `connection_profiles` 被 3 张子表 `ON DELETE CASCADE` 外键引用 | 追加不可变 `V006__multi_engine_dialect.sql`，在事务外暂关 FK 校验后按 SQLite 12 步安全重建并归一化存量数据 |
| **MySQL 驱动** | [mysql/src/session.rs](../engine/crates/mysql/src/session.rs#L313), [L331](../engine/crates/mysql/src/session.rs#L331) · [metadata.rs](../engine/crates/mysql/src/metadata.rs#L25), [L248](../engine/crates/mysql/src/metadata.rs#L248) · [schema.rs](../engine/crates/mysql/src/schema.rs#L200-L201), [L344](../engine/crates/mysql/src/schema.rs#L344), [L739-L746](../engine/crates/mysql/src/schema.rs#L739-L746), [L913-L922](../engine/crates/mysql/src/schema.rs#L913-L922) | 握手直查 `@@GLOBAL.server_uuid`；3 处直查 `@@SESSION.transaction_read_only`；单表与批量目录查询直查 `STATISTICS.EXPRESSION`/`IS_VISIBLE` 与 `CHECK_CONSTRAINTS`；`baseline_verified` 仅判 `starts_with("8.4.")` | 握手探测并缓存 `ServerVersion` / `ServerFlavor` / `EngineFeatureFlags`；系统变量与目录 SQL 全面按特性位路由 |
| **PG 驱动** | [postgres/src/session.rs](../engine/crates/postgres/src/session.rs#L302) · [metadata.rs](../engine/crates/postgres/src/metadata.rs#L25-L33), [L326-L327](../engine/crates/postgres/src/metadata.rs#L326-L327) · [schema.rs](../engine/crates/postgres/src/schema.rs#L58), [L122-L123](../engine/crates/postgres/src/schema.rs#L122-L123), [L157](../engine/crates/postgres/src/schema.rs#L157), [L201](../engine/crates/postgres/src/schema.rs#L201), [L874](../engine/crates/postgres/src/schema.rs#L874), [L1020-L1021](../engine/crates/postgres/src/schema.rs#L1020-L1021), [L1057](../engine/crates/postgres/src/schema.rs#L1057) | 未在握手探测 `server_version_num` 与 `version()`；`schema.rs` 仅判 `attgenerated == "s"`（**PG 18 虚拟生成列为 `'v'` 会漏判**）；未对 `<12` / `<11` / `<10` / 非官方衍生库做目录列兼容与降级 | 握手单次查询 `server_version_num` 与 `version()` 并缓存；修复 PG 18 `'v'` 虚拟生成列识别；按版本阈值路由 `pg_catalog` 并提供 `information_schema` 只读回退 |
| **FFI & Swift** | [ffi/src/lib.rs](../engine/crates/ffi/src/lib.rs#L34-L37) · [TableChangePreviewSupport.swift](../apps/macos/Packages/TableRayApp/Sources/TableRayApp/DataGrid/TableChangePreviewSupport.swift#L117-L167) · [ConnectionFormView.swift](../apps/macos/Packages/TableRayApp/Sources/TableRayApp/ConnectionCenter/ConnectionFormView.swift#L129-L176) · [ConnectedWorkspaceController+ExportDump.swift](../apps/macos/Packages/TableRayApp/Sources/TableRayApp/Services/ConnectedWorkspaceController+ExportDump.swift#L142) · [ConnectedWorkspaceController+M4.swift](../apps/macos/Packages/TableRayApp/Sources/TableRayApp/Services/ConnectedWorkspaceController+M4.swift#L50) | `FfiDialect` / `AppDialect` 写死版本号；Swift 侧手工拼接引号与字节字面量；多处直接 `profile.dialect == .postgres17` 判断是否有 schema；缺少兼容降级胶囊 UI | 升级为 `FfiEngineKind` / `AppEngineKind`；Swift 直接消费 Rust `readablePreviewSql` 与 `AppDriverDescriptor`；按 `DESIGN.md` 落地兼容模式胶囊与禁用原因提示 |

### 1.3 严格范围边界（严防阶段膨胀）

| 阶段一必交付（Do） | 阶段一明确不做（Don't，留待阶段二 / 三） |
|---|---|
| `EngineKind` + `ServerVersion` + `ServerFlavor` + `SupportTier` + `EngineFeatureFlags` 全链路领域模型升级 | 引入 `ConnectionEndpoint` 多态端点（`LocalFile` / `CloudHttp`）与 `V007` 迁移（属阶段二 `ME2-01`） |
| 补齐 `DialectSyntax` 与 `DialectDdlPlanner` 纯无 I/O SPI，统一 `DialectAdapterRegistry`，实现 `tableray-runtime` 零方言分支 + CI 阻断守卫 | 新增 SQLite、DuckDB、LibSQL、ClickHouse、SQL Server 或 ADBC/ODBC 驱动 crate（属阶段二 / 三） |
| `V006__multi_engine_dialect.sql` 不可变迁移（安全处理 FK 级联）+ `seed_v5.sql` 实盘升级测试 + `schema_v=1/2` 配置清单互操作 | 完整交付 MariaDB 专属 DDL（如 `SEQUENCE` / 系统版本表）或 CockroachDB / Redshift 专属目录适配器（阶段一仅确保握手识别与安全降级不崩溃，专属适配留待 `ME2-04`） |
| MySQL `5.7 / 8.0 / 8.4 / 9.x` 与 PostgreSQL `12–18` 握手探测、目录 SQL 路由、PG 18 虚拟生成列防护与三档 `CapabilityMatrix` 降级 | 放开跨异构引擎比较（MySQL ↔ PG）或跨主次版本自动结构比较（如 MySQL 8.0 ↔ 8.4、PG 16 ↔ 17，继续硬拒绝） |
| UniFFI 刷新、`TableChangePreviewSupport.swift` 去重、连接表单与兼容降级 UI（含浅色/深色/提高对比度实时切换验收） | 修改 macOS 窗口拓扑或重构多引擎网格选择器（阶段一仍为 MySQL / PostgreSQL 双选项，多引擎图标网格留待阶段二 `DESIGN.md` 更新） |
| 多版本 Docker 容器验收脚本 `scripts/test-dbs-matrix.sh` 与 `tableray-acceptance --suite me1` 回归套件 | 改动既有 PR 快轨 `scripts/dev-dbs.sh` 默认镜像（保持 `mysql:8.4.4` + `postgres:17.2` 秒级稳定） |

### 1.4 不可突破的全局硬护栏复核

1. **原始 `TypedValue` 保真**：阶段一所有多版本适配与行预览 SQL 下沉仅基于原始 `TypedValue` 编码，绝不由 UI 显示文本反推。
2. **完整 `ObjectIdentity` 与修订号绑定**：`EngineKind` 升级后 `ObjectIdentity` 结构与 `config_revision` / `snapshot_revision` 校验语义保持零削弱。
3. **写前落盘与待核实门控（ADR-0002）**：未知提交仍 100% 落盘持久化 `VerificationItem`，不自动重放。
4. **7-Crate 单向无环 DAG 零新增违规**：阶段一**不新增 crate**，`tableray-domain` 维持零 `tokio` / 零 I/O，`tableray-runtime` 维持仅依赖 `tableray-domain`，且进一步由 CI 阻断 `runtime` 内部匹配具体 `EngineKind` 变体。
5. **测试数据与外观红线**：全部多版本集成仅用本地 Docker 临时容器与 `fixtures/` 合成样本；全部 macOS 界面变更严格遵守 `DESIGN.md §2.2 & §3.1`（四层高程、分级语义透明度、`interactiveAccent` 解耦、AppKit 外观重绘、WCAG AA 对比度）。

---

## 2. 总体架构与执行拓扑

### 2.1 解耦后 7-Crate 架构与 SPI 装配全景

阶段一严格维持仓库现有 7-crate 拓扑，通过 `tableray-domain` 的 5 个纯无 I/O SPI trait + `DialectAdapterRegistry` 完成全链路解耦：

```mermaid
flowchart TB
    subgraph Swift["macOS 原生壳层 (TableRayApp SwiftPM)"]
        UI["ConnectionFormView / WorkspaceToolbar / DataGrid / SchemaCompare\n仅消费 AppEngineKind + CapabilityMatrix + readablePreviewSql\n明暗 / 提高对比度实时自适应"]
        EC["Services/EngineClient* (唯一 import TableRayBridge)"]
    end

    subgraph FFI["组装层 (tableray-ffi / tableray-acceptance)"]
        REG["DialectAdapterRegistry::register_engine(...)\n注入 Driver + Syntax + DdlPlanner + Normalizer + SqlEmitter + DumpEmitter"]
    end

    subgraph RT["tableray-runtime (CLOSED · 零 EngineKind 分支)"]
        FAC["CoreEngineFacade"]
        MODS["grid/plan · schema/plan · schema/apply · schema/compare\ntransfer/export · transfer/sql_codec · transfer/copy_as · session"]
        STO["storage (V006 不可变迁移 · as_slug/from_slug_compat · schema_v=1/2)"]
    end

    subgraph DOM["tableray-domain (OPEN · 零 I/O)"]
        CORE["EngineKind · ServerVersion · ServerFlavor · SupportTier\nEngineFeatureFlags · CapabilityMatrix · DriverDescriptor · SqlLexerProfile"]
        SPI["纯无 I/O SPI Traits:\n1. DialectSyntax (新增)\n2. DialectDdlPlanner (新增)\n3. DialectNormalizer (已有)\n4. DialectSqlEmitter (已有)\n5. DialectSqlDumpEmitter (已有)"]
    end

    subgraph DRV["驱动层 (CLOSED · 依赖 domain + transport)"]
        MYSQL["tableray-mysql\nMySQL 5.7/8.0/8.4/9.x 探测与 SQL 路由\n实现 5 个 MySQL SPI"]
        PG["tableray-postgres\nPG 12~18 探测、PG18 虚拟生成列修复与 SQL 路由\n实现 5 个 PG SPI"]
    end

    UI --> EC
    EC --> REG
    REG --> FAC
    REG --> MYSQL
    REG --> PG
    FAC --> MODS
    FAC --> STO
    MODS --> SPI
    MODS --> CORE
    STO --> CORE
    MYSQL --> SPI
    MYSQL --> CORE
    PG --> SPI
    PG --> CORE
```

### 2.2 关键路径与开发卡依赖拓扑

严格遵循 `AGENTS.md`「先同步上游文档与 ADR，再改代码」铁律，阶段一拆分为 **7 张可独立验收的开发卡（`ME1-00` ～ `ME1-06`）**：

```mermaid
flowchart LR
    ME100["ME1-00\n上游文档同步与\nADR-0014 立项"] --> ME101["ME1-01\n领域契约升级与\nDialectSyntax/DdlPlanner SPI"]

    ME101 --> ME102["ME1-02\n清零 tableray-runtime\n方言分支与 CI 守卫"]
    ME101 --> ME103["ME1-03\nSQLite V006 迁移与\nschema_v=1/2 兼容"]
    ME101 --> ME104["ME1-04\nMySQL & PG 多版本探测\n目录路由与分层降级"]

    ME102 --> ME105["ME1-05\nUniFFI 契约刷新与\nmacOS 原生界面适配"]
    ME103 --> ME105
    ME104 --> ME105

    ME105 --> ME106["ME1-06\n多版本 Docker 矩阵\n与全量三维验收签收"]
```

---

## 3. 详细技术方案

### 3.1 子方案 A：上游文档同步与 `ADR-0014` 契约前置（`ME1-00`）

在修改任何 `.rs` / `.sql` / `.swift` 文件前，必须先按 `AGENTS.md` 权威顺序同步以下 5 份上游文档：

| 文档路径 | 必须同步的契约变更内容 |
|---|---|
| [docs/adr/0014-engine-kind-version-decoupling-and-tiered-degradation.md](adr/0014-engine-kind-version-decoupling-and-tiered-degradation.md)（**已落盘**） | 已固化四项不可逆架构决策：① `EngineKind`/`ServerFlavor`/`SupportTier` 正交模型、Tier 2 `single_table_ddl` 统一封顶 `PlanOnly`、Tier 3 仅禁图形写入且手写 SQL 仍由 `SafetyProfile` 正交管控、引擎写入口零往返硬门控；② 修订 ADR-0012 §3 同主次比较门控及 `V1` `schema_digest` 兼容域标签锁定；③ `DialectSyntax`/`DialectDdlPlanner` 纯无 I/O SPI 与 `runtime` 零分支 CI 守卫；④ SQLite `V006` 列名统一为 `engine_kind` 与开放非空 `CHECK` |
| [GLOSSARY.md](../GLOSSARY.md)（**已同步**） | 已新增 **引擎家族（Engine Kind）**、**服务端变体（Server Flavor）**、**支持等级（Support Tier）**，并同步更新 **能力矩阵** 与 **比较端点** 定义 |
| [blueprint.md](../blueprint.md)（**已同步**） | 已更新 `ConnectionProfile` / `CapabilityMatrix` / 三档 `SupportTier` 版本基线（§4.1–§4.2）、跨环境比较与单表 DDL 策略门控（§7.2）及 SQLite `V006` `engine_kind` 列规范（§10） |
| [DESIGN.md](../DESIGN.md)（**已同步**） | 已补充 `SupportTier` 三元状态表达（§3.1.4）、连接表单引擎去版本化与测试结果徽标（§5.1）以及 Tier 2 兼容模式 / Tier 3 只读兜底界面文案与操作边界（§5.2） |
| [dev-landing.md](../dev-landing.md)（**已同步**） | 已更新 5 个方言 SPI 与 `runtime` 零引擎分支 CI 守卫（§5.1）、SQLite `V006` 安全重建约定（§5.5）及多版本矩阵脚本/流水线 `test-dbs-matrix.sh` / `multi-version-matrix.yml`（§4, §10.2–§10.3） |

---

### 3.2 子方案 B：领域模型重构与无 I/O SPI 完备化（`ME1-01`）

#### 3.2.1 `EngineKind`、`ServerFlavor` 与 `ServerVersion`（`tableray-domain/src/identity.rs`）

```rust
/// 稳定的数据库引擎家族标识（永不嵌入具体版本号，`ADR-0014`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineKind {
    #[serde(alias = "MySql84", alias = "mysql84")]
    MySql,
    #[serde(alias = "Postgres17", alias = "postgres17")]
    Postgres,
}

impl EngineKind {
    /// 持久化与跨进程传输使用的规范 slug（写入 SQLite V006+ 与 schema_v=2 清单）。
    #[must_use]
    pub const fn as_slug(self) -> &'static str {
        match self {
            Self::MySql => "mysql",
            Self::Postgres => "postgres",
        }
    }

    /// 兼容解析 V001~V005 历史 slug（"mysql84"/"postgres17"）与规范 slug（"mysql"/"postgres"）。
    #[must_use]
    pub fn from_slug_compat(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "mysql" | "mysql84" => Some(Self::MySql),
            "postgres" | "postgres17" | "postgresql" => Some(Self::Postgres),
            _ => None,
        }
    }

    /// 用于连接创建表单与通用 UI 展示的家族名称（不含版本号）。
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::MySql => "MySQL",
            Self::Postgres => "PostgreSQL",
        }
    }
}

/// 握手后动态探测得到的服务端发行变体。
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServerFlavor {
    MySqlOfficial,
    MariaDb,
    TiDb,
    SingleStore,
    PostgresOfficial,
    CockroachDb,
    AmazonRedshift,
    Greenplum,
    Unknown(String),
}

impl ServerFlavor {
    #[must_use]
    pub fn display_label(&self) -> String {
        match self {
            Self::MySqlOfficial => "MySQL".to_owned(),
            Self::MariaDb => "MariaDB".to_owned(),
            Self::TiDb => "TiDB".to_owned(),
            Self::SingleStore => "SingleStore".to_owned(),
            Self::PostgresOfficial => "PostgreSQL".to_owned(),
            Self::CockroachDb => "CockroachDB".to_owned(),
            Self::AmazonRedshift => "Amazon Redshift".to_owned(),
            Self::Greenplum => "Greenplum".to_owned(),
            Self::Unknown(raw) => format!("未知变体（{raw}）"),
        }
    }
}

/// 结构化语义版本（PG 优先由 `server_version_num` 推导，MySQL 由 `VERSION()` 解析）。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ServerVersion {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
    /// PostgreSQL 原始整型版本号（如 170002），非 PG 引擎为 None。
    pub numeric_code: Option<u32>,
    pub raw: String,
    pub flavor: ServerFlavor,
}
```

**版本解析器规则（纯函数，放于 `tableray-domain/src/version.rs` 并配全覆盖单测）**：

| 输入样本 | 解析结果 `(major, minor, patch)` | `flavor` | 备注 |
|---|---|---|---|
| MySQL `"8.4.4"` / `"8.4.4-commercial"` / `"8.0.40-0ubuntu0.22.04.1"` | `(8, 4, 4)` / `(8, 0, 40)` | `MySqlOfficial` | 优先取首段数字三元组 |
| MySQL `"5.7.44-log"` / `"9.1.0"` | `(5, 7, 44)` / `(9, 1, 0)` | `MySqlOfficial` | 识别为合法 MySQL 主次版本 |
| `"11.4.4-MariaDB-ubu2404"` / `"5.5.5-10.11.8-MariaDB"` | `(11, 4, 4)` / `(10, 11, 8)` | `MariaDb` | **特别处理 MariaDB `5.5.5-10.x.y-MariaDB` 协议前缀**：跳过伪造的 `5.5.5-` 取真实版本号 |
| `"8.0.11-TiDB-v8.1.0"` | `(8, 0, 11)` | `TiDb` | 大小写不敏感匹配 `tidb` |
| PG `server_version_num = 170002`, `version() = "PostgreSQL 17.2 ..."` | `(17, 0, 2)` | `PostgresOfficial` | PG 10+ 规则：`major = n / 10000`, `minor = 0`, `patch = n % 10000` |
| PG `server_version_num = 120020`, `version() = "PostgreSQL 12.20 ..."` | `(12, 0, 20)` | `PostgresOfficial` | 同上 |
| PG `server_version_num = 180000`, `version() = "PostgreSQL 18.0 ..."` | `(18, 0, 0)` | `PostgresOfficial` | 启用 PG 18 虚拟生成列防护 |
| PG `version()` 含 `"CockroachDB"` / `"Redshift"` / `"Greenplum"` | 按 `server_version_num` 或字符串解析 | `CockroachDb` / `AmazonRedshift` / `Greenplum` | 立即标为衍生变体触发降级 |

> **向后兼容策略**：旧版 `Dialect` 类型名称在阶段一统一更名为 `EngineKind`（不留双枚举并存造成歧义）；所有历史持久化 JSON（`fixtures/snapshots/*.json`、`SanitizedProfileBundle schema_v=1`、`change_plans`、`schema_snapshots.payload_json`）通过 `#[serde(alias = "MySql84", alias = "mysql84")]` / `#[serde(alias = "Postgres17", alias = "postgres17")]` 零损反序列化。

#### 3.2.2 `SupportTier`、`EngineFeatureFlags` 与确定性 `CapabilityMatrix` 降级公式（`tableray-domain/src/capability.rs`）

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SupportTier {
    /// 已在双库自动化与故障注入矩阵完成全链路验证（MySQL 8.0 / 8.4；PG 14–17）
    Tier1Verified,
    /// 同协议兼容版本：查询/浏览/导出完整可用，写操作与 DDL 按特性位与验证范围安全降级
    Tier2CompatibleDegraded,
    /// 极旧版本、未知变体或衍生库（阶段一未专属适配）：强制只读/查询兜底，禁用写入与结构编辑
    Tier3ReadOnlyFallback,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineFeatureFlags {
    pub uses_schema_namespace: bool,
    pub supports_row_level_for_update: bool,
    pub supports_transactional_ddl: bool,
    pub supports_check_constraints_catalog: bool,
    pub supports_generated_columns: bool,
    pub supports_virtual_generated_columns: bool,
    pub supports_expression_indexes: bool,
    pub supports_invisible_indexes: bool,
    pub supports_include_indexes: bool,
    pub supports_identity_columns: bool,
    pub supports_rls_metadata: bool,
    pub supports_server_cancel_handle: bool,
    pub supports_consistent_read_snapshot: bool,
}
```

`CapabilityMatrix` 新增字段及兼容策略：

```rust
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityMatrix {
    pub engine_kind: EngineKind,
    pub server_version: String,
    pub parsed_version: Option<ServerVersion>,
    pub server_flavor: ServerFlavor,
    pub support_tier: SupportTier,
    /// 保持与 1.0 语义兼容：严格等价于 `support_tier == SupportTier::Tier1Verified`。
    pub baseline_verified: bool,
    pub features: EngineFeatureFlags,
    /// 面向 UI 胶囊与 Popover 的结构化降级说明（Tier 1 正常会话为空）。
    pub degraded_reasons: Vec<String>,
    pub account_context: String,
    pub safety_profile: SafetyProfile,
    pub server_read_only_enforced: bool,
    pub browse_data: CapabilityLevel,
    pub execute_query: CapabilityLevel,
    pub row_edit: CapabilityLevel,
    pub single_table_ddl: CapabilityLevel,
    pub cross_env_compare: CapabilityLevel,
    pub export_data: CapabilityLevel,
    pub import_data: CapabilityLevel,
}
```

**确定性降级合成规则（纯函数 `CapabilityMatrix::derive_from_probe(...)`，彻底取代各驱动内散落的手工拼接）**：

| 能力项 | `Tier1Verified`（MySQL 8.0/8.4、PG 14–17） | `Tier2CompatibleDegraded`（MySQL 5.7/9.x、PG 12/13/18） | `Tier3ReadOnlyFallback`（`<5.7`、`<12`、MariaDB/TiDB/CRDB/Redshift 等阶段一未专属适配变体） | 服务端只读（`server_read_only_enforced == true`）叠加 | 客户端 `ReadOnlyGuard` 最终封顶 |
|---|---|---|---|---|---|
| `browse_data` | `ReadOnly` | `ReadOnly` | `ReadOnly` | `ReadOnly` | `ReadOnly` |
| `execute_query` | `Executable` | `Executable` | `Executable`（不替 `Standard` 用户强加服务端只读，由 `SafetyProfile` 正交管控；编辑器顶栏显式提示风险） | `Executable` | `Executable`（只读会话） |
| `row_edit` | `Verifiable` / `Executable` | `features.supports_row_level_for_update` 为真时允许 `Executable`（`degraded_reasons` 注明非基线版本），否则 `ReadOnly` | `ReadOnly` | `ReadOnly` | `ReadOnly` |
| `single_table_ddl` | `Executable` | **统一封顶为 `PlanOnly`**（允许结构设计与 DDL 预览/复制，禁用在线直执；`DialectDdlPlanner` 基于 `features` 对不支持的高版本选项发出告警或拦截） | `Unavailable { reason }` | `PlanOnly` | `PlanOnly`（Tier 3 保持 `Unavailable`） |
| `cross_env_compare` | `PlanOnly` | 同主次版本且核心目录完整时允许 `PlanOnly`（结果显式标注非基线）；目录不完整时 `Unavailable { reason }` | `Unavailable { reason }` | 维持原态 | 维持原态（不超过 `PlanOnly`） |
| `export_data` | `Executable` | `Executable`（缺一致快照特性时自动回退普通只读流并注明） | `Executable` | `Executable` | `Executable` |
| `import_data` | `Executable` | `Executable` | `Unavailable { reason }` | `Unavailable { reason }` | `Unavailable { reason }` |

> **关键不变量**：`CapabilityMatrix::with_safety_profile_cap` 不得把 `Unavailable` 意外“提升”为 `PlanOnly`（实现时采用能力等级取下界 `min_level`），确保 Tier 3 引擎在任何 `SafetyProfile` 下都无法突破安全封顶。

#### 3.2.3 补齐两大纯无 I/O SPI 与统一 `DialectAdapterRegistry`

##### 1. 新增 `DialectSyntax` SPI（`tableray-domain/src/spi.rs`）

消除 `runtime` 中全部静态语法、标识符、占位符、命名空间与词法配置硬编码：

```rust
/// 词法切分纯配置（替代 `sql_lexer.rs` 中的 `match Dialect`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SqlLexerProfile {
    pub supports_backtick_ident: bool,
    pub supports_hash_line_comment: bool,
    pub supports_nested_block_comments: bool,
    pub supports_dollar_quoting: bool,
    pub supports_e_escape_string: bool,
    pub allow_backslash_escape_in_single_quotes: bool,
    pub allow_backslash_escape_in_double_quotes: bool,
    pub reject_mysql_delimiter_meta: bool,
    pub reject_psql_backslash_meta: bool,
    pub require_whitespace_after_dash_comment: bool,
}

/// 静态方言语法原语 SPI（纯同步、零 I/O）。
pub trait DialectSyntax: Send + Sync {
    fn engine_kind(&self) -> EngineKind;
    fn default_port(&self) -> u16;
    fn uses_schema_namespace(&self) -> bool;
    fn default_schema_name(&self) -> Option<&'static str>;
    fn requires_reconnect_on_database_switch(&self) -> bool;
    fn quote_identifier(&self, ident: &str) -> String;
    fn qualify_object(&self, target: &ObjectIdentity) -> String;
    /// 1-based 参数占位符：MySQL 返回 `"?"`，PostgreSQL 返回 `"$1"` / `"$2"` ...
    fn bind_placeholder(&self, one_based_index: usize) -> String;
    /// 大小写不敏感模糊匹配操作符：MySQL `"LIKE"`，PostgreSQL `"ILIKE"`。
    fn case_insensitive_like_op(&self) -> &'static str;
    fn supports_drop_table_cascade(&self) -> bool;
    /// 全部列使用数据库默认值时的空 INSERT 模板（`INSERT INTO t () VALUES ();` vs `INSERT INTO t DEFAULT VALUES;`）。
    fn emit_empty_insert_sql(&self, qualified_table: &str) -> String;
    /// 单表 DDL 读回失败时的空元数据兜底结构。
    fn empty_table_meta_fallback(&self) -> DialectTableMeta;
    /// 词法切分规则配置（供 `split_sql_statements_with_profile` 使用）。
    fn lexer_profile(&self) -> SqlLexerProfile;
    /// 为网格草稿“预览值”模式格式化单个 `TypedValue` 字面量（无列元数据时使用，彻底取代 Swift 侧手工拼接）。
    fn format_preview_literal(&self, value: &TypedValue) -> String;
}
```

##### 2. 新增 `DialectDdlPlanner` SPI（`tableray-domain/src/spi.rs`）

承接 `runtime/src/schema/plan.rs` 中的纯方言单表 DDL 编译与事务执行特性（约 1,400 行逻辑按 [ADR-0014](adr/0014-engine-kind-version-decoupling-and-tiered-degradation.md) 清晰切缝：通用草稿校验、风险分级、`plan_id`/修订号绑定与 `SingleTableDdlPlan` 组装保留在 `tableray-runtime`；纯方言 SQL 编译与事务属性归位到 `tableray-mysql/src/ddl_planner.rs` 与 `tableray-postgres/src/ddl_planner.rs`；在 Tier 2 `PlanOnly` 预览模式下，`compile_*` 根据 `features: Option<&EngineFeatureFlags>` 对目标低版本不支持的高版本 DDL 选项（如 MySQL `INVISIBLE` / 表达式索引、PG `INCLUDE` 索引）显式附带 `warnings` 或报错拦截，不另建独立历史 DDL 方言）：

```rust
/// 单表结构设计（T04）方言 DDL 编译器 SPI（纯同步、零 I/O）。
pub trait DialectDdlPlanner: Send + Sync {
    fn engine_kind(&self) -> EngineKind;

    /// 该引擎 DDL 是否支持包裹在显式事务中原子回滚（PG: true，MySQL: false）。
    fn supports_transactional_ddl(&self) -> bool;

    /// 将 `TableSchemaDraft` 与基线 `TableSchemaSnapshot` 编译为有序 `DdlPlanStep` 列表与事务提示。
    fn compile_alter_table_steps(
        &self,
        snapshot: &TableSchemaSnapshot,
        draft: &TableSchemaDraft,
        server_version: Option<&ServerVersion>,
        features: Option<&EngineFeatureFlags>,
    ) -> Result<CompiledDdlSteps, EngineError>;

    /// 将新建表草稿 `CreateTableDraft` 编译为有序 `DdlPlanStep` 列表与事务提示。
    fn compile_create_table_steps(
        &self,
        draft: &CreateTableDraft,
        server_version: Option<&ServerVersion>,
        features: Option<&EngineFeatureFlags>,
    ) -> Result<CompiledDdlSteps, EngineError>;
}

/// 由 `DialectDdlPlanner` 产出的纯方言步骤集合，由 `tableray-runtime` 统一组装 `SingleTableDdlPlan`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledDdlSteps {
    pub steps: Vec<DdlPlanStep>,
    pub post_apply_target: ObjectIdentity,
    pub transaction_notice: String,
    pub warnings: Vec<String>,
}
```

##### 3. 既有三大 SPI 升级与 `DialectAdapterRegistry` 组装封装

- `DialectNormalizer`、`DialectSqlEmitter`、`DialectSqlDumpEmitter` 统一将 `fn dialect(&self) -> Dialect` 更名为 `fn engine_kind(&self) -> EngineKind`。
- `DialectSqlDumpEmitter` 补齐两个方法消除 `transfer/sql_codec.rs` 与 `domain/src/export.rs` 的残留分支：
  - `fn wraps_table_data_in_tx(&self) -> bool`（MySQL `true`，PG `false`）；
  - `fn default_disable_foreign_key_checks(&self) -> bool`（MySQL `true`，PG `false`）。
- 在 `tableray-domain` 新增聚合容器 `EngineRegistration`：

```rust
/// 单个数据库引擎向 `CoreEngineFacade` 一次性提交的完整适配器包。
pub struct EngineRegistration {
    pub driver: Arc<dyn DatabaseDriver>,
    pub syntax: Arc<dyn DialectSyntax>,
    pub ddl_planner: Arc<dyn DialectDdlPlanner>,
    pub normalizer: Arc<dyn DialectNormalizer>,
    pub migration_emitter: Arc<dyn DialectSqlEmitter>,
    pub sql_dump_emitter: Arc<dyn DialectSqlDumpEmitter>,
}
```

**收益**：`CoreEngineFacade::initialize_with_engines(config, vec![tableray_mysql::registration(), tableray_postgres::registration()])` 彻底取代当前 5 个平行 `Vec<Arc<dyn ...>>` 参数，且在初始化期强校验同一 `EngineKind` 下 6 个组件 `engine_kind()` 完全一致，防止漏注册某个 SPI 导致运行期报错。

#### 3.2.4 跨环境比较版本门控与黄金快照摘要兼容策略（`tableray-domain/src/compare.rs`）

1. **版本门控升级（`validate_compare_compatibility`，按 [ADR-0014](adr/0014-engine-kind-version-decoupling-and-tiered-degradation.md) 修订 [ADR-0012](adr/0012-schema-compare-spi-and-plan-only-boundary.md) §3）**：
   - 保持硬红线：**严禁跨异构引擎比较**（`desired.engine_kind != target.engine_kind` 立即拒绝）；**严禁跨主次版本比较**（MySQL 须 `(major, minor)` 相同，如 `8.0.x ↔ 8.0.x`、`8.4.x ↔ 8.4.x`、`5.7.x ↔ 5.7.x`、`9.1.x ↔ 9.1.x`；PostgreSQL 须 `major` 相同，如 `14.x ↔ 14.x`、`16.x ↔ 16.x`、`17.x ↔ 17.x`）；**严禁不同发行变体交叉比较**（如 `MySqlOfficial` ↔ `MariaDb` 立即拒绝）。
   - `CompareEndpointIdentity` 保留轻量序列化结构（`engine_kind` 挂 `#[serde(alias = "dialect")]`，`server_version` 挂 `#[serde(alias = "dialect_version")]`），**不把 `server_flavor` / `support_tier` 设为快照 JSON 必填项**——在 `validate_compare_compatibility` 入口统一经确定性纯函数 `parse_server_version(engine_kind, &server_version)` 实时推导 `(ServerVersion, ServerFlavor, SupportTier)`，保证 1.0 离线黄金快照、旧落库快照与实时快照走完全一致的校验管线。
   - `Tier1Verified` 正常 `PlanOnly`；`Tier2CompatibleDegraded` 同主次版本允许 `PlanOnly` 但在比较顶栏与导出脚本头附加非基线告警，并确保缺失目录对象已全部入列 `uncovered_items`；`Tier3ReadOnlyFallback` 或版本无法解析者一律硬拒绝（`Unavailable`）。
2. **黄金快照摘要稳定性（[ADR-0014](adr/0014-engine-kind-version-decoupling-and-tiered-degradation.md) 锁定契约）**：
   - `compute_database_schema_digest`（[domain/src/compare.rs](../engine/crates/domain/src/compare.rs#L906-L907)）在 `DATABASE_SCHEMA_SNAPSHOT_V1` 中**刻意为 `EngineKind::MySql` / `EngineKind::Postgres` 保留兼容域标签 `b"MYSQL84"` / `b"PG17"`**（未来新增引擎使用规范大写 slug），确保所有已冻结的 M5 黄金样本（`fixtures/snapshots/*.json`）与存量 SQLite 快照的 `schema_digest` 100% 字节级稳定，零哈希失配。

---

### 3.3 子方案 C：彻底清零 `tableray-runtime` 方言硬编码（`ME1-02`）

#### 3.3.1 逐文件解耦改造明细

| 文件 | 改造动作 | 验收要点 |
|---|---|---|
| `runtime/src/schema/plan.rs` | 保留平台无关的草稿校验、风险分级、`SingleTableDdlPlan` 组装与 ID 生成；接受可选已探测 `SupportTier`/`CapabilityMatrix` 将 Tier 2/3 标为 `DdlExecutionEligibility::BlockedByPolicy`；将方言 SQL 编译委托给 `&dyn DialectDdlPlanner` | 既有 M3/M4 单表 DDL 单测与双库测试 100% 输出字节一致；Tier 2/3 预览计划明确标记 `BlockedByPolicy` |
| `runtime/src/schema/apply.rs` & `grid/apply.rs` & `transfer/import.rs` | ① `schema/apply.rs` L167 改为 `if planner.supports_transactional_ddl()`，L288–L296 改为 `syntax.empty_table_meta_fallback()`；② **引擎写入口零往返硬门控（ADR-0014）**：三处写入口建立 `Apply` 会话后直接读取握手已缓存的 `CapabilityMatrix`，对应能力非 `Executable`/`Verifiable` 时立即以 `ErrorCategory::Permission` 硬拦截 | PG 事务 DDL + `CONCURRENTLY` 非事务分段行为零变化；无界面/过期计划无法绕过 Tier 2/3 降级门控 |
| `runtime/src/schema/compare.rs` | L41 改为 `!syntax.uses_schema_namespace()` | MySQL 表名匹配、PG 单/多 schema 匹配逻辑零回归 |
| `runtime/src/grid/plan.rs` | 所有引号、表限定、参数占位符（`syntax.bind_placeholder(i)`）与空 `INSERT` 全部改为调用 `&dyn DialectSyntax`；**新增 `RowChangePlan.readable_preview_sql: Vec<String>`**，使用 `DialectSyntax::format_preview_literal` 生成“预览值”模式 SQL | `RowChangePlan` 同时携带参数化 SQL 与可读预览 SQL，彻底移除 Swift 端重复拼接 |
| `runtime/src/session/mod.rs` | L1226 切库重连判断改为 `driver.descriptor().requires_reconnect_on_database_switch` | PG 切库在活动事务时仍拒绝、AutoCommit 时仍重建连接；MySQL 切库仍走 `USE` |
| `runtime/src/transfer/export.rs` | 清理 7 处 `Dialect` 分支：`schema` 补全用 `syntax.default_schema_name()`，`DROP CASCADE` 用 `syntax.supports_drop_table_cascade()`，`LIKE`/`ILIKE` 用 `syntax.case_insensitive_like_op()`，引号与限定名用 `syntax` | 导出预览、筛选 SQL 构建与 SQL 转储全部零方言分支 |
| `runtime/src/transfer/sql_codec.rs` & `copy_as.rs` | `wrap_mysql_table_data_tx` 改为 `emitter.wraps_table_data_in_tx()`；显示名改为 `engine_kind.display_name()`；默认 schema 改为 `syntax.default_schema_name()` | `Copy As`（SQL INSERT / UPDATE / CSV / TSV / JSON / Markdown）与 SQL 转储单测全绿 |
| `runtime/src/lib.rs` | `CoreEngineFacade` 内部以 `HashMap<EngineKind, EngineRegistration>` 取代 4 个独立 `HashMap`；L1515 改为 `if syntax.uses_schema_namespace() && schema.is_none()`；暴露 `syntax_for(engine_kind)` | 保留精简测试构造器，所有真实入口经 `initialize_with_engines` 组装 |
| `runtime/src/storage/mod.rs` & `m5.rs` | 删去私有 `dialect_to_str` / `str_to_dialect`，SQL 读写列名统一更新为 `engine_kind`；统一调用 `EngineKind::as_slug()` 与 `EngineKind::from_slug_compat()`，遇到未知 slug 严格返回 `ErrorCategory::Protocol`（绝不静默回退为 MySQL，阶段一不引入 `Unknown` 变体） | 消除 `str_to_dialect` 静默 fallback 隐患与跨层列名漂移 |
| `runtime/src/connection/mod.rs` | `export_profiles_sanitized` 输出 `schema_v: 2`（JSON 中 `engine_kind` 序列化为 `"mysql"` / `"postgres"`）；`import_profiles_sanitized` 接受 `schema_v == 1 || schema_v == 2`，并允许 JSON 字段名同时兼容 `"dialect"`（`#[serde(alias = "dialect")]`）与 `"engine_kind"` | 1.0 导出的无密码清单文件可直接无痛导入 |

#### 3.3.2 CI 静态守卫升级（`scripts/check-boundaries.sh`）

在 `scripts/check-boundaries.sh` 的 Python 校验脚本中新增第 4 项永久守卫：

- 扫描 `engine/crates/runtime/src/**/*.rs` 的非测试源码区（`#[cfg(test)]` 之前的内容）；
- 一旦检测到 `EngineKind::MySql` 或 `EngineKind::Postgres` 字面匹配（允许注释与字符串除外），直接以 `[BOUNDARY VIOLATION]` 阻断 CI；
- 同步校验 `tableray-domain` 依然零 `tokio`/`rustls`/`rusqlite`/驱动传递依赖，且 7-crate DAG 零新增边。

---

### 3.4 子方案 D：本地 SQLite `V006` 不可变迁移与兼容层（`ME1-03`）

#### 3.4.1 外键安全重建与 `V006__multi_engine_dialect.sql` 精确设计

经审计 `V001__init.sql` 与 `V002__sidebar_queries_and_history_enrichment.sql`，本地库中以下 3 张表存在硬编码 `CHECK` 约束：
1. `connection_profiles(dialect)` — **被 `workspace_layouts`、`saved_queries`、`recent_sql_files` 三张表以 `FOREIGN KEY (connection_id) REFERENCES connection_profiles(connection_id) ON DELETE CASCADE` 引用！**
2. `schema_snapshots(dialect)` — 含 `idx_schema_snapshots_lookup`、`idx_schema_snapshots_captured_at` 两个索引。
3. `saved_queries(dialect)` — 含 `idx_saved_queries_conn_pin` 索引及指向 `connection_profiles` 的外键。

> **关键风险规避（SQLite 12 步表重建铁律）**：在 `PRAGMA foreign_keys = ON` 状态下直接执行 `DROP TABLE connection_profiles` 会触发外键级联清空 `workspace_layouts`、`saved_queries` 与 `recent_sql_files`！SQLite 官方文档要求 `PRAGMA foreign_keys = OFF` **必须在事务外部**执行才生效。

因此，`open_and_migrate_db` 升级至 `V006` 的精确执行序列为：

1. **只读预检**：先以 `SQLITE_OPEN_READ_ONLY` 读取 `PRAGMA user_version`，若 `ro_version > 6` 立即拒绝写入（保持目标文件字节级零修改、零 `-wal`/`-shm` 副作用）。
2. **WAL 落盘与自动备份**：若 `0 < db_version < 6`，先执行 `PRAGMA wal_checkpoint(TRUNCATE);`，再复制备份 `tableray.db.bak-v<old>-<ts>` 并强制权限 `0600`。
3. **仅在需要应用 `V006` 时于事务外暂关外键**：
   - `if db_version < 6 { conn.execute_batch("PRAGMA foreign_keys = OFF;")?; }`
4. **单事务执行迁移（原子提交/失败全回滚）**：
   - 若 `db_version < 1..5`，按原顺序不可变执行 `V001..V005`；
   - 若 `db_version < 6`，执行 `V006__multi_engine_dialect.sql`（按 [ADR-0014](adr/0014-engine-kind-version-decoupling-and-tiered-degradation.md) 借 12 步表重建一次性将 3 张表列名从 `dialect` 统一更名为 `engine_kind`）：
     - **步骤 1（重建 `connection_profiles`）**：创建 `connection_profiles_v6`（`engine_kind TEXT NOT NULL CHECK (length(trim(engine_kind)) > 0)`），导入全量数据并同时归一化：
       ```sql
       CASE dialect
           WHEN 'mysql84' THEN 'mysql'
           WHEN 'postgres17' THEN 'postgres'
           ELSE dialect
       END
       ```
       随后 `DROP TABLE connection_profiles;`、`ALTER TABLE connection_profiles_v6 RENAME TO connection_profiles;`。
     - **步骤 2（重建 `schema_snapshots`）**：创建 `schema_snapshots_v6`（`engine_kind TEXT NOT NULL CHECK (length(trim(engine_kind)) > 0)`），迁移并归一化 `'mysql84' -> 'mysql'`、`'postgres17' -> 'postgres'`，重建 `idx_schema_snapshots_lookup` 与 `idx_schema_snapshots_captured_at`。
     - **步骤 3（重建 `saved_queries`）**：创建 `saved_queries_v6`（`engine_kind TEXT NOT NULL CHECK (length(trim(engine_kind)) > 0)`），迁移并归一化 `'mysql84' -> 'mysql'`、`'postgres17' -> 'postgres'`（保留 `'any'`），重建 `idx_saved_queries_conn_pin` 与指向 `connection_profiles(connection_id) ON DELETE CASCADE` 的外键。
     - **步骤 4（记录 `format_migrations`）**：写入 `schema_version = 6`、UTC 时间戳、`backup_uri` 与 `V006` SHA-256 校验和。
   - 事务内执行 `PRAGMA foreign_key_check;` 断言返回 **0 行**（若存在任何孤儿外键直接回滚事务并报错）。
   - 执行 `PRAGMA user_version = 6;` 并 `COMMIT`。
5. **立即恢复外键约束**：无论事务成功或失败，均在返回前重新执行 `PRAGMA foreign_keys = ON;`。

#### 3.4.2 自动化升降级演练样本（`fixtures/sqlite/`）

- 新增纯文本可审计样本 `fixtures/sqlite/seed_v5.sql`，显式包含：
  - 2 条 `connection_profiles`（分别使用 `'mysql84'` 与 `'postgres17'`）；
  - 关联的 `workspace_layouts`、`saved_queries`（覆盖 `'mysql84'`、`'postgres17'`、`'any'`）、`recent_sql_files`、`schema_snapshots`（含旧 JSON 载荷）、`verification_items`（`status='open'`）。
- 在 `runtime::storage` 单测与 `tableray-acceptance` 中自动化验证 4 条升级/降级路径：
  1. `v1 -> v6`（使用既有 `seed_v1.sql`）：自动备份 `0600`、全部行零丢失、`dialect` 归一化完成；
  2. `v4 -> v6`（使用既有 `seed_v4.sql`）：保留 `import_resume_metadata` 与 `saved_queries`；
  3. `v5 -> v6`（使用新增 `seed_v5.sql`）：**核心断言 `workspace_layouts`、`saved_queries`、`recent_sql_files` 行数严格不变（零外键级联误删）**，且可立即插入未来任意合法引擎 slug（如 `'sqlite'` 仅于 SQL 约束层验证约束已放开，Rust 读写层仍强校验 `EngineKind`）；
  4. `v99 -> v6`（高版本库）：拒写报错、文件字节 SHA-256 严格零变化、无 `-wal`/`-shm` 残留。

---

### 3.5 子方案 E：MySQL 与 PostgreSQL 驱动多版本探测与 SQL 路由（`ME1-04`）

#### 3.5.1 `tableray-mysql` 多版本握手探测与路由明细

##### 1. 握手探测序列（[mysql/src/session.rs](../engine/crates/mysql/src/session.rs)）

握手建立连接后，只执行一次轻量探测并在 `MySqlSession` 字段缓存 `server_version: ServerVersion`、`features: EngineFeatureFlags`、`support_tier: SupportTier`、`instance_identity: String`：

1. **通用首查询**（全版本 MySQL 5.7+、MariaDB 10.x+、TiDB 通用）：
   ```sql
   SELECT VERSION(), CONNECTION_ID(), CURRENT_USER(), @@SESSION.time_zone
   ```
2. **解析 `ServerVersion` 与 `ServerFlavor`**，推导 `EngineFeatureFlags` 与 `SupportTier`：

   | 探测条件 | `SupportTier` | 关键特性位 |
   |---|---|---|
   | `MySqlOfficial` 且 `(major, minor) ∈ {(8, 0), (8, 4)}` | `Tier1Verified` | `supports_row_level_for_update = true`, `supports_expression_indexes = (v >= 8.0.13)`, `supports_invisible_indexes = (v >= 8.0.0)`, `supports_check_constraints_catalog = (v >= 8.0.16)`, `supports_generated_columns = true`, `supports_consistent_read_snapshot = true` |
   | `MySqlOfficial` 且 `(major, minor) == (5, 7)` | `Tier2CompatibleDegraded` | `supports_row_level_for_update = true`, `supports_expression_indexes = false`, `supports_invisible_indexes = false`, `supports_check_constraints_catalog = false`, `supports_generated_columns = (v >= 5.7.6)`, `supports_consistent_read_snapshot = true`；`degraded_reasons` 注明 5.7 缺少 `CHECK_CONSTRAINTS` / 表达式与隐藏索引目录视图 |
   | `MySqlOfficial` 且 `major == 9` | `Tier2CompatibleDegraded` | 特性位同 8.4；`degraded_reasons` 注明 MySQL 9.x 为非基线验证版本，写操作与 DDL 处于兼容模式 |
   | `MariaDb` / `TiDb` / `SingleStore` / `MySqlOfficial < 5.7` / `Unknown` | `Tier3ReadOnlyFallback` | 阶段一默认降级只读兜底（允许浏览、查询与导出；行编辑降为 `ReadOnly`；单表 DDL / 比较 / 导入降为 `Unavailable`），`degraded_reasons` 明确说明原因与建议 |

3. **实例身份标识路由（防 MariaDB 握手崩溃与误杀取消）**：
   - `flavor == MySqlOfficial && major >= 5`：查 `SELECT COALESCE(@@GLOBAL.server_uuid, '')`，若为空或报错回退查 `SELECT CONCAT('sid:', @@GLOBAL.server_id)`；
   - `MariaDb` 及其他变体：直接查 `SELECT CONCAT('sid:', @@GLOBAL.server_id)`（绝不触发 `Unknown system variable 'server_uuid'`）。
   - `MySqlCancelHandle` 的控制连接复用同一 `probe_instance_identity()` 辅助函数，确保 `KILL QUERY` 实例核验对称一致。

4. **只读会话变量路由（覆盖 3 处代码：`session.rs:331`、`metadata.rs:25`、`metadata.rs:248`）**：
   - 抽离公共函数 `read_only_var_name(version: &ServerVersion) -> &'static str`：
     - `flavor == MySqlOfficial && (major, minor, patch) < (5, 7, 20)` → `"tx_read_only"`；
     - 其余 MySQL `>= 5.7.20` / 8.0 / 8.4 / 9.x / MariaDB → `"transaction_read_only"`。
   - `ReadOnlyGuard` 下发 `SET SESSION <var> = ON` 并回查 `SELECT @@SESSION.<var>` 断言 `== 1`。

##### 2. 目录快照 SQL 版本路由（[mysql/src/schema.rs](../engine/crates/mysql/src/schema.rs)）

单表快照与整库批量快照**同时**按 `EngineFeatureFlags` 路由：

- **列目录查询（`information_schema.COLUMNS`）**：
  - `features.supports_generated_columns == true`（MySQL `>= 5.7.6`）：保留 `GENERATION_EXPRESSION` 列；
  - `false`：省略该列并以 `''` 占位。
- **索引目录查询（`information_schema.STATISTICS`）**：
  - `features.supports_expression_indexes && features.supports_invisible_indexes`（MySQL `>= 8.0.13`）：保留 `EXPRESSION, IS_VISIBLE`；
  - 仅有 `supports_invisible_indexes`（MySQL `8.0.0–8.0.12`）：查询 `NULL AS EXPRESSION, IS_VISIBLE`；
  - 两者皆无（MySQL `5.7.x` / MariaDB）：查询 `NULL AS EXPRESSION, 'YES' AS IS_VISIBLE`，并在 `uncovered_items` 记入版本目录说明（不伪造索引能力）。
- **检查约束查询（`information_schema.CHECK_CONSTRAINTS`）**：
  - `features.supports_check_constraints_catalog == true`（MySQL `>= 8.0.16`）：正常关联查询；
  - `false`（MySQL `5.7.x` / `8.0.0–8.0.15`）：跳过该表查询，并在 `uncovered_items` 写入 `category = "check_constraint_catalog_unavailable"`，说明当前版本服务端未提供 `CHECK_CONSTRAINTS` 元数据视图。
- **旧版认证与 TLS 诊断增强（[mysql/src/session.rs](../engine/crates/mysql/src/session.rs) `map_mysql_error`）**：
  - 识别 MySQL 5.7 / 8.0 / 8.4 间常见的 `caching_sha2_password` / `mysql_native_password` 插件不匹配或旧版 TLS 协议版本错误，归类为 `ErrorCategory::Auth` / `TlsVerification` 并给出可操作排查指引，**严禁静默降低 `TlsPolicy`**。

#### 3.5.2 `tableray-postgres` 多版本握手探测与路由明细

##### 1. 握手单次探测与缓存（[postgres/src/session.rs](../engine/crates/postgres/src/session.rs)）

合并握手元数据查询为单次往返，并在 `PostgresSession` 缓存 `server_version: ServerVersion`、`features: EngineFeatureFlags`、`support_tier: SupportTier`：

```sql
SELECT
    pg_backend_pid(),
    current_setting('TimeZone'),
    current_setting('search_path'),
    current_database(),
    current_setting('server_version'),
    current_setting('server_version_num')::int,
    version(),
    current_user,
    current_setting('default_transaction_read_only')
```

> 若极老旧或非标准 PG 衍生库（如早期 Redshift）不识别 `server_version_num`，自动回退仅查 `version()` 与 `current_database()`，解析出 `ServerFlavor` 后立即定级为 `Tier3ReadOnlyFallback`（不崩溃）。

**支持等级与特性位判定表**：

| 探测条件 | `SupportTier` | 关键特性位 |
|---|---|---|
| `PostgresOfficial` 且 `140000 <= num < 180000`（PG 14–17） | `Tier1Verified` | 全量 `pg_catalog` 特性为 `true`（`uses_schema_namespace`, `supports_row_level_for_update`, `supports_transactional_ddl`, `supports_generated_columns`, `supports_include_indexes`, `supports_identity_columns`, `supports_rls_metadata`, `supports_consistent_read_snapshot`） |
| `PostgresOfficial` 且 `120000 <= num < 140000`（PG 12–13） | `Tier2CompatibleDegraded` | 全量 `pg_catalog` 特性为 `true`；`degraded_reasons` 注明 PG 12/13 非 Tier 1 固定基线 |
| `PostgresOfficial` 且 `num >= 180000`（PG 18+） | `Tier2CompatibleDegraded` | `supports_virtual_generated_columns = true`；`degraded_reasons` 注明 PG 18+ 处于兼容模式，虚拟生成列自动标为只读不可覆盖 |
| `PostgresOfficial` 且 `100000 <= num < 120000`（PG 10–11） | `Tier3ReadOnlyFallback` | `supports_generated_columns = false`；PG 10 同时 `supports_include_indexes = false`；默认只读兜底防旧版 DDL 差异误写 |
| `PostgresOfficial < 100000` 或 `CockroachDb` / `AmazonRedshift` / `Greenplum` / `Unknown` | `Tier3ReadOnlyFallback` | 目录内省回退标准 `information_schema` 只读采集，严禁直查缺失的 `pg_catalog` 列 |

##### 2. 目录 SQL 版本路由与 **PG 18 虚拟生成列 Bug 前置修复**（[postgres/src/metadata.rs](../engine/crates/postgres/src/metadata.rs) & [postgres/src/schema.rs](../engine/crates/postgres/src/schema.rs)）

1. **修复 PG 18 虚拟生成列漏判（实盘发现）**：
   - 现状 `postgres/src/schema.rs:157` 与 `L1057` 写死 `let is_generated = attgenerated == "s";`。PostgreSQL 18 新增虚拟生成列 `attgenerated = 'v'`，会导致快照与对比将其误认为普通可写列！
   - 修正为：
     ```rust
     let generation_kind = match attgenerated.as_str() {
         "s" => Some("STORED".to_owned()),
         "v" => Some("VIRTUAL".to_owned()),
         "" => None,
         other => Some(other.to_ascii_uppercase()),
     };
     let is_generated = generation_kind.is_some();
     ```
   - `metadata.rs:388` 保持 `!attgenerated.trim().is_empty()`，并在 `ColumnEditMode::ReadOnly { reason }` 明确提示虚拟/存储生成列不可直接编辑。
2. **版本化 `pg_catalog` 查询路由（同时覆盖 `metadata.rs`、`schema.rs` 单表与批量采集）**：
   - `features.supports_generated_columns`（`>= 120000`）：查询 `a.attgenerated::text`，否则使用 `''::text AS attgenerated`；
   - `features.supports_identity_columns`（`>= 100000`）：查询 `a.attidentity::text`，否则使用 `''::text AS attidentity`；
   - `features.supports_include_indexes`（`>= 110000`）：查询 `ix.indnkeyatts`，否则使用 `ix.indnatts AS indnkeyatts`；
   - `features.supports_rls_metadata`（`>= 90500 && PostgresOfficial`）：查询 `c.relrowsecurity`，否则使用 `false AS relrowsecurity`；
   - `Tier3ReadOnlyFallback` 且非 `PostgresOfficial`（如 Redshift）：单表/列表元数据回退查询标准 `information_schema.tables` + `information_schema.columns`，确保浏览与查询零报错。
3. **消除重复版本查询**：`postgres/src/schema.rs`（L50、L523）直接使用 `PostgresSession` 握手缓存的 `server_version`，消除每次采集快照的额外网络往返。

---

### 3.6 子方案 F：UniFFI 契约升级与 macOS 原生壳层适配（`ME1-05`）

#### 3.6.1 UniFFI `tableray_ffi_v1` 增量契约（`engine/crates/ffi/`）

- `FfiDialect` → `FfiEngineKind { MySql, Postgres }`。
- 新增：
  - `FfiSupportTier { Tier1Verified, Tier2CompatibleDegraded, Tier3ReadOnlyFallback }`；
  - `FfiServerVersion { major: u32, minor: u32, patch: u32, raw: String, flavor_code: String, flavor_label: String }`。
- 扩展既有 Record（保持字段清晰、扁平、零逐格跨 FFI）：
  - `FfiCapabilityMatrix`：新增 `engine_kind: FfiEngineKind`、`parsed_version: Option<FfiServerVersion>`、`server_flavor_label: String`、`support_tier: FfiSupportTier`、`degraded_reasons: Vec<String>`，保留 `baseline_verified: bool`；
  - `FfiConnectionTestResult`：新增 `support_tier: Option<FfiSupportTier>`、`server_flavor_label: Option<String>`、`degraded_reasons: Vec<String>`，保留 `baseline_verified: bool`；
  - `FfiDriverDescriptor`：新增 `engine_kind: FfiEngineKind`、`default_port: u16`、`uses_schema_namespace: bool`、`default_schema_name: Option<String>`、`requires_reconnect_on_database_switch: bool`；
  - `FfiRowChangePlan`：新增 `readable_preview_sql: Vec<String>`（与 `preview_sql: Vec<String>` 并列）。
- 修改后执行 `./scripts/gen-bindings.sh` 刷新 `TableRayBridge/Sources/TableRayBridge/Generated/`，严禁手改生成文件。

#### 3.6.2 Swift `TableRayApp` 去硬编码与视觉交互升级（遵守 `DESIGN.md §2.2 & §3.1`）

1. **类型收敛与语法去重**：
   - `AppDialect` 统一重构为 `AppEngineKind`（`case mysql = "MySQL"`、`case postgres = "PostgreSQL"`），并缓存引擎返回的 `[AppEngineKind: AppDriverDescriptor]`（提供内置默认值用于离线预览/单测）。
   - `TableChangePreviewSupport.swift`：删除私有 `formatReadableStep`、`formatInsert`、`formatAssignments`、`quoteIdent`、`qualifiedTable`、`formatLiteral`、`formatRichLiteral`；`RowChangeSqlPreviewFormatter.renderSql` 改为直接返回 `plan.previewSql`（参数化）或 `plan.readablePreviewSql`（预览值），仅保留调用 `DualDialectSqlTokenizer` 的语法高亮逻辑。
   - 清理 `ConnectedWorkspaceController+ExportDump.swift:142`、`ConnectedWorkspaceController+M4.swift:50` 等处对 `.postgres17` 的写死判断，改为 `profile.engineKind.usesSchemaNamespace` / `profile.engineKind.defaultSchemaName`。
   - 更新 `SqlSyntaxScanner`、`SqlSyntaxHighlighter`、`SqlCompletionEngine`、`SchemaCharsetCatalog`、`SchemaDataTypeComboBox`、`PrototypeCatalogs` 切换至 `AppEngineKind`（显示文本同步去版本化，如「MySQL」「PostgreSQL」）。
2. **连接表单与测试横幅（`ConnectionFormView.swift`）**：
   - 「数据库引擎」分段控件展示 `MySQL` / `PostgreSQL`，切换引擎时按 `descriptor.defaultPort` 自动填充默认端口（仅当当前端口为另一引擎默认端口时自动切换，不覆盖用户自定义端口）。
   - `ConnectionTestResultBanner` 连接成功后显示三元状态：**版本与变体**（如 `MySQL 8.0.40` / `MySQL 5.7.44` / `PostgreSQL 12.20`）+ **支持等级徽章**（符号 + 文本 + 系统语义色：`已验证基线` / `兼容降级` / `只读兜底`）+ 若存在降级项则展开精简说明列表。
3. **工作区兼容模式胶囊与禁用原因 Popover（遵守明暗与高对比度红线）**：
   - 当活动会话 `supportTier != .tier1Verified` 时，在 `WorkspaceToolbarView` 状态区（及 `SchemaCompare` 顶部条）展示「兼容模式」或「只读兜底」胶囊：
     - **表面与色彩令牌**：全部经 `DesignSystem/SemanticTokens.swift` 获取（L2 浮起胶囊底、分级语义透明度、`warningAccent` / `infoAccent` + WCAG AA 前景对比度，严禁业务视图硬编码 RGB/Hex）；
     - **三元表达**：`exclamationmark.triangle.fill` / `eye.fill` 图标 + 明确中文标签 + 语义色；
     - **点击 Popover**：使用 L3 表面高程展示真实 `serverVersion`、`serverFlavor`、`supportTier`、全部 `degradedReasons` 以及受限能力的精确 `CapabilityLevel::Unavailable { reason }`；
     - **菜单与按钮统一受控**：通过 `CommandRegistry` 读取 `CapabilityMatrix` 决定启用状态与禁用原因，Swift 侧严禁自行比对版本号字符串；同步清理 [CreateTableSheet.swift](../apps/macos/Packages/TableRayApp/Sources/TableRayApp/SchemaDesigner/CreateTableSheet.swift#L104)、[TablePropertiesEditSheet.swift](../apps/macos/Packages/TableRayApp/Sources/TableRayApp/SchemaDesigner/TablePropertiesEditSheet.swift#L66) 与 [TableSchemaFooterActions.swift](../apps/macos/Packages/TableRayApp/Sources/TableRayApp/SchemaDesigner/TableSchemaFooterActions.swift#L37) 中散落的 `safetyProfile != .readOnlyGuard` 判断，全面改为消费 `capabilityMatrix.singleTableDdl` 与 `plan.eligibility`；
   - **Tier 3 SQL 编辑器顶栏提示**：当活动会话处于 `Tier3ReadOnlyFallback` 时，在 SQL 编辑器顶栏展示「只读兜底：图形写入已禁用，手写 SQL 需自行确认兼容性」（明确告知手写 SQL 仍由 `SafetyProfile` 正交管控）。
   - **外观切换实测红线**：上述所有新增/修改视图须在「跟随系统 / 浅色 / 深色 / 提高对比度」四种外观下实时切换验证，覆盖 `1440×900`、`1280×800`、`1024×700` 三种窗口尺寸。

---

## 4. 多版本 Docker 验收矩阵与双轨 CI 方案（`ME1-06`）

### 4.1 本地与 Nightly 多版本容器矩阵脚本（`scripts/test-dbs-matrix.sh`）

为不拖慢既有 PR 快轨（`scripts/dev-dbs.sh` 固定 `mysql:8.4.4` + `postgres:17.2`），新增独立矩阵脚本 `scripts/test-dbs-matrix.sh`（支持 `--mysql-all` / `--pg-all` / `--all` / `--image <tag>` 逐容器拉起→初始化 `fixtures/` 合成数据→运行 `tableray-acceptance --suite me1`→自动销毁，防止本机同时运行 9 个容器耗尽内存）：

| 引擎 | Docker 测试镜像 | 预期 `SupportTier` | 关键自动化验收断言（`tableray-acceptance --suite me1`） |
|---|---|---|---|
| MySQL 5.7 | `mysql:5.7.44` | `Tier2CompatibleDegraded` | ① 握手成功解析 `5.7.44`；② `ReadOnlyGuard` 验证通过（确认兼容 `tx_read_only` / `transaction_read_only`）；③ `list_databases`/`list_objects`/`browse_table`/`execute_query` 正常；④ 单表与整库 `capture_*_schema_snapshot` **零 `Unknown column` / `Table doesn't exist` 报错**，且 `CHECK_CONSTRAINTS` 显式记入 `uncovered_items`；⑤ `row_edit` 按 `ADR-0001` 锁定回读工作；⑥ `single_table_ddl` 准确降级为 `PlanOnly` |
| MySQL 8.0 | `mysql:8.0.40` | `Tier1Verified` | ① `baseline_verified == true`；② 含生成列、隐藏索引、CHECK 约束的全量目录快照通过；③ 行编辑、并发冲突拦截、单表 DDL、`T05` 同版本比较与导出导入全绿 |
| MySQL 8.4 | `mysql:8.4.4` | `Tier1Verified` | 保持既有全量 `--suite all`（`S3a`、`D02`、`D04`、`D07`、`M2`、`M5`、`TCP RST` 故障注入）零回归 |
| MySQL 9.x | `mysql:9.1` | `Tier2CompatibleDegraded` | ① 握手识别 `9.1.x` 与 `Tier2CompatibleDegraded`；② 目录快照、流式查询、导出与行级并发复核正常 |
| MariaDB 11.4（变体负例/兼容） | `mariadb:11.4` | `Tier3ReadOnlyFallback` | ① 握手**不因缺失 `@@GLOBAL.server_uuid` 崩溃**，正确解析 `ServerFlavor::MariaDb`；② `ReadOnlyGuard` 与只读查询/浏览/导出可用；③ `row_edit == ReadOnly`，`single_table_ddl`/`cross_env_compare`/`import_data == Unavailable`；④ 控制会话 `KILL QUERY` 实例身份校验通过 |
| PostgreSQL 12 | `postgres:12` | `Tier2CompatibleDegraded` | ① `server_version_num` 解析为 `12xxxx`；② `attgenerated`/`indnkeyatts`/`attidentity` 正常采集；③ `ReadOnlyGuard`、Extended Query 解码、取消、导出与行编辑全绿 |
| PostgreSQL 14 | `postgres:14` | `Tier1Verified` | `baseline_verified == true`，全链路读写、DDL、`T05` 比较与取消全绿 |
| PostgreSQL 16 | `postgres:16` | `Tier1Verified` | `baseline_verified == true`，全链路读写、DDL、`T05` 比较与取消全绿 |
| PostgreSQL 17 | `postgres:17.2` | `Tier1Verified` | 保持既有全量 `--suite all`（`S3b`、`D02`、`D04`、`D07`、`M2`、`M5`、`TCP RST` 故障注入）零回归 |
| PostgreSQL 18（前瞻） | `postgres:18`（若环境不可用则标为未验证并以离线单测覆盖） | `Tier2CompatibleDegraded` | 验证 `server_version_num >= 180000` 及虚拟生成列 `attgenerated = 'v'` 均被标为只读不可覆盖且纳入生成列元数据 |

> **Fixture 兼容注意**：MySQL 5.7 初始化合成脚本须避开 8.0+ 专属建表语法（如函数默认值或强制 `utf8mb4_0900_ai_ci` 排序规则），在 `fixtures/me1/` 单独提供一份标准合成初始化 SQL（`mysql-me1-init.sql` 与 `postgres-me1-init.sql`），确保 5.7 / 8.0 / 8.4 / 9.1 / MariaDB 与 PG 12–18 均可顺利初始化。

### 4.2 CI 双轨分工

- **PR 阻断快轨（约 3–5 分钟，零变慢）**：
  - `./scripts/check.sh`（含新增的 `tableray-runtime` 零 `EngineKind` 分支守卫 + SQLite `V001/V004/V005 -> V006` 迁移单测 + `v99` 拒写单测 + `schema_v=1/2` 清单单测）；
  - `./scripts/test-dbs.sh --all`（固定 `mysql:8.4.4` + `postgres:17.2`）。
- **Nightly / 手动 `workflow_dispatch` / 发版前多版本矩阵轨（`.github/workflows/multi-version-matrix.yml`）**：
  - 使用 GitHub Actions `strategy.matrix` 并行跑通上表全部 MySQL / MariaDB / PostgreSQL 镜像（对全部 `Tier1Verified` 版本含代表性 `TCP RST` 故障注入验收），发版打 Release tag 前须全绿并上传验收日志。

---

## 5. 开发卡拆解与逐卡验收标准（`ME1-00` ～ `ME1-06`）

每轮实现严格聚焦**单张开发卡**，完成后立即运行对应门禁并回写第 7 节台账：

### `ME1-00` 上游权威文档同步与 `ADR-0014` 立项
- **前置依赖**：无（本阶段绝对前置门禁）。
- **涉及文件**：`docs/adr/0014-engine-kind-version-decoupling-and-tiered-degradation.md`、`GLOSSARY.md`、`blueprint.md`、`DESIGN.md`、`dev-landing.md`。
- **核心交付**：按 §3.1 完整同步术语、能力矩阵降级语义、SPI 拓扑、SQLite `V006` 契约与 macOS 兼容模式 UI 规范。
- **验收标准**：五份文档交叉引用一致、无禁用同义词、符合 `AGENTS.md` 权威层级。

### `ME1-01` 领域契约重构与无 I/O SPI 完备化
- **前置依赖**：`ME1-00`。
- **涉及文件**：`engine/crates/domain/src/{identity,version,capability,session,spi,sql_lexer,compare,export,connection,lib}.rs`。
- **核心交付**：
  1. 引入 `EngineKind`、`ServerFlavor`、`ServerVersion`（含全边界解析单测，覆盖 MariaDB `5.5.5-10.x` 前缀、PG `server_version_num`、PG 18 等）、`SupportTier`、`EngineFeatureFlags`；
  2. 实现确定性 `CapabilityMatrix::derive_from_probe` 与防提权 `with_safety_profile_cap`；
  3. 定义 `DialectSyntax`（含 `SqlLexerProfile`）、`DialectDdlPlanner`、`EngineRegistration`，并将 `DialectNormalizer` / `DialectSqlEmitter` / `DialectSqlDumpEmitter` 统一迁移至 `EngineKind`；
  4. 升级 `validate_compare_compatibility`（同引擎同主次版本 + `SupportTier` 门控）与 `SanitizedProfileExport` `serde(alias)` 兼容。
- **验收标准**：`cargo test -p tableray-domain` 与 `scripts/check-boundaries.sh` 全绿（`tableray-domain` 依然零 `tokio`/零 I/O）。

### `ME1-02` 清零 `tableray-runtime` 方言硬编码与 CI 守卫
- **前置依赖**：`ME1-01`。
- **涉及文件**：`engine/crates/runtime/src/{lib,session/mod,grid/plan,schema/plan,schema/apply,schema/compare,transfer/export,transfer/sql_codec,transfer/copy_as,connection/mod,storage/mod,storage/m5}.rs`、`engine/crates/mysql/src/{lib,syntax,ddl_planner}.rs`、`engine/crates/postgres/src/{lib,syntax,ddl_planner}.rs`、`scripts/check-boundaries.sh`。
- **核心交付**：
  1. 在 `tableray-mysql` 与 `tableray-postgres` 实现 `DialectSyntax`、`DialectDdlPlanner`（含 `EngineFeatureFlags` 校验告警）与 `registration() -> EngineRegistration`；
  2. 清理 `tableray-runtime` 全部 10 处方言硬编码分支，在 `grid/plan.rs` 生成 `RowChangePlan.readable_preview_sql`，并在 `apply_row_change_plan` / `apply_single_table_ddl_plan` / `import_csv` 落地基于握手缓存 `CapabilityMatrix` 的零往返硬门控（以及 `preview/prepare_single_table_ddl_plan` 对 Tier 2/3 标注 `BlockedByPolicy`）；
  3. 升级 `connection/mod.rs` 为 `schema_v=2` 导出、`schema_v ∈ {1, 2}` 导入；
  4. 在 `scripts/check-boundaries.sh` 落地 `runtime` 零 `EngineKind::` 匹配守卫。
- **验收标准**：`./scripts/check.sh --engine-only` 全绿；`rg "EngineKind::(MySql|Postgres)" engine/crates/runtime/src/` 非测试代码为 0 命中。

### `ME1-03` 本地 SQLite `V006` 不可变迁移与升降级演练
- **前置依赖**：`ME1-01`（可与 `ME1-02` 并行）。
- **涉及文件**：`engine/crates/runtime/migrations/V006__multi_engine_dialect.sql`、`engine/crates/runtime/src/storage/{mod,m5}.rs`、`fixtures/sqlite/seed_v5.sql`。
- **核心交付**：
  1. 编写不可变 `V006__multi_engine_dialect.sql`（`V001..V005` 零修改），将 3 张表 `dialect` 列统一更名为 `engine_kind`、放宽为非空 `CHECK` 并归一化 `'mysql84' -> 'mysql'`、`'postgres17' -> 'postgres'`；`storage` 读取层遇到未知 slug 严格返回 `ErrorCategory::Protocol`；
  2. 在 `open_and_migrate_db` 实现事务外 `PRAGMA foreign_keys = OFF` → 事务内重建 + `PRAGMA foreign_key_check` → 恢复 `PRAGMA foreign_keys = ON`，保障 `workspace_layouts` / `saved_queries` / `recent_sql_files` 零级联误删；
  3. 补齐 `seed_v5.sql` 及 `v1/v4/v5 -> v6` 备份/完整性单测与 `v99` 字节级零改写拒写单测。
- **验收标准**：`cargo test -p tableray-runtime storage` 全绿；实盘验证备份文件权限 `0600`、关联子表行数零流失、`v99` 文件 SHA-256 零变更。

### `ME1-04` MySQL & PostgreSQL 驱动多版本探测、目录路由与分层降级
- **前置依赖**：`ME1-01`。
- **涉及文件**：`engine/crates/mysql/src/{session,metadata,schema,normalizer,dump}.rs`、`engine/crates/postgres/src/{session,metadata,schema,normalizer,dump}.rs`。
- **核心交付**：
  1. MySQL：握手通用探测 + `server_uuid`/`server_id` 实例身份路由（含 `MySqlCancelHandle`）+ `tx_read_only`/`transaction_read_only` 三处统一路由 + `STATISTICS`/`CHECK_CONSTRAINTS`/`GENERATION_EXPRESSION` 版本路由 + 旧版认证/TLS 诊断增强；
  2. PostgreSQL：握手单次查询 `server_version_num` 与 `version()` 并缓存 + `attgenerated`/`indnkeyatts`/`attidentity`/`relrowsecurity` 版本路由 + 非官方变体 `information_schema` 只读回退 + **修复 PG 18 虚拟生成列 `attgenerated = 'v'` 漏判**；
  3. 双驱动统一调用 `CapabilityMatrix::derive_from_probe` 产出精准 `SupportTier` 与 `degraded_reasons`。
- **验收标准**：双驱动单测与 `./scripts/test-dbs.sh --all`（基线 MySQL 8.4 + PG 17）全绿。

### `ME1-05` UniFFI 契约刷新与 macOS 原生界面适配
- **前置依赖**：`ME1-02`、`ME1-03`、`ME1-04`。
- **涉及文件**：`engine/crates/ffi/src/*.rs`、`apps/macos/Packages/TableRayBridge/Sources/TableRayBridge/Generated/`、`apps/macos/Packages/TableRayApp/Sources/TableRayApp/**`、`apps/macos/Packages/TableRayApp/Tests/**`。
- **核心交付**：
  1. 更新 `tableray_ffi_v1` 契约并运行 `./scripts/gen-bindings.sh`；
  2. `TableRayApp` 全面切换至 `AppEngineKind`、`AppSupportTier`、`AppDriverDescriptor`；
  3. 删除 `TableChangePreviewSupport.swift` 重复方言格式化代码，改读 `plan.readablePreviewSql`；将 `CreateTableSheet` / `TablePropertiesEditSheet` / `TableSchemaFooterActions` 中散落的 `safetyProfile != .readOnlyGuard` 判断统一改为消费 `capabilityMatrix.singleTableDdl` 与 `plan.eligibility`；
  4. 更新 `ConnectionFormView`（引擎去版本化、测试结果版本+支持档位横幅）、工作区/比较页「兼容模式 / 只读兜底」胶囊及 Popover，以及 Tier 3 SQL 编辑器顶栏风险提示（严格遵守 `DESIGN.md §2.2 & §3.1` 动态外观令牌）。
- **验收标准**：`./scripts/check.sh`（含 `swiftformat`、`swiftlint --strict`、`swift test`、`gen-bindings.sh --check`）全绿；在 `1440×900 / 1280×800 / 1024×700` 与浅色/深色/提高对比度下完成交互与外观自检。

### `ME1-06` 多版本 Docker 矩阵验收、双轨 CI 与三维证据签收
- **前置依赖**：`ME1-05`。
- **涉及文件**：`fixtures/me1/{mysql,postgres}-me1-init.sql`、`scripts/test-dbs-matrix.sh`、`engine/crates/acceptance/src/me1_matrix.rs`、`.github/workflows/multi-version-matrix.yml`、`docs/acceptance/ME1.md`。
- **核心交付**：
  1. 落地 `me1_matrix` 无界面验收套件与 `scripts/test-dbs-matrix.sh`；
  2. 逐容器实测 MySQL `5.7.44 / 8.0.40 / 8.4.4 / 9.1`、MariaDB `11.4`、PostgreSQL `12 / 14 / 16 / 17.2`（及 PG `18` 如镜像可得，缺失则如实标注「未验证」并附离线单测覆盖）；
  3. 补跑基线 `./scripts/test-dbs.sh --all`（含 TCP RST 故障注入与 M5 黄金快照一致性）；
  4. 产出三维验收报告 `docs/acceptance/ME1.md`（专业能力 + 原生交互 + Rust 核心证据）并完成本计划第 7 节签收。
- **验收标准**：全量 `./scripts/check.sh`、`./scripts/test-dbs.sh --all` 与 `./scripts/test-dbs-matrix.sh --all` 全绿，零阻断级缺陷。

---

## 6. 风险台账与防回归措施

| 风险项 | 严重度 | 触发场景 | 预防与缓解措施 |
|---|---|---|---|
| **SQLite `V006` 重建 `connection_profiles` 触发外键级联清空子表** | 极高 | `PRAGMA foreign_keys = ON` 下执行 `DROP TABLE connection_profiles` | 在事务外关闭 `PRAGMA foreign_keys = OFF`，事务内完成重建并强制执行 `PRAGMA foreign_key_check` 断言 0 行，事务结束后恢复 `ON`；用 `seed_v5.sql` 覆盖全部 3 张外键子表行数断言 |
| **旧版本缺少目录视图导致结构比较误报 `DROP` 破坏性语句** | 极高 | MySQL 5.7 无 `CHECK_CONSTRAINTS` 或低版本 PG 缺系统列 | 缺失目录查询一律记录到 `uncovered_items`；`Tier3` 引擎强制 `cross_env_compare = Unavailable`；同主次版本门控永不放行跨大版本比较 |
| **PG 18 虚拟生成列被误判为可写列引发覆盖或写入失败** | 高 | 既有 `schema.rs` 仅判 `attgenerated == "s"` | `ME1-04` 改为 `!attgenerated.trim().is_empty()` 并显式区分 `"STORED"` / `"VIRTUAL"`，行编辑网格强制只读 |
| **黄金快照摘要或历史 JSON 导入因 `Dialect -> EngineKind` 失效** | 中高 | 反序列化 `fixtures/snapshots/*.json` 或 1.0 导出的 `schema_v=1` 连接清单 | `EngineKind` 与 `SanitizedProfileExport` 均挂 `#[serde(alias = ...)]`；单测显式锁定 1.0 历史 JSON 文本样本永不破损 |
| **MySQL 5.7 / 8.0 / 8.4 认证插件与旧 TLS 行为差异引发连接困惑** | 中 | MySQL 5.7 默认 `mysql_native_password` 与 TLS 1.2 | 在 `map_mysql_error` 提供精确归因与下一步指引；坚持四档 `TlsPolicy` 永不静默降级 |
| **后续改动再次在 `tableray-runtime` 引入 `EngineKind` 硬编码** | 中 | 开发者图省事在 `runtime` 中加 `if engine_kind == ...` | 在 `scripts/check-boundaries.sh` 增加静态源码检查，PR 阶段直接 CI 阻断 |
| **本机或 CI 缺少部分冷门 Docker 镜像（如 `postgres:18`）** | 低 | 离线或镜像尚未正式发布 | 严守 `AGENTS.md` 诚实交付红线：无实机镜像项如实标为「未验证」并附离线版本路由单测，绝不伪造容器输出 |

---

## 7. 动态执行台账

> 每完成一张开发卡，按 `AGENTS.md` 要求原位更新状态、验证命令结果、验收文档链接与阻断项。

| 开发卡 | 标题 | 状态 | 验证证据与验收文档 | 阻断项 / 备注 |
|---|---|---|---|---|
| `ME1-00` | 上游权威文档同步与 `ADR-0014` 立项 | `已完成` | [GLOSSARY.md](../GLOSSARY.md) · [ADR-0014](adr/0014-engine-kind-version-decoupling-and-tiered-degradation.md) · [blueprint.md](../blueprint.md) · [DESIGN.md](../DESIGN.md) · [dev-landing.md](../dev-landing.md) 全部同步 | 编码前置门禁已清空 |
| `ME1-01` | 领域契约重构与无 I/O SPI 完备化 | `已完成` | `cargo test -p tableray-domain`（28/28 通过）· `cargo clippy -p tableray-domain --all-targets -- -D warnings` · `./scripts/check-boundaries.sh` 全绿 | 保留 V1 `schema_digest` 域标签与 `serde(alias)` 兼容 |
| `ME1-02` | 清零 `tableray-runtime` 方言硬编码与 CI 守卫 | `已完成` | `cargo test -p tableray-runtime`（41/41 通过）· `./scripts/check-boundaries.sh` 第 4 项守卫通过（非测试区 0 处 `EngineKind::(MySql\|Postgres)`） | 新增 `RowChangePlan.readable_preview_sql`、`schema_v=2` 导出及握手缓存写入口零往返硬门控 |
| `ME1-03` | 本地 SQLite `V006` 不可变迁移与升降级演练 | `已完成` | `V006__multi_engine_dialect.sql` + `fixtures/sqlite/seed_v5.sql`；`v1/v4/v5 -> v6`（3 张外键子表行数零流失、`0600` 备份）与 `v99` 零字节拒写、未知 slug 返回 `ErrorCategory::Protocol` 单测全绿 | `V001..V005` 保持不可变零修改 |
| `ME1-04` | MySQL & PostgreSQL 驱动多版本探测、目录路由与分层降级 | `已完成` | `cargo test -p tableray-mysql`（8/8）· `cargo test -p tableray-postgres`（10/10，含 PG 18 `attgenerated='v'` 虚拟生成列单测）· 基线 `./scripts/test-dbs.sh --all` 全绿 | 已实测 MySQL 5.7/8.0/8.4/9.1、MariaDB 11.4、PG 12/14/16/17.2/18 |
| `ME1-05` | UniFFI 契约刷新与 macOS 原生界面适配 | `已完成` | `./scripts/gen-bindings.sh --check` 零漂移 · `swiftformat --lint`（0/218）· `swiftlint lint --strict`（0 违规/217）· `swift test`（91/91 通过，含 `MultiEnginePhase1Tests` 与 `M5SchemaCompareParityTests`） | 桌面三断点 × 四外观真机截图目视审查标为「未验证」，待人工 GUI 核验 |
| `ME1-06` | 多版本 Docker 矩阵验收、双轨 CI 与三维证据签收 | `已完成` | [docs/acceptance/ME1.md](acceptance/ME1.md) · `./scripts/test-dbs.sh --all` 全绿 · `./scripts/test-dbs-matrix.sh --all`（9/9 通过）+ `postgres:18`（18.7 实测通过，含虚拟生成列验证）· `.github/workflows/multi-version-matrix.yml` 已落地 | 无阻断项；GUI 实机视觉目视项已在验收文档如实标注「未验证」 |
