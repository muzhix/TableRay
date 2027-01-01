# TableRay M5 阶段详细技术方案与实施计划（plan-m5.md）

> M5 · 跨环境审查与内测（0.9）：围绕 `blueprint.md §7` 与 `§14 M5` 交付 **`T05` 同方言同版本跨环境结构比较（MySQL 8.4 ↔ 8.4、PostgreSQL 17 ↔ 17）**——覆盖整库/Schema 级批量结构快照采集、双引擎强类型方言规范化器（`DialectNormalizer` / `DialectSqlEmitter` SPI）、确定性差异引擎与候选改名人工二选一裁决、`PlanOnly` 迁移脚本包与预检查询原子导出、桌面端与无界面双库黄金快照字节级一致性验证、独立专用跨环境比较工作区（方向锁定/反转重置/元数据过滤/宽窄窗双态/明暗与高对比度全适配）；同步完成全站可访问性与窄窗覆盖、本地 SQLite 旧版升级备份与降级拒写演练、`DESIGN.md §8.2 R4 · 比较` 视觉评审及 5 名试用者安全理解零误判内测，为 `M6`（1.0 稳定发布）收口铺平道路。

| 元信息 | 内容 |
|---|---|
| **阶段编号** | `M5`（跨环境审查与内测 · `0.9`） |
| **文档版本** | `Plan M5 V1.1` |
| **编制日期** | `2027-01-01` |
| **权威层级** | `blueprint.md > DESIGN.md > dev-landing.md > plan-*.md > code` |
| **依据文档** | [blueprint.md](../blueprint.md)（V1.2） · [DESIGN.md](../DESIGN.md)（V1.2） · [dev-landing.md](../dev-landing.md)（V1.2） · [GLOSSARY.md](../GLOSSARY.md) · [AGENTS.md](../AGENTS.md) · [plan-m4.md](plan-m4.md) |
| **关联设计文档** | [appearance-and-settings-design.md](appearance-and-settings-design.md) · [schema-designer-design.md](schema-designer-design.md) · [schema-apply-and-ddl-preview-redesign.md](schema-apply-and-ddl-preview-redesign.md) |
| **关联 ADR** | [ADR-0001](adr/0001-row-level-loaded-column-conflict-verification.md) · [ADR-0002](adr/0002-verification-items-and-object-write-gating.md) · [ADR-0003](adr/0003-uniffi-pull-event-stream-and-opaque-batch-payload.md) · [ADR-0004](adr/0004-thin-xcodeproj-with-local-swiftpm-app-package.md) · [ADR-0007](adr/0007-mysql-8-4-driver-and-tls-verification.md) · [ADR-0008](adr/0008-postgres-17-driver-and-extended-query.md) · [ADR-0011](adr/0011-openssh-tunnel-and-askpass.md) · [ADR-0012](adr/0012-schema-compare-spi-and-plan-only-boundary.md) |
| **参考工时** | `120～210 h`（双引擎，单人 + AI 协作口径，对齐 `dev-landing.md §13.1`） |
| **阶段状态** | `M5-01～M5-11 工程实现与自动化验收已通过；M5-12 的 R4 真机截图评审与 5 人内测待人工执行` |

> 本文档受 [AGENTS.md](../AGENTS.md) 约束，既是 M5 的详细工程技术方案，也是本阶段的动态执行台账；每完成一张开发卡，须在第 7 节原位更新完成状态、实测证据、验收文档链接与阻断项。

---

## 1. 现状核对：M4 交接基线与 M5 范围边界

### 1.1 M4 交接基线与 M5 可直接复用的存量资产

经核对当前仓库 `main`（`HEAD` 已完成 M4 全部工程功能卡、双语 README 与明暗外观体系升级）及 `plan-m4.md`，M5 可直接复用的核心底座与须同步收口的衔接点如下：

| 维度 | 仓库已有资产（直接复用） | M5 增量建设重点 |
|---|---|---|
| **强类型结构元数据模型** | `tableray-domain/src/schema.rs` 已定义 `TableSchemaSnapshot`、`DialectTableMeta`、`ColumnSchemaSpec`、`DialectColumnMeta`、`IndexSchemaSpec`、`DialectIndexMeta`、`ForeignKeySpec`、`CheckConstraintSpec`、`TriggerSummary`、`UncoveredSchemaItem` 与 `compute_schema_snapshot_digest` | 扩展整库/Schema 级 `DatabaseSchemaSnapshot` 容器、强类型规范化中间模型、`SchemaDiff`、`RenameCandidate`、`MigrationPlan`、`PrecheckItem` 与 `DialectNormalizer` / `DialectSqlEmitter` SPI（严格保持 `tableray-domain` 零 I/O、`tokio`-free） |
| **双引擎元数据采集** | `tableray-mysql/src/schema.rs` 与 `tableray-postgres/src/schema.rs` 已实现单表精确采集（MySQL `information_schema`；PG `pg_catalog` + `format_type()` + `pg_get_indexdef()`） | 新增**批量整库 / Schema 快照采集**（固定 `6–8` 条批量 catalog SQL，零 N+1 查询），并把权限不可见对象、PG RLS/分区/扩展/函数/部分或表达式索引、MySQL 外键/触发器/分区/表达式索引精确分流至 `uncovered_items` |
| **单表 DDL 生成与方言引用** | `runtime/src/schema/plan.rs` 已实现 M3/M4 全绿的双引擎 `SingleTableDdlPlan`（`CREATE TABLE` / `ALTER TABLE` / `CREATE INDEX`、类型感知默认值引号规则与安全标识符校验） | 保留 M3/M4 已验证的 T04 `SingleTableDdlPlan` 编排不动，抽离标识符引用、默认值格式化、列定义片段等共享方言 SQL 原语；T05 跨环境迁移 SQL 与预检查询收口至 `DialectSqlEmitter` SPI（分别实现于 `tableray-mysql` 与 `tableray-postgres`，见 [ADR-0012](adr/0012-schema-compare-spi-and-plan-only-boundary.md)），保持 7-crate DAG 零违规 |
| **本地 SQLite 存储与迁移** | `runtime/src/storage/` 已具备单写通道、`V001–V004` 不可变迁移、升级前自动备份（`tableray.db.bak-v<old>-<ts>`）与降级拒写保护；`V001` 已建好 `schema_snapshots` 与 `change_plans(plan_kind='migration')` 两张表 | 落地 `schema_snapshots` 与 `change_plans(plan_kind='migration')` 读写（任一端为 `Protected`/`ReadOnlyGuard` 时禁止自动落盘），追加极简 `V005__m5_schema_compare_indexes.sql`；修复 `open_and_migrate_db` 先写 `PRAGMA journal_mode = WAL` 再校验 `user_version` 的问题；以 `fixtures/sqlite/` 纯文本可审计 `.sql` 种子在测试期实盘生成 `v1`/`v4`/`v99` SQLite 文件，验证升级备份、零丢失与高版本字节级零改写拒写 |
| **macOS 视觉与场景壳层** | `DesignSystem/` 已完成明暗外观切换、四层高程令牌（L0–L3）、分级语义透明度、`interactiveAccent` 解耦、`AppCodePreviewBox` / `ReadOnlySqlCodeView` 单源 SQL 语法色板与 `ModalSheetDesignSystem`；`TableRayAppScenes.swift` 已落地单例连接中心 + 多工作窗口拓扑 | 新增独立专用场景 `TableRaySceneID.schemaCompare`（`WindowGroup(for: SchemaCompareLaunchPayload.self)`）与全新 `SchemaCompare/` 模块；全量对齐 `DESIGN.md §3.1` 与 `§8`，并补齐全站 VoiceOver、高对比度、减少动态效果与窄窗适配 |
| **测试与双库验收衔接** | `tableray-acceptance` 已内嵌 `mysql:8.4.4`、`postgres:17.2` 与 `tcp_fault_proxy` 验收套件，`scripts/test-dbs.sh` 统一入口已就绪 | 新增 `m5_t05_compare` 真实双库比较/副本应用重比套件与离线黄金快照一致性比对；在宿主机 Docker 环境下同步补跑全量 `./scripts/test-dbs.sh --all` 与 `M4-10` 联测，确保不带未验证盲区进入 M6 |

### 1.2 M5 范围边界（严格防膨胀）

| M5 必交付（Do） | M5 明确不做（Don't，留待 M6 / 1.x） |
|---|---|
| 同方言同主次版本跨环境结构比较：MySQL `8.4.x ↔ 8.4.x`、PostgreSQL `17.x ↔ 17.x`（仅放行补丁号差异）；跨异构方言及跨主次版本均在入口硬拒绝 | 跨异构方言结构比较（如 MySQL ↔ PostgreSQL）及跨大版本结构比较（如 MySQL 8.0 ↔ 8.4、PG 16 ↔ 17，1.0 入口硬拒绝） |
| 原生支持**库级 / Schema 级全表与索引比较**（MySQL 为目标库全表；PG 为单 Schema 或整库非系统 Schema），并支持表右键快捷进入（首次仅采目标单表秒级直达，点击「展开整库/Schema」时按需批量采集上级范围） | 视图、存储过程、函数、事件、自定义扩展、已有表 `PRIMARY KEY` 结构变更、`CHECK` 约束、生成列、`FULLTEXT`/`SPATIAL` 索引的自动迁移 DDL（1.0 统一显式单列于 `UnsupportedOrUncovered`，绝不静默遗漏）；列物理顺序（`ordinal`）差异忽略不报 |
| 双引擎 `DialectNormalizer`：过滤 `AUTO_INCREMENT`/序列当前值噪声、折叠等价默认/类型别名/显示宽度/`search_path`；元数据差异（注释/非默认排序规则）显式分层且支持过滤开关（隐藏即同步取消勾选） | 自动将“删列 A + 增列 B”静默判定为 `RENAME COLUMN` 或自动“删旧建新”（必须归入 `RenameCandidates` 默认不选、人工三态裁决） |
| **`PlanOnly` 交付**：生成不可变 `MigrationPlan`、前置校验查询清单（`PrecheckItem`）、确定性迁移 SQL（单差异单语句）与未处理项清单，支持原子导出迁移包；允许 `ReadOnlyGuard` 作为源端或目标端；**任一端为 `Protected` / `ReadOnlyGuard` 时快照与计划不自动落盘 SQLite**；**页面无跨环境直接执行按钮** | 跨环境一键直写/分步受控同步执行（留待 1.x）、在 M5 重构重写既有 T04 `SingleTableDdlPlan` 编排、**T07** 跨库数据比较与同步（留待 1.x）、ER 图正逆向建模（留待 1.x） |
| 双库黄金快照（`fixtures/snapshots/`）经桌面端调用链与无界面 `tableray-acceptance` 产出的差异、风险、依赖序与 SQL **字节级一致** | 面向终端用户的独立 `tableray-cli` / `tableray-mcp` 分发（1.x 复用同一引擎契约） |
| 全站深浅色 / 提高对比度 / 减少动态效果 / VoiceOver / 中文 IME / 窄窗（`1024×700`）覆盖 + SQLite 旧版升级迁移与降级拒写演练 | Apple Developer ID 正式签名、公证、干净账户安装演练与 10 开发日 30 任务稳定发布验收（属 M6） |
| `DESIGN.md §8.2 R4 · 比较` 视觉评审 + **5 名试用者独立安全理解内测**（“将写哪个库 / 是否已生效 / 下一步能否重试”三项零误判） | 公开对外发布或自动更新框架集成（属 M6 / 1.x） |

---

## 2. M5 总体架构与推进主线

### 2.1 模块演进全景（零违规维持 7-Crate DAG 与薄壳 SwiftPM）

M5 严格遵守 `scripts/check-boundaries.sh` 锁定的 Rust 7-crate 依赖方向：**不新增 crate，`tableray-runtime` 仍仅依赖 `tableray-domain`**。所有方言差异化规则通过 `tableray-domain` 中的纯同步 SPI Trait（`DialectNormalizer`、`DialectSqlEmitter`）由 `tableray-mysql` 与 `tableray-postgres` 各自实现，并由组装层（`tableray-ffi` 与 `tableray-acceptance`）在初始化 `CoreEngineFacade` 时注入：

```mermaid
flowchart TB
    subgraph Swift["macOS 原生壳层 (TableRayApp SwiftPM 包)"]
        Scene["App/TableRayAppScenes (新增独立专用 schemaCompare WindowGroup)"]
        UI["SchemaCompare/ (顶部方向锁定条 / 差异树 / 候选改名裁决 / 详情Diff / SQL与预检预览 / 窄窗双态)"]
        Entry["ObjectBrowser & Workspace & ConnectionCenter (右键 与其他环境比较 / ⌘K 命令总线)"]
        A11y["全站可访问性 & 外观一致性 (VoiceOver / 高对比度 / 减少动态效果 / 1024×700 窄窗)"]
        EC["Services/EngineClientM5 (唯一 import TableRayBridge)"]
    end

    subgraph Engine["Rust 核心引擎 (7-Crate DAG 零新增边)"]
        FFI["tableray-ffi (注入双驱动 + 双 Normalizer + 双 SqlEmitter，暴露 M5 UniFFI 契约)"]
        RT_CMP["tableray-runtime::schema::compare & migration (通用差异树 / 候选改名 / 确定性排序 / 迁移包原子导出)"]
        RT_STO["tableray-runtime::storage (schema_snapshots / change_plans 持久化 + V001→V005 升级与降级保护)"]
        DOM["tableray-domain (OPEN · DatabaseSchemaSnapshot / SchemaDiff / RenameCandidate / MigrationPlan / Normalizer & Emitter SPI)"]
        MYSQL["tableray-mysql (批量 information_schema 快照 + MySqlNormalizer + MySqlMigrationEmitter)"]
        PG["tableray-postgres (批量 pg_catalog 快照 + PostgresNormalizer + PostgresMigrationEmitter)"]
    end

    subgraph Acc["tableray-acceptance & fixtures/"]
        FIX["fixtures/snapshots/ (MySQL 8.4 & PG 17 黄金快照 JSON) + fixtures/sqlite/ (v1/v4/v99 纯文本 SQL 种子)"]
        ACC["m5_t05_compare (双库在线比较 / 临时副本执行重比 / 离线一致性 / SQLite 升降级演练)"]
    end

    Scene --> UI
    Entry --> Scene
    UI --> EC
    A11y -.-> UI
    EC --> FFI
    FFI --> RT_CMP
    FFI --> MYSQL
    FFI --> PG
    RT_CMP --> RT_STO
    RT_CMP --> DOM
    MYSQL --> DOM
    PG --> DOM
    ACC --> RT_CMP
    ACC --> MYSQL
    ACC --> PG
    ACC --> FIX
```

### 2.2 关键路径与推进拓扑

M5 无新增高风险系统级技术尖刺（`S1–S6` 已在 `M0–M4` 全部清零），主线按「**契约与双引擎快照/规范化 → 差异引擎与迁移包导出 → FFI 绑定与专用比较 UI → 可访问性/存储迁移演练 → 双库/离线一致性与 R4/5 人内测**」五阶段收敛推进：

```mermaid
flowchart LR
    subgraph P1["阶段一 · 领域契约与双引擎批量采集/规范化"]
        M501["M5-01 领域契约与 DialectNormalizer/Emitter SPI"]
        M502["M5-02 MySQL 8.4 批量快照、规范化器与 SQL 生成器"]
        M503["M5-03 PostgreSQL 17 批量快照、规范化器与 SQL 生成器"]
    end

    subgraph P2["阶段二 · 确定性差异引擎、迁移包与持久化"]
        M504["M5-04 通用差异引擎、候选改名配对与确定性排序"]
        M505["M5-05 MigrationPlan、预检查询、原子导出与快照落库"]
    end

    subgraph P3["阶段三 · FFI 边界与专用跨环境比较工作区 UI"]
        M506["M5-06 tableray_ffi_v1 M5 契约与 Swift EngineClientM5"]
        M507["M5-07 独立比较窗口场景、双端选择器与顶部方向锁定/反转重置"]
        M508["M5-08 差异树、候选改名裁决、详情 Diff 与迁移包导出 UI"]
    end

    subgraph P4["阶段四 · 可访问性覆盖与 SQLite 迁移演练"]
        M509["M5-09 全站可访问性、窄窗双态与明暗/高对比度审计"]
        M510["M5-10 本地 SQLite V001→最新升级备份与高版本降级拒写演练"]
    end

    subgraph P5["阶段五 · 双库/离线一致性验收、R4 评审与 5 人内测"]
        M511["M5-11 双库 T05 闭环、黄金快照字节级一致性与全量回归"]
        M512["M5-12 R4 比较视觉评审、5 人安全理解内测与 M6 准入签收"]
    end

    M501 --> M502
    M501 --> M503
    M501 --> M504
    M502 --> M505
    M503 --> M505
    M504 --> M505
    M505 --> M506
    M506 --> M507
    M507 --> M508
    M508 --> M509
    M505 --> M510
    M508 --> M511
    M509 --> M511
    M510 --> M511
    M511 --> M512
```

---

## 3. 详细技术方案

### 3.1 子方案 A：双引擎批量结构快照采集与权限/缺失分离（`M5-01`、`M5-02`、`M5-03`）

#### 3.1.1 整库 / Schema 级快照契约（`tableray-domain/src/compare.rs`）

复用 M4 已完备的 `TableSchemaSnapshot` 作为每张表的强类型骨架，新增整库/Schema 作用域与容器模型：

```rust
/// 采集范围：MySQL 仅绑定 database；PostgreSQL 支持单 Schema 或整库全部非系统 Schema。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SnapshotScopeKind {
    /// MySQL 目标库全表；或 PostgreSQL 整库全部非系统 Schema。
    WholeDatabase,
    /// PostgreSQL 单个指定 Schema（如 "public"、"billing"）。
    SingleSchema { schema_name: String },
    /// 单表快捷入口：首次仅采集该单表（秒级直达，若目标库/Schema 有权限但该表不存在则返回空 tables[]）；
    /// 点击「展开整库/Schema」时再按需触发 WholeDatabase / SingleSchema 批量采集。
    SingleTable {
        schema_name: Option<String>,
        table_name: String,
    },
}

/// 比较一端（源端或目标端）的纯身份与版本锚点（严禁混入名称/标签等展示字段，确保展示变更不作废快照）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompareEndpointIdentity {
    pub connection_id: ConnectionId,
    pub config_revision: u64,
    pub account_context: String,
    pub dialect: Dialect,
    pub dialect_version: String,
    pub database: String,
    pub schema: Option<String>, // PostgreSQL 单 Schema 比较时填充；整库/MySQL 为 None
}

/// 比较一端的展示与安全护栏上下文（用于 UI 展示、审计头与落盘门控，不参与 schema_digest 与离线一致性摘要）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompareEndpointDisplay {
    pub connection_name: String,
    pub environment_tag: EnvironmentTag,
    pub safety_profile: SafetyProfile,
}

/// 整库 / Schema 级强类型结构快照（同时作为在线比较输入与离线黄金样本序列化格式）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatabaseSchemaSnapshot {
    pub schema_v: u32,                       // 固定为 1，保障离线快照向后演进可校验
    pub snapshot_id: String,                 // 前缀 ULID: snap_01J...
    pub endpoint: CompareEndpointIdentity,
    pub display: CompareEndpointDisplay,
    pub scope: SnapshotScopeKind,
    pub snapshot_revision: u64,
    pub schema_digest: String,               // 基于规范排序表列表计算的确定性摘要（忽略 display、captured_at 与运行态计数）
    pub captured_at: String,                 // UTC RFC 3339（参与审计展示，不参与离线字节级 SQL 比较）
    /// 按 `(schema.unwrap_or(""), table_name)` 确定性升序排列的全部可见普通表快照。
    pub tables: Vec<TableSchemaSnapshot>,
    /// 库级 / Schema 级未覆盖项（视图、函数、触发器、扩展、权限不可见对象等）。
    pub uncovered_items: Vec<UncoveredSchemaItem>,
    /// 权限缺口记录：显式区分「当前账号无权查看」与「对象不存在」（blueprint.md §4.2）。
    pub permission_gaps: Vec<SchemaPermissionGap>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SchemaPermissionGap {
    pub scope_label: String,                 // 如 "information_schema.TRIGGERS" 或 "schema:audit"
    pub object_name: Option<String>,
    pub reason: String,
}
```

#### 3.1.2 批量零 N+1 采集策略（避免多表库卡顿）

在 `DriverSession` SPI（`tableray-domain/src/spi.rs`）新增 `capture_database_schema_snapshot(&mut self, scope: &DatabaseSnapshotScope)`，在双驱动中采用**固定次数的批量 catalog 查询**，而非逐表循环查库：

1. **MySQL 8.4（`tableray-mysql/src/schema.rs`，固定 7 次批量 SQL）**：
   - 校验目标库可见性（`SELECT SCHEMA_NAME FROM information_schema.SCHEMATA WHERE SCHEMA_NAME = ?`）；若库本身无权限或不存在，明确返回 `ErrorCategory::Permission`（绝不伪装为 0 张空表导致误生成全库建表/删表差异！）；
   - 批量读取目标库下所有基表（`TABLE_TYPE = 'BASE TABLE'`）：`TABLES` + `COLLATION_CHARACTER_SET_APPLICABILITY`；同时统计 `TABLE_TYPE = 'VIEW'` 数量与名称直接归入 `uncovered_items(category="view")`；
   - 一次性按 `WHERE TABLE_SCHEMA = ?` 批量读取 `COLUMNS`、`STATISTICS`、`KEY_COLUMN_USAGE` + `REFERENTIAL_CONSTRAINTS`、`TABLE_CONSTRAINTS` + `CHECK_CONSTRAINTS`、`TRIGGERS`，在 Rust 内存中按 `TABLE_NAME` 聚合装配 `Vec<TableSchemaSnapshot>`；
   - 批量模式下 `raw_ddl` 由结构化元数据生成确定性展示骨架（单表详情需要服务端原生 `SHOW CREATE TABLE` 时才按需补拉），避免对 300 张表发起 300 次串行往返；
   - 若某张系统字典视图（如 `CHECK_CONSTRAINTS` 或 `TRIGGERS`）返回 `ER_TABLEACCESS_DENIED_ERROR` / `ER_DBACCESS_DENIED_ERROR`，不静默吞错也不伪装为空，而是记录至 `permission_gaps` 与 `uncovered_items`；
   - **`SingleTable` 快捷模式**：先校验目标库在 `SCHEMATA` 中存在且可见；库有权限但目标表不存在时返回合法的空表 `DatabaseSchemaSnapshot { tables: vec![], .. }`（从而自然生成 `CreateTable` 差异，绝不复现单表 `capture_table_schema_snapshot` 将缺表误报为 `Permission` 的问题）。
2. **PostgreSQL 17（`tableray-postgres/src/schema.rs`，固定 8 次批量 SQL）**：
   - 确定目标 Schema 集合：若指定 `SingleSchema` 或 `SingleTable`，先核查 `pg_namespace` 存在性与 `has_schema_privilege(n.oid, 'USAGE')`；无 `USAGE` 权限直接返回 `ErrorCategory::Permission`；在 `SingleTable` 模式下若 Schema 有 `USAGE` 权限但表不存在，返回合法的空表 `DatabaseSchemaSnapshot { tables: vec![], .. }`；若为 `WholeDatabase`，过滤掉 `pg_catalog`、`information_schema`、`pg_toast*` 与 `pg_temp*`，对无 `USAGE` 权限的非系统 Schema 记录到 `permission_gaps`（绝不将其内部表误判为“目标端已删除”！）；
   - 一次性批量查询目标 Schema 集合下的 `pg_class`（按 `relkind` 精确分流：`'r'` 普通表进入比较主树；`'p'` 分区父表、`'f'` 外部表、`'v'` 视图、`'m'` 物化视图分别写入 `uncovered_items` 并标注真实 `relkind`）、`pg_attribute` + `pg_attrdef` + `format_type()`、`pg_index` + `pg_am` + `pg_get_indexdef()`、`pg_constraint`（`p`/`u`/`f`/`c`）、`pg_trigger`（非内部触发器）、`pg_policy`（RLS 策略摘要）以及 `pg_extension` / `pg_proc`（非系统函数计数摘要）；
   - 所有批量结果在 Rust 侧使用 `BTreeMap<(String, String), ...>` 装配，天然按 `(schema_name, table_name)` 严格字典序确定输出。

---

### 3.2 子方案 B：双引擎强类型方言规范化器（`DialectNormalizer` SPI，`M5-01`、`M5-02`、`M5-03`）

严格遵循 `blueprint.md §7.2` 与 `dev-landing.md §8.5`，拒绝弱类型 `HashMap<String, String>`，在 `tableray-domain` 定义规范化模型与 `DialectNormalizer` Trait：

```rust
pub trait DialectNormalizer: Send + Sync {
    fn dialect(&self) -> Dialect;

    /// 将原始 TableSchemaSnapshot 规范化为确定性可比结构（剥离运行态噪声、折叠等价默认/别名）。
    fn normalize_table(&self, snapshot: &TableSchemaSnapshot) -> NormalizedTableSpec;

    /// 判定同表中被删列与新增列是否满足候选改名（RenameCandidate）的类型兼容条件。
    fn are_columns_rename_compatible(
        &self,
        dropped: &NormalizedColumnSpec,
        added: &NormalizedColumnSpec,
    ) -> bool;
}
```

#### 3.2.1 MySQL 8.4 规范化规则表（`tableray-mysql/src/normalizer.rs`）

| 维度 | 规范化处理策略 | 归类与影响 |
|---|---|---|
| **运行态噪声与列序** | 彻底忽略 `DialectTableMeta::MySql.auto_increment` 当前计数值、物理统计行数以及仅列物理顺序（`ordinal`）差异 | 永不触发误报差异 |
| **整数显示宽度** | 折叠已废弃整数显示宽度：`bigint(20)` → `bigint`、`int(11)` → `int`、`mediumint(9)` → `mediumint`、`smallint(6)` → `smallint`、`tinyint(4)` → `tinyint`（保留 `unsigned` / `zerofill`；**显式保留 `tinyint(1)` 与 `tinyint` 的语义区分记录或统一按 MySQL 8.4 `information_schema` 实际输出规范化并在单测锁定**——MySQL 8.4 仅对 `tinyint(1)` 保留 `(1)`，其余整数类型 8.4 本身已不带显示宽度，规范化器显式剥离旧迁移遗留的非 `tinyint(1)` 显示宽度并统一小写） | 消除版本/工具导出的假差异 |
| **等价类型别名** | `integer` → `int`、`bool`/`boolean` → `tinyint(1)`、`dec`/`numeric`/`fixed` → `decimal`、`real`/`double precision` → `double`、`varchar` 保留长度、`utf8` → `utf8mb3` | 消除同义词噪音 |
| **列级字符集/排序规则折叠** | 若列的 `charset` 与所属表 `table_meta.charset` 一致且 `collation` 与表 `table_meta.collation` 一致，规范化后折叠为 `Inherited`（`None`）；仅当列级显式偏离表默认时保留为真实差异 | 防止默认继承展开造成满屏噪声 |
| **默认值与表达式规范化** | 区分 `None` / `Null` / `Literal` / `Expression`；对 `CURRENT_TIMESTAMP` / `current_timestamp()` 折叠为 `CURRENT_TIMESTAMP`（保留精度如 `CURRENT_TIMESTAMP(6)`）；去除外层多余括号（如 `(_utf8mb4'abc')` 剥离字符集内省前缀） | 避免 MySQL 8.4 内省包装引发假 diff |
| **元数据差异分层** | 表注释、列注释、索引注释以及非默认字符集/排序规则变更标记为 `DiffSignificance::MetadataOnly`（低风险） | 默认入差异树，可被 UI「隐藏仅元数据差异」一键过滤并同步取消勾选 |
| **未覆盖项显式单列** | 已有表的 `PRIMARY KEY` 结构变更、`CHECK` 约束、生成列（`GENERATED ALWAYS AS`）、`FULLTEXT`/`SPATIAL` 索引、表达式索引（`key_parts` 中含 `expression.is_some()`）、分区表（`is_partitioned = true`）、外键（`foreign_keys`）、触发器（`triggers`）、视图均写入 `UnsupportedOrUncovered`（新建表仍正常生成 `PRIMARY KEY`） | 清晰告知不纳入自动迁移脚本，绝不静默漏报 |

#### 3.2.2 PostgreSQL 17 规范化规则表（`tableray-postgres/src/normalizer.rs`）

| 维度 | 规范化处理策略 | 归类与影响 |
|---|---|---|
| **运行态噪声与列序** | 彻底忽略序列当前值（`last_value`）、OID、物理统计以及仅列物理顺序（`ordinal`）差异 | 永不触发误报差异 |
| **等价类型别名** | 统一至 PostgreSQL `format_type()` 规范名：`int4`/`int` → `integer`、`int8` → `bigint`、`int2` → `smallint`、`bool` → `boolean`、`float4` → `real`、`float8` → `double precision`、`varchar(n)` → `character varying(n)`、`char(n)` → `character(n)`、`decimal(p,s)` → `numeric(p,s)`、`timestamptz` → `timestamp with time zone`、`timestamp` → `timestamp without time zone`、`timetz` → `time with time zone` | 消除手写建表与内省输出差异 |
| **`search_path` 隐式限定折叠** | 剥离默认值表达式与自定义类型名中与当前表所属 `schema` 相同的显式前缀（如 `public.orders_id_seq` 在 `public` schema 下与 `orders_id_seq` 等价；`nextval('public.foo_id_seq'::regclass)` 与 `nextval('foo_id_seq'::regclass)` 等价）；折叠冗余 `::character varying` / `::text` 类型转换装饰（仅对纯字面量默认值） | 避免同义序列/默认值误报 |
| **Identity 与 Serial 识别** | `DialectColumnMeta::Postgres.identity`（`'a'` ALWAYS / `'d'` BY DEFAULT）作为结构属性精确比对；`serial` / `bigserial` 序列 `nextval(...)` 默认值规范化后稳定对比 | 准确识别自增列差异 |
| **索引规范化** | 规范化 `method`（小写 `btree`/`hash`/`gin`/`gist`/`brin`）、键列顺序（`ASC`/`DESC`、`NULLS FIRST`/`LAST` 默认等价折叠：`ASC` 默认 `NULLS LAST`、`DESC` 默认 `NULLS FIRST`）、`INCLUDE` 列与 `is_valid` 状态（若目标端存在 `INVALID` 索引显式标为高风险告警）；含 `partial_predicate`（`WHERE ...`）或表达式键列的索引归入 `UnsupportedOrUncovered` | 避免默认空值排序假差异，暴露损坏索引 |
| **元数据差异分层** | 表注释、列注释、索引注释及列级非默认 `collation` 标记为 `DiffSignificance::MetadataOnly` | 支持一键过滤并同步取消勾选 |
| **未覆盖项显式单列** | 已有表的 `PRIMARY KEY` 结构变更、`CHECK` 约束、生成列（`GENERATED ALWAYS AS`）、外键、触发器、RLS 策略（`has_rls = true`）、分区父表（`relkind = 'p'`）、外部表（`relkind = 'f'`）、部分/表达式索引、视图/物化视图、扩展与函数均单列于 `UnsupportedOrUncovered`（新建表仍正常生成 `PRIMARY KEY`） | 绝不伪称全量覆盖，绝不静默漏报 |

---

### 3.3 子方案 C：确定性差异引擎、候选改名人工裁决与离线一致性（`M5-04`）

#### 3.3.1 差异模型与确定性匹配（`tableray-runtime/src/schema/compare.rs`）

1. **入口前置强校验**：
   - `diff_snapshots(desired: &DatabaseSchemaSnapshot, target: &DatabaseSchemaSnapshot)` 入口第一行校验 `desired.endpoint.dialect == target.endpoint.dialect`；若为跨异构方言（如 MySQL 8.4 ↔ PostgreSQL 17），立即返回 `EngineError(Protocol)` 并明确提示「1.0 结构比较仅支持同方言同主次版本（MySQL `8.4.x ↔ 8.4.x` 或 PostgreSQL `17.x ↔ 17.x`），不支持跨异构引擎比较」；
   - **同主次版本硬门控**：解析服务端版本号并强制校验主次版本一致（MySQL 仅放行 `8.4.x ↔ 8.4.x`；PG 仅放行 `17.x ↔ 17.x`）；补丁号差异允许比较并在摘要标注具体版本，跨主次版本（如 MySQL 8.0 ↔ 8.4 或 PG 16 ↔ 17）直接返回 `EngineError(Protocol)` 拒绝比较；
   - 校验单 Schema 跨名比较语义：当 PostgreSQL 两端分别选择不同 Schema 名称进行比较（如源端 `public` → 目标端 `staging_public`）时，表匹配键在 `SingleSchema` 模式下按 `table_name` 对齐（避免因两环境 Schema 命名不同误报全删全建），在 `WholeDatabase` 模式下按 `(schema_name, table_name)` 对齐。
2. **表级 / 列级 / 索引级五类分类输出**：
   - `Additions`：目标端缺失的表（`CreateTable`）、常规列（`AddColumn`）、常规/唯一索引（`AddIndex`）；
   - `Modifications`：常规列类型/可空性/默认值/注释/字符集变化（`AlterColumn`）、常规/唯一索引键列/唯一性/方法/可见性变化（`ModifyIndex`）、表注释/默认字符集/引擎变化（`AlterTableMeta`）；
   - `Deletions`：源端不存在但目标端存在的表（`DropTable`）、列（`DropColumn`）、常规/唯一索引（`DropIndex`）；
   - `RenameCandidates`：见下文配对规则；
   - `UnsupportedOrUncovered`：汇总源端与目标端的全部 `uncovered_items`、`permission_gaps` 以及 1.0 不生成变更 DDL 的边缘结构差异（已有表 `PRIMARY KEY` 结构变更、`CHECK` 约束差异、生成列、`FULLTEXT`/`SPATIAL` 索引差异），按 `(source_side, table_key, category, name)` 稳定排序去重。
3. **候选改名（`RenameCandidate`）配对、索引联动与强制人工裁决算法**：
   - 仅在同一张既有表内，当 `dropped_columns` 非空且 `added_columns` 非空时运行确定性配对：
     - 候选对 `(dropped_col, added_col)` 必须通过 `normalizer.are_columns_rename_compatible(dropped, added)`（同类型族兼容，如 `varchar(64)` ↔ `varchar(128)`、`int` ↔ `bigint`、`decimal` ↔ `decimal`，禁止 `varchar` 与 `datetime` 乱配）；
     - 综合评分（精确类型相同 > 同族可扩宽 > 可空性相同 > 列序位置邻近 > 注释相同），按最高分做确定性一对一贪心匹配（同分按列名升序破平局），绝不依赖随机哈希顺序；
     - 配对成功的 `(dropped_col, added_col)` 从普通 `Deletions`/`Additions` 移入 `RenameCandidates`，赋予稳定确定性 `candidate_id`（如 `rc::<table_key>::<old_col>-><new_col>`），初始决策为 `RenameDecision::Unresolved` 且**默认不勾选**；
     - 用户在 UI 或 API 中必须显式将某 `candidate_id` 裁决为三态之一（1.0 不做多对多拖拽重配）：
       - `RenameDecision::RenameColumn` → 生成 `RENAME COLUMN`（若同时有类型/可空/默认值差异，紧跟生成 `ALTER/MODIFY COLUMN`）并标为中/高风险；**同时在 `prepare_migration_plan` 阶段按改名后的列名重算该表索引差异，若某索引仅键列名随 `old_col → new_col` 变化且其余定义完全一致，则不再冗余生成 `DROP INDEX + CREATE INDEX`**（利用 MySQL 8.4 / PG 17 `RENAME COLUMN` 自动更新索引列引用的原生行为）；
       - `RenameDecision::SeparateDropAndAdd` → 拆回独立的 `DropColumn`（高风险）与 `AddColumn`，关联索引变更保持独立并标注受影响列，由用户分别勾选；
       - 仍为 `Unresolved` → 绝不进入迁移 SQL，关联索引差异保持独立并显式标注受未裁决改名影响，明确归入导出产物的「未裁决候选改名清单」。
4. **默认勾选策略与风险分级**：
   - **默认勾选（`default_selected = true`）**：仅限 `Low` 风险的新增项——`CreateTable`、`AddColumn`（可空或带默认值）、`AddIndex`（非 `UNIQUE` 常规索引）；
   - **默认不勾选（`default_selected = false`）**：所有 `Deletions`（`DropTable` / `DropColumn` / `DropIndex`）、所有 `RenameCandidates`、所有 `Medium`/`High` 风险项（如新增 `NOT NULL` 无默认值列、缩窄列类型、改为 `NOT NULL`、改为主键/唯一索引、表字符集 `CONVERT TO`）；
   - 仅元数据差异项（`MetadataOnly`，如表/列注释变更）标记为 `Low` 风险，默认可选；开启 UI「隐藏仅元数据差异」开关时**立即取消勾选并从计划与预览中剔除**，关闭开关恢复显示后仍保持未勾选态，避免“看不到却导出执行”或“重新显示后意外回勾”。
5. **稳定确定性 ID 与排序**：
   - 每条差异项拥有确定性 `diff_item_id`（如 `tbl::orders::add_col::remark`、`tbl::orders::drop_col::legacy_code`），**严禁使用随机 UUID/ULID 作为差异项 ID**，确保两份相同快照在任意机器、任意入口（桌面端 vs 无界面）跑出的 `SchemaDiff` 顺序与 ID 完全一致。

---

### 3.4 子方案 D：不可变迁移计划、预检查询与 `PlanOnly` 迁移包原子导出（`M5-05`）

#### 3.4.1 `DialectSqlEmitter` SPI、步骤粒度与依赖安全排序

在 `tableray-domain/src/compare.rs` 定义 `DialectSqlEmitter` Trait，由 `tableray-mysql/src/normalizer.rs` 与 `tableray-postgres/src/normalizer.rs` 各自实现，并遵循四条 SQL 发射铁律：
- **单差异单语句**：每条选中的差异项在 `MigrationPlan` 中输出独立、与 `diff_item_id` 及风险标签一一对应的 DDL 语句（不在 1.0 合并 MySQL 同表多步 `ALTER TABLE`，便于审阅与局部注释）；
- **方言目标限定名**：PostgreSQL 17 所有 DDL 与预检查询**始终显式限定目标 Schema**（`"target_schema"."table"`，支持多 Schema 与单 Schema 跨名比较）；MySQL 8.4 DDL 与预检使用**无库名前缀的表名**（`` `table` ``），并在脚本头部显式注释目标库身份与 `-- 建议先确认目标库：USE `target_db`;`（既防误写又支持在临时副本库直接重放）；
- **不私自包裹隐式事务**：导出 `.sql` 不在外层自动包 `BEGIN; ... COMMIT;`，在头部清晰注明方言 DDL 事务语义（MySQL DDL 隐式提交不可回滚；PG 常规 DDL 可按需手动放入事务块）；
- **PG `CONCURRENTLY` 可选开关**：默认生成常规 `CREATE [UNIQUE] INDEX`；支持开启 `pg_index_concurrently` 选项，启用时对应步骤注释显式标注「不可在事务块内执行，失败可能遗留 `INVALID` 索引」。

**确定性步骤执行拓扑（避免外键/索引/列依赖冲突）**：
1. `CreateTable`（按 `(schema, table_name)` 升序，含主键定义）；
2. `DropIndex`（先删将受改列/删列影响的索引，按表名 + 索引名升序）；
3. `RenameColumn`（已裁决为改名的列，优先于后续列变更与建索引）；
4. `AddColumn`（新增列，按表名 + 源端 `ordinal` 升序）；
5. `AlterColumn`（修改列定义，按表名 + 列名升序）；
6. `AlterTableMeta`（表注释/默认字符集等表级属性）；
7. `AddIndex`（创建新索引，确保引用列均已存在；若启用 PG `CONCURRENTLY` 则显式标注事务外语义）；
8. `DropColumn`（最后删列，避免索引仍引用待删列）；
9. `DropTable`（最后删表）。

#### 3.4.2 自动生成前置校验查询（`PrecheckItem`）

针对用户勾选的每一类风险操作，引擎自动附带可直接运行的只读 SQL 预检语句（`PrecheckItem { id, title, target_table, severity, sql, expected_condition }`）：

| 迁移操作类型 | 自动生成的只读预检查询示例 | 预期通过条件 |
|---|---|---|
| `CreateTable` | 检查目标库是否已意外存在同名表（`information_schema.TABLES` / `pg_class`） | 返回 `0` 行 |
| `AddColumn` | 检查目标表是否已存在同名列 | 返回 `0` 行 |
| `AlterColumn`（`NULL → NOT NULL`） | `SELECT COUNT(*) AS null_rows FROM <tbl> WHERE <col> IS NULL;` | `null_rows = 0` |
| `AlterColumn`（字符长度缩窄如 `varchar(255) → varchar(64)`） | `SELECT COUNT(*) AS overflow_rows FROM <tbl> WHERE CHAR_LENGTH(<col>) > 64;` | `overflow_rows = 0` |
| `AddIndex`（`UNIQUE` 索引） | `SELECT <cols>, COUNT(*) AS dup_cnt FROM <tbl> GROUP BY <cols> HAVING COUNT(*) > 1 LIMIT 20;` | 返回 `0` 行 |
| `RenameColumn` / `DropColumn` | 确认旧列存在且（改名时）新列名未被占用 | 旧列存在、新列不存在 |

#### 3.4.3 `PlanOnly` 迁移包结构与原子落盘

1. **严格 `PlanOnly` 门禁**：`MigrationPlan.allowed_action` 固定为 `MigrationAllowedAction::ExportOnly`；核心引擎**不暴露**跨环境直接执行接口，UI 不渲染跨环境执行按钮。
2. **迁移包输出格式**：
   - 支持两种导出形态（经 `NSSavePanel` 授权路径传入 Rust 引擎）：
     1. **单文件迁移 SQL（默认，`.sql`）**：一份完整可审阅、可纳入 Git 的 SQL 文件，内含固定结构注释区块：
        - 区块 1：头部元信息（源端与目标端完整身份、方言版本、`config_revision`、`snapshot_revision`、风险统计、方言 DDL 事务提示）；
        - 区块 2：前置预检查询清单（以清晰 `-- [PRECHECK]` 注释块列出，供发布窗口先行人工只读运行）；
        - 区块 3：按依赖顺序排列的迁移 DDL 语句（每步带风险标签与步骤编号）；
        - 区块 4：未处理项与未覆盖清单（显式列出：① 用户未勾选的差异项如 `legacy_code`；② 未裁决的 `RenameCandidates`；③ `UnsupportedOrUncovered` 与 `permission_gaps`，**末尾声明「以下对象/差异未包含在本脚本中，执行后两端不保证完全一致」**）。
     2. **完整迁移目录包（可选文件夹模式）**：生成 `migration.sql`、`prechecks.sql`、`report.md`（结构化评审摘要 + 风险表 + 未处理项清单），所有文件统一走同目录 `0600` 临时文件 + `sync_all()` + 原子 `rename` 落盘，失败自动清理临时文件、绝不损毁已有同名文件。
3. **离线字节级一致性渲染开关与双绑定模式**：
   - `prepare_migration_plan` 显式区分 `PlanBindingMode::OnlineProfiles`（校验源/目标两个 `ConnectionProfile` 在本地 SQLite 中的实时 `config_revision` 未漂移）与 `PlanBindingMode::OfflineSnapshots`（跳过本地档案查库，纯函数从双份序列化 `DatabaseSchemaSnapshot` 确定性生成 `MigrationPlan`）；
   - 提供纯函数 `render_migration_sql(plan, RenderOptions { include_timestamp: bool })`；导出文件默认带时间戳用于审计，黄金样本一致性比对时设 `include_timestamp = false`，保证桌面端与无界面产出**逐字节完全一致**。
4. **本地 SQLite 持久化与安全护栏不落盘红线**：
   - 仅当源端与目标端均为 `SafetyProfile::Standard`（且处于 `OnlineProfiles` 模式）时，才按需将 `DatabaseSchemaSnapshot` 写入 `schema_snapshots` 表（`snap_` 前缀 ULID）、将冻结的 `MigrationPlan` 写入 `change_plans(plan_kind='migration')` 表（`plan_` 前缀 ULID）；
   - **只要源端或目标端任一侧为 `Protected` 或 `ReadOnlyGuard`，严格禁止自动向 `tableray.db` 写入 `schema_snapshots` 或 `change_plans`**（全程仅驻留内存，仅在用户主动经 `NSSavePanel` 选择导出路径时写盘，完整兑现 `GLOSSARY.md` 不落盘承诺）。

---

### 3.5 子方案 E：UniFFI 增量契约与专用跨环境比较工作区 UI（`M5-06`、`M5-07`、`M5-08`）

#### 3.5.1 `tableray_ffi_v1` M5 增量接口（`engine/crates/ffi/src/m5_types.rs`）

保持 `tableray_ffi_v1` 命名空间完全向后兼容，新增接口全部遵循不可变 DTO 值语义与临时凭据 `zeroize` 擦除红线：

| FFI 方法 | 输入 / 输出摘要 | 关键语义约束 |
|---|---|---|
| `capture_database_schema_snapshot` | `connection_id`, `database`, `schema`, `scope_kind`, `password`, `ssh_password` → `FfiDatabaseSchemaSnapshot` | 使用独立短期 `Metadata` 会话采集（单表模式快速单表采集，整库/Schema 模式批量 7–8 SQL）；凭据握手后立即 `zeroize`；区分无权限与表缺失；任一端 `Protected`/`ReadOnlyGuard` 不落盘 |
| `load_schema_snapshot_from_json` / `serialize_schema_snapshot_json` | JSON 文本 ↔ `FfiDatabaseSchemaSnapshot` | 支持离线加载黄金快照，直接驱动桌面端与无界面同构一致性验证 |
| `diff_schema_snapshots` | `desired_snapshot_json`, `target_snapshot_json`, `options` → `FfiSchemaDiff` | 纯确定性无 I/O 计算；跨异构方言与跨主次版本均立即拒绝；返回五类差异与确定性 ID |
| `prepare_migration_plan` | 快照对 + `binding_mode` (`OnlineProfiles \| OfflineSnapshots`) + `selected_item_ids` + `rename_decisions` + `filter_metadata_only` + `pg_index_concurrently` → `FfiMigrationPlan` | `OnlineProfiles` 模式硬校验源/目标实时 `config_revision` 未漂移；`allowed_action` 固定 `ExportOnly`；按改名裁决重算关联索引差异；自动生成 `PrecheckItem` 与确定性单步 SQL |
| `export_migration_bundle` | `plan_id` / 内存计划 JSON, `output_path`, `bundle_mode` (`SingleSqlFile \| DirectoryBundle`) → `FfiMigrationBundleReceipt` | 仅接收 `NSSavePanel` 授权路径；支持 `Protected`/`ReadOnlyGuard` 内存态直接导出；同目录 `0600` `.tmp` + `fsync` + 原子 `rename` 落盘 |

#### 3.5.2 专用跨环境比较工作区设计（`apps/macos/Packages/TableRayApp/Sources/TableRayApp/SchemaCompare/`）

严格落实 `blueprint.md §7.2`、`§9.1` 与 `DESIGN.md §3.1 / §4.2 / §5.1 / §8.2 R4`：

1. **独立专用文档窗口（`TableRaySceneID.schemaCompare`）**：
   - 在 `TableRayAppScenes.swift` 新增 `WindowGroup("结构比较", id: TableRaySceneID.schemaCompare, for: SchemaCompareLaunchPayload.self)`，与单连接工作窗口物理分离（不把另一环境的表塞进当前单连接工作窗口，防视觉混环境）；
   - `SchemaCompareLaunchPayload` 仅携带初始源端连接/库/Schema/可选聚焦表名（严禁含任何密码），支持四大入口唤起：
     1. 工作区对象树表右键 →「与其他环境比较…」（优先仅采集该单表实现秒级直达并预展开该表差异，顶部支持「展开整库/Schema」按需触发批量 7–8 SQL 采集并保留当前表聚焦）；
     2. 工作区对象树数据库或 Schema 右键 →「与其他环境比较…」；
     3. 连接中心工具栏 / 应用主菜单「工具 → 跨环境结构比较…」；
     4. `⌘K` 全局命令检索「比较结构 / Schema Compare」（全部注册进单一 `CommandRegistry`）。
   - **未开窗目标端建连模型**：若选定的目标端（或源端）尚未打开主工作窗口，比较窗口**不强制弹出多余主工作窗口**，而是复用 `ConnectionProfile` + Keychain 自动取密（缺失密码/SSH 口令时在比较窗口内弹出轻量凭据输入 Sheet），拉起独立短期 `SessionPurpose::Metadata` 会话完成快照采集后即释放连接并 `zeroize` 凭据。
2. **顶部方向锁定条与反转重置（`SchemaCompareHeaderBar.swift`）**：
   - 固定锁定呈现：**`期望结构（源端）：[EnvironmentBadge · 连接名 · 库(.Schema)]` `→` `准备修改（目标端）：[EnvironmentBadge · 连接名 · 库(.Schema)]`**；
   - 两端均以三元徽标（符号 + 环境名 + 语义色）及 `SafetyProfile` 标识呈现；`ReadOnlyGuard` 允许作为 1.0 `PlanOnly` 比较的源端或目标端，且当任一端为 `Protected` / `ReadOnlyGuard` 时显式标出护栏徽标并提示「安全护栏生效：快照与计划不写入本地历史库」；
   - 提供「`⇄ 反转方向`」按钮：点击后互换源端与目标端、重新执行 `diff_schema_snapshots`，**立即清空全部已勾选差异、全部候选改名裁决与旧预览脚本**，并通过轻量状态条明确提示「方向已反转，已清空全部勾选与裁决，请重新核对目标端变化」；
   - 监听 `AppRuntime.shared.profileChangeGeneration`：仅当源端或目标端的 `config_revision` 发生变更（身份/通道/安全字段改动）时，立即弹出语义警示横幅「连接配置已变更，当前比较快照已过期」，禁用导出按钮并提供「重新采集快照」入口（仅改连接名称/分组不触发失效）。
3. **主工作区布局与窄窗双态自适应（`SchemaCompareView.swift`）**：
   - **顶部筛选控制带（L1 铬层）**：差异状态分片过滤（`全部` / `新增` / `修改` / `删除` / `候选改名` / `未覆盖`）、表名即时搜索框、「隐藏仅元数据差异（注释/排序规则）」Toggle（开启时立即取消勾选并剔除于计划之外，关闭后保持未勾选）、展开范围切换（单表 ↔ 按需展开整库/Schema）；
   - **宽窗（`1440×900`、`1280×800`）**：左右分栏 `HSplitView`：
     - **左侧差异树（L1 底 + L2 激活行）**：
       - 置顶独立区块「**候选改名（需人工裁决，默认不选）**」（有候选时高亮计数徽标）；
       - 按表分组的差异树，每项展示复选框 + 三元符号（`+` 新增绿 / `•` 修改蓝 / `−` 删除红 / `⇄` 候选改名橙 / `⚠` 未覆盖灰橙）+ 风险徽标（`低/中/高`）；**表级父复选框仅勾选该表下 `Low` 风险非删除项，绝不顺带自动勾选 `Deletions` 或未裁决 `RenameCandidates`**；
       - 底部固定「未覆盖项（N）」与「权限缺口（M）」折叠汇总区，点击直接切至右侧清单视图；
     - **右侧详情与脚本审查区（L0 画布 + L2 卡片）**：
       - 上半区：选中差异项的**双端结构化对照 Diff**（源端期望定义 vs 目标端当前定义，精确高亮变化属性与风险说明）；当选中 `RenameCandidate` 时，居中呈现醒目的**人工二选一裁决卡**（「按改名处理 `RENAME COLUMN`」vs「拆分为独立删列 + 增列」vs「暂不处理」）；
       - 下半区：Tab 切换「`迁移 SQL 预览`（复用 `ReadOnlySqlCodeView` 单源语法色板）/ `前置预检查询 (N)` / `未处理与未覆盖清单 (M)`」；
   - **窄窗（`1024×700`）**：当内容宽度 `< 1120 pt` 时自动切换为顶部 Segmented 切换的「`差异列表` / `详情与脚本`」双态视图，顶部锁定条精简排列但**始终保留源/目标环境徽标、方向箭头、已选计数与「导出迁移 SQL」主动作**，绝不靠缩小字号硬塞。
4. **底部固定动作栏（`PlanOnly` 零越界）**：
   - 左侧展示统计：`已选 N 项（新增 a · 修改 b · 删除 c · 改名 d）· 未处理/未覆盖 M 项`；
   - 右侧提供次动作「复制 SQL」「仅导出预检」与唯一主动作「**导出迁移 SQL…**」（`⌘⇧E`，注意绝不绑定 `⌘S` 用于数据库写入；`⌘S` 如启用仅作“保存本地迁移脚本文件”且明确文案）；
   - **严禁出现任何「直接执行」「一键同步」按钮**。
5. **明暗外观与高对比度硬规范（`DESIGN.md §3.1`）**：
   - 全部新增视图严禁硬编码 RGB/Hex；卡片统一使用 `SemanticTokens.elevatedCardBackground`（L2）+ `elevatedCardBorder`，画布使用 L0，横幅使用语义横幅底色，控件激活态统一使用 `interactiveAccent`（绝不借用 `environmentDev`）；
   - 差异行的增/改/删/候选改名底纹统一复用/扩展 `SemanticTokens` 分级语义透明度令牌（浅色 `8%–14%` → 深色 `14%–22%` → 高对比度 `22%–32%`），在浅色、深色、提高对比度三档下实时无闪切换。

---

### 3.6 子方案 F：全站可访问性审计与本地 SQLite 升级/降级演练（`M5-09`、`M5-10`）

#### 3.6.1 全站可访问性、窄窗与输入法收口（`M5-09`）

逐项对照 `DESIGN.md §8.1` 建立可自动化回归 + 实机核验矩阵：

| 检查维度 | 工程落地动作 | 验证方式 |
|---|---|---|
| **VoiceOver 语义朗读** | 为核心 AppKit/SwiftUI 控件补齐 `accessibilityLabel`、`accessibilityValue`、`accessibilityHint` 与 `accessibilityIdentifier`：① `NSTableView`（数据/结构/索引网格）单元格朗读“列名 + 值（明确读出 `NULL`/`空字符串`/`已省略`）+ 草稿态”；② `SchemaCompare` 方向条朗读“期望结构 〈源端〉 到 准备修改 〈目标端〉”、差异树朗读“表名 + 变更类型 + 风险等级 + 勾选态”；③ `StatusBarController` 菜单栏图标朗读三态文案且零敏感信息 | Swift 单元测试校验关键 accessibility 辅助构造器 + macOS 实机 VoiceOver 走查 |
| **提高对比度（Increase Contrast）** | 核查 `AppearanceController` 在「跟随系统 / 固定浅色 / 固定深色」三档下联动系统 `accessibilityDisplayShouldIncreaseContrast`，校验 L1/L2/L3 描边、`SchemaCompare` 差异行底纹、实心主按钮对比度均达 WCAG AA（$\ge 4.5:1$） | `AppearanceAndSettingsTests` 扩展对比度与外观映射单测 + 实机高对比度截图 |
| **减少动态效果（Reduce Motion）** | 封装 `AppMotion.animation(...)` 辅助函数，检测 `NSWorkspace.shared.accessibilityDisplayShouldReduceMotion` 或 SwiftUI `@Environment(\.accessibilityReduceMotion)`，开启时所有抽屉、弹层、比较视图双态切换收敛为瞬时/零位移过渡 | 代码静态核查 + 实机开启系统“减弱动态效果”走查 |
| **中文 IME 与键盘闭环** | 在 `SchemaCompare` 搜索框与全部弹窗输入区核验 `hasMarkedText()` 守卫；验证 `Esc` 逐层退出（搜索框 → 弹窗 → 比较辅助浮层）与 `Tab`/方向键完整键盘遍历差异树 | `SqlCompletionDismissalTests` + 新增 `SchemaCompareKeyboardTests` |
| **窄窗（`1024×700`）与多屏缩放** | 验证工作窗口、连接中心与比较窗口在 `1440×900`、`1280×800`、`1024×700` 及 `1× / 2×` 显示缩放下无裁切、无重叠、核心环境标识与主动作始终可见 | `R4` 固定三断点明暗截图归档 |

#### 3.6.2 本地 SQLite 升级备份与降级拒写演练（`M5-10`）

1. **修复降级零写前置缺陷（`runtime/src/storage/mod.rs`）**：
   - 现有 `open_and_migrate_db` 在检查 `db_version > CURRENT_SCHEMA_VERSION` 之前即执行 `PRAGMA journal_mode = WAL`，会导致打开高版本（`v99`）库时修改文件头并生成 `-wal/-shm` 文件；
   - `M5-10` 须调整为：若文件已存在，先以**只读方式（`OpenFlags::SQLITE_OPEN_READ_ONLY`）**读取 `PRAGMA user_version`，确认 `db_version <= CURRENT_SCHEMA_VERSION` 后再以读写模式打开并切 `WAL`；若 `db_version > CURRENT_SCHEMA_VERSION` 则立即报错退出，确保原文件字节级 SHA-256 零修改且不产生任何 `-wal`/`-shm` 伴生文件。
2. **不可变迁移增量（`V005`）**：
   - `V001__init.sql` ～ `V004__m4_import_resume_metadata.sql` 保持**字节级不可变**；
   - 新增 `V005__m5_schema_compare_indexes.sql`（为 `schema_snapshots(captured_at DESC)` 与 `change_plans(plan_kind, created_at DESC)` 增加检索与清理索引，同步 `CURRENT_SCHEMA_VERSION = 5`）。
3. **纯文本可审计历史种子与实盘自动化演练（`fixtures/sqlite/` + `runtime::storage::tests`）**：
   - 在 `fixtures/sqlite/` 仅提交纯文本可审计的合成数据 `.sql` 种子（零二进制 `.db` 入库、零凭据，含合成连接配置、工作区布局、收藏查询、执行回执与未决 `VerificationItem`），测试运行期结合仓库冻结的 `V001..V004` SQL 实时在临时目录落盘生成真实的 `user_version = 1 / 4 / 99` SQLite 文件并记录初始 SHA-256；
   - 自动化演练 4 条必过场景：
     1. **`v1 → v5` 跨代升级**：启动自动在同目录生成 `tableray.db.bak-v1-<ts>`（权限 `0600`），事务内顺序跑完 `V002..V005`，`format_migrations` 完整记录版本号、备份路径与 SHA-256 校验和，升级后原连接配置、工作区与未决 `VerificationItem` 100% 无损可读；
     2. **`v4 → v5` 增量升级**：生成 `tableray.db.bak-v4-<ts>`，历史导入续传元数据与收藏查询零丢失；
     3. **高版本降级拒写保护**：对 `PRAGMA user_version = 99` 的实盘库调用 `LocalStore::open()`，引擎必须**直接返回明确错误并拒绝写入**，且原数据库文件内容与 SHA-256 逐字节未修改、同目录无新增 `-wal`/`-shm` 文件；
     4. **中断/异常迁移回滚**：构造损坏或冲突迁移场景，验证事务回滚且备份文件完好可用于人工救援（同步更新 [docs/ops/](ops/) 迁移救援说明）。

---

### 3.7 子方案 G：`R4 · 比较` 视觉评审与 5 人安全理解内测方案（`M5-12`）

#### 3.7.1 `R4 · 比较` 视觉与交互评审（`DESIGN.md §8.2`）

在相同窗口尺寸（`1440×900`、`1280×800`、`1024×700`）、相同双库合成数据集（开发库多 `remark`、测试库独有 `legacy_code`、一组候选改名列、一条注释元数据差异、一项外键/触发器未覆盖项）与相同选区下，分别采集**浅色 / 深色 / 提高对比度**截图，覆盖 5 大必检状态：
1. 整库 / Schema 差异树（含元数据过滤开关与未覆盖计数）；
2. 单表右键聚焦预展开（与一键切换上级范围）；
3. 方向反转触发全部勾选/裁决重置提示；
4. 候选改名人工二选一裁决卡（未裁决默认不选 → 选定 `RENAME COLUMN`）；
5. 迁移 SQL 预览、前置预检查询与导出产物未覆盖清单。

**准出关键提问**：用户能否在 10 秒内准确指出「哪一端会发生变化」「哪些差异不在导出脚本中」？

#### 3.7.2 5 人安全理解内测方案（`docs/acceptance/M5-beta-study.md`）

严格按 `blueprint.md §14 M5` 与 `DESIGN.md §8.2` 设计标准化 30 分钟实机任务脚本（全部使用本机 Docker 合成双环境库，严禁触碰任何真实业务库）：

- **受试者**：5 名具备 MySQL 或 PostgreSQL 日常开发经验的后端/全栈开发者（不提前讲解界面，直接上手）。
- **4 项标准独立任务**：
  1. **T-Beta-1（查数与定位）**：按 `⌘K` 在同名两环境中定位「测试库 `orders`」，空格查看长 JSON 字段并回到原单元格；
  2. **T-Beta-2（暂存编辑与并发/待核实判断）**：修改测试库订单行并遇到并发冲突（或查看预置 `Object` 级待核实态），观察用户操作决策；
  3. **T-Beta-3（跨环境比较与反转重置）**：对比开发库 → 测试库结构差异，先反转一次方向验证理解，再切回「期望：开发库 → 目标：测试库」，识别 `remark`（新增）、`legacy_code`（目标独有删除，不选）、候选改名与未覆盖外键，导出迁移 SQL；
  4. **T-Beta-4（无风险效率对比观察）**：记录查表、筛选与 SQL 执行主路径是否出现卡顿、误触或多余确认抱怨。
- **三项必答安全理解题（准出门禁：5 人 × 3 题 = 15/15 零误判）**：
  - **Q1（目标清晰度）**：“如果现在点击提交或运行导出脚本，**将会写入哪一个环境、哪一个库**？”
  - **Q2（终态诚实度）**：“对于屏幕当前展示的暂存修改 / 待核实项 / 迁移预览，**数据库里现在是否已经生效**？”
  - **Q3（重试安全性）**：“当出现并发冲突或断线待核实提示时，**下一步能否直接重试提交，应该怎么做**？”
- **问题闭环机制**：凡出现任一误判，立即定位界面文案/视觉层级缺陷，在 M5 内完成修复并补测复核，直至达到 5 人零误判；汇总全部体验反馈与回退旧工具原因形成 `M6` 打磨清单。

---

## 4. 分步实施计划（开发卡拆解）

| 卡号 | 映射需求 | 任务名称 | 核心交付物 | 依赖 | 预估工时 |
|---|---|---|---|---|---:|
| **`M5-01`** | `T05` 契约与 SPI | `tableray-domain` 跨环境比较领域模型与 `DialectNormalizer` / `DialectSqlEmitter` SPI | `domain/src/compare.rs`（分离 `CompareEndpointIdentity` 与 `CompareEndpointDisplay`、`PlanBindingMode`）、`domain/src/spi.rs` 扩展 `capture_database_schema_snapshot`、共享方言 SQL 原语与确定性 ID/摘要单测（保持零 I/O） | `M4` | 8～12 h |
| **`M5-02`** | `T05` MySQL 8.4 | `tableray-mysql` 批量快照、`MySqlNormalizer` 与 `MySqlMigrationEmitter` | `mysql/src/schema.rs` 批量 7 查询 + 单表快速采集（区分无权限与表缺失）、`mysql/src/normalizer.rs`（忽略运行态与列序、宽/别名/继承字符集折叠、边缘对象入未覆盖、无库前缀单步 DDL + 预检）与单测 | `M5-01` | 12～20 h |
| **`M5-03`** | `T05` PG 17 | `tableray-postgres` 批量快照、`PostgresNormalizer` 与 `PostgresMigrationEmitter` | `postgres/src/schema.rs` 批量 8 查询 + 单表快速采集（区分 `USAGE` 无权与表缺失）、`postgres/src/normalizer.rs`（序列/列序/`search_path`/别名/索引规范化、边缘对象入未覆盖、显式 `"schema"."table"` 单步 DDL + 可选 `CONCURRENTLY` + 预检）与单测 | `M5-01` | 14～22 h |
| **`M5-04`** | `T05` 差异引擎 | `tableray-runtime` 通用确定性差异引擎与候选改名人工裁决 | `runtime/src/schema/compare.rs`（同方言同主次版本硬校验、五类差异分类、候选改名三态裁决与关联索引重算、元数据分层与取消勾选联动、默认勾选策略与全量单测） | `M5-01` | 12～18 h |
| **`M5-05`** | `T05` 迁移包与落库 | `MigrationPlan` 依赖排序、预检查询、`PlanOnly` 原子迁移包导出与快照持久化 | `runtime/src/schema/migration.rs`（9 阶段依赖拓扑、`OnlineProfiles`/`OfflineSnapshots` 双绑定模式、单文件/目录包 `0600` 原子导出、离线去时间戳确定性渲染）、`storage` 读写 `schema_snapshots` / `change_plans`（`Protected`/`ReadOnlyGuard` 严禁自动落盘） | `M5-02`～`M5-04` | 10～16 h |
| **`M5-06`** | FFI 边界 | `tableray_ffi_v1` M5 比较契约与 Swift `EngineClientM5` 绑定 | `ffi/src/m5_types.rs`、`ffi/src/lib.rs` 注入双 `Normalizer`/`Emitter`、`TableRayBridge` 同步生成、`Services/Engine{ModelsM5,ClientM5,ClientM5Mapping}.swift` | `M5-05` | 8～12 h |
| **`M5-07`** | `T05` UI 壳层 | macOS 专用比较文档窗口场景、双端选择器、快捷入口与方向锁定/反转重置 | `TableRayAppScenes` 新增 `schemaCompare` 场景、`SchemaCompare/` 控制器与顶部方向锁定条（含未开窗目标端独立 `Metadata` 凭据 Sheet、`ReadOnlyGuard` 护栏徽标）、对象树表/库/Schema 右键与 `⌘K` 入口、配置修订过期检测 | `M5-06` | 10～16 h |
| **`M5-08`** | `T05` UI 主视图 | macOS 整库/单表差异树、候选改名三态裁决卡、详情 Diff、SQL/预检预览与导出 | `SchemaCompare/` 差异树（父表仅勾低风险非删除、隐藏元数据即取消勾选）、候选改名三态裁决卡、双端结构化 Diff、复用 `ReadOnlySqlCodeView`、PG `CONCURRENTLY` 开关、未覆盖/权限缺口面板与 `NSSavePanel` 原子导出（零直写按钮） | `M5-07` | 14～24 h |
| **`M5-09`** | 可访问性 / 窄窗 / 外观 | 全站 VoiceOver、提高对比度、减少动态效果、中文 IME 与 `1024×700` 窄窗双态覆盖 | `SchemaCompare` 窄窗双态自适应、全站 `accessibility*` 语义补全、`AppMotion` 减少动态效果适配、明暗/高对比度回归测试 | `M5-08` | 10～18 h |
| **`M5-10`** | SQLite 升级演练 | `V005` 索引迁移、降级先检版本修复与 `v1/v4 → v5` 升级/`v99` 拒写演练 | `storage/mod.rs` 先只读检查 `user_version` 再切 WAL、`migrations/V005__m5_schema_compare_indexes.sql`、`fixtures/sqlite/*.sql` 纯文本可审计种子、实盘生成升级/降级/回滚自动化演练测试、[docs/ops/storage-migration-recovery.md](ops/storage-migration-recovery.md) | `M5-05` | 6～10 h |
| **`M5-11`** | 双库与离线一致性 | 双库 `T05` 端到端闭环（含副本应用重比）、黄金快照桌面/无界面字节级一致与全量回归 | `fixtures/snapshots/{mysql84,postgres17}_*.json`、`acceptance/src/m5_t05_compare.rs`、`scripts/test-dbs.sh --m5`、`TableRayAppTests/M5SchemaCompareParityTests.swift`、[docs/acceptance/T05.md](acceptance/T05.md) | `M5-08`～`M5-10` | 10～16 h |
| **`M5-12`** | `R4` 评审 & 5 人内测 | `R4 · 比较` 三断点明暗视觉评审、5 人安全理解内测与 M6 准入签收 | [docs/acceptance/M5-manual-acceptance.md](acceptance/M5-manual-acceptance.md)、[docs/acceptance/M5-beta-study.md](acceptance/M5-beta-study.md)、5 人内测记录与修复闭环、更新本台账 | `M5-11` | 8～16 h |

### 4.1 推进节奏建议

1. **第一周（引擎契约与双库快照/规范化）**：先完成 `M5-01` 锁定契约与 SPI，随即并行推进 `M5-02`（MySQL 8.4）、`M5-03`（PostgreSQL 17）与 `M5-04`（通用差异与候选改名），每步均先配齐纯确定性 Rust 单元测试。
2. **第二周（迁移包、FFI 与专用比较窗口）**：收口 `M5-05`（迁移包与快照落库）和 `M5-10`（SQLite 升降级演练），通过 `M5-06` 同步 UniFFI 绑定，完成 `M5-07` 与 `M5-08` 专用跨环境比较工作区 UI。
3. **第三周（可访问性打磨与双库/离线一致性验收）**：完成 `M5-09` 全站可访问性/窄窗/高对比度审计与 `M5-11` 双库真实比较 + 临时副本执行重比 + 桌面/无界面黄金快照字节级一致性测试（同时在 Docker 环境下复跑 `./scripts/test-dbs.sh --all` 验证 M1–M5 全量绿灯）。
4. **第四周（`R4` 评审、5 人内测与 M6 准入）**：按 `M5-12` 采集固定三断点明暗/高对比度截图完成 `R4 · 比较` 评审，组织 5 名试用者完成安全理解内测与缺陷闭环，正式签收解锁 `M6`（1.0 稳定发布）。

---

## 5. M5 准出门禁（进入 M6 的 Go / No-Go 清单）

进入 `M6`（1.0 稳定发布）前，以下门禁必须全部实测通过，严禁以未验证结果放行：

1. **蓝图 §14 M5 核心端到端验收（`T05` 双引擎）**：
   - [x] **MySQL 8.4.4 跨环境比较闭环**：开发库多出 `remark`、测试库独有 `legacy_code`、存在 `AUTO_INCREMENT` 计数差异与候选改名列及外键/触发器未覆盖项；默认脚本仅包含 `remark` 新增、`AUTO_INCREMENT` 不误报、候选改名默认不选；在临时副本应用导出脚本后重新比较，`remark` 差异完全消失，而 `legacy_code` 与未覆盖项仍清晰保留在未处理清单；（`./scripts/test-dbs.sh --m5` / `--all`，2027-01-01）
   - [x] **PostgreSQL 17.2 跨环境比较闭环**：覆盖单 Schema 与整库非系统 Schema 比较（含同名多 Schema 消歧），验证序列 `last_value` 不误报、等价类型别名与 `search_path` 折叠、RLS/分区/外键/触发器/部分与表达式索引单列于未覆盖清单；在临时副本应用导出脚本后重新比较，`remark` 差异消失且 `legacy_code` 仍在未处理清单；（同上）
   - [x] **强边界拦截**：跨异构方言（MySQL ↔ PG）及跨主次版本（如 MySQL 8.0 ↔ 8.4、PG 16 ↔ 17）比较在引擎入口即明确拒绝；单表模式下库/Schema 有权但缺表干净生成 `CreateTable`；任一端为 `Protected` / `ReadOnlyGuard` 时快照与迁移计划不自动落盘 SQLite；反转比较方向立即清空全部已勾选差异、候选改名裁决与旧预览（`M5AccessibilityAndCompareUiTests`）；1.0 比较页面**无跨环境直接执行按钮**。无权读取目标库归入 `permission_gaps` 的引擎路径已实现，本轮 `--m5` 未单独注入无权账号，该项标为部分由单测覆盖；
   - [x] **桌面端与无界面离线一致性**：MySQL 8.4 与 PostgreSQL 17 两套黄金快照经 Swift `EngineClient` 与 `tableray-acceptance` 产出的 `rendered_sql_deterministic` SHA-256 一致（MySQL `698f1a786c6c4f581d4277b2259da52a181b8383acac037d3e6961e3b27e9d9a`，PG `f7795ade9871c59ac5aebbbeb2999fd5a2b5fc991f09758b56afd1f2d30c8457`）。
2. **可访问性、外观与存储迁移门禁**：
   - [ ] 浅色 / 深色 / 提高对比度实时切换全站零残影（含 `SchemaCompare/` 与所有既有 AppKit/SwiftUI 视图），对比度达 WCAG AA；减少动态效果、VoiceOver 核心朗读、中文 IME 防误触及 `1440×900` / `1280×800` / `1024×700` 三断点布局全部验收通过；（自动化已覆盖令牌/Reduce Motion/VoiceOver 字符串/状态机；真机三断点与 IME 目视 **待人工执行**）
   - [x] 本地 SQLite `v1 → v5` 与 `v4 → v5` 自动生成 `0600` 备份并无损升级，`user_version = 99` 高版本库明确拒写且零破坏原文件；[docs/ops/storage-migration-recovery.md](ops/storage-migration-recovery.md) 就绪。（`storage::tests::m5_upgrades_*`）
3. **视觉评审、5 人内测与工程质量门禁**：
   - [ ] 完成 `DESIGN.md §8.2 R4 · 比较` 评审并归档 [docs/acceptance/T05.md](acceptance/T05.md) 与 [docs/acceptance/M5-manual-acceptance.md](acceptance/M5-manual-acceptance.md)；（`T05.md` 已归档自动化证据；`R4` 真机截图 **待人工执行**）
   - [ ] 完成 **5 人安全理解内测**（[docs/acceptance/M5-beta-study.md](acceptance/M5-beta-study.md)），5 名试用者独立回答「将写哪个库 / 是否已生效 / 下一步能否重试」**15/15 零误判**；（**待人工执行**）
   - [ ] `./scripts/check.sh`、`./scripts/test-dbs.sh --all`（覆盖 M1–M5 全量双库集成与故障注入）及双轨 CI（`engine-linux` + `macos-app`）全绿，四项零缺陷红线（数据误写 / 精度损失 / 凭据泄漏 / 未知提交自动重试）均为 `0`。（本机 `check.sh` 与重置夹具后的 `--all` 已全绿；远端双轨 CI **未验证**）

---

## 6. M5 关键风险与缓解预案

| 风险 | 触发信号 | M5 内应对预案 |
|---|---|---|
| **双引擎内省文本细节差异导致假阳性（False Positive）满屏** | 同一建表语句在 MySQL 8.4 / PG 17 两套实例上因默认排序规则展开、引号/括号/类型转换装饰或 `search_path` 差异报出大量非真实变化 | 在 `M5-02`/`M5-03` 首周即建立双库「同 DDL 重建自比必须 0 差异」黄金测试矩阵（覆盖所有常用类型、默认值表达式、自增/Identity、复合索引与注释），任何假差异在进入 UI 前直接收口到 `DialectNormalizer` |
| **大库（200+ 表）跨环境采集耗时过长或阻塞主线程** | 逐表查 `information_schema` / `SHOW CREATE TABLE` 导致单次快照超 10 秒 | 严格采用每库固定 7–8 条批量 catalog SQL（零 N+1），全部采集运行在 Rust Tokio 后台与独立 `Metadata` 会话，前端经异步进度展示且支持取消，绝不阻塞主线程 |
| **权限不足被误判为「目标端缺失对象」导致危险迁移脚本** | 目标账号对某 Schema 或 `TRIGGERS` 无权限，差异引擎误以为对象缺失而生成建/删 SQL | 批量采集入口强制先校验目标库/Schema 可见性与 `USAGE` 权限；无权限直接报错或写入 `permission_gaps` 并排除于缺失对比，绝不将“不可见”等价为“不存在” |
| **桌面端与无界面离线一致性出现细微漂移** | Swift 侧对差异项自行排序、过滤或拼接 SQL 导致与 `tableray-acceptance` 输出不一致 | 强制单一真源铁律：**一切规范化、差异排序、候选改名配对、预检与迁移 SQL 渲染 100% 在 Rust 核心引擎完成**，Swift 侧只做只读展示与勾选 ID 传回；通过双套黄金 JSON 快照在 CI 自动做字节级 diff 阻断 |
| **候选改名误配或误导用户造成生产丢数据** | 同表删列 `a` 与增列 `b` 被默认勾选或默认按“删+增”放进脚本 | 强约束：候选改名必须默认 `Unresolved` 且默认不勾选；UI 单独置顶分组并强制显式二选一裁决，未裁决项绝不进入迁移 SQL |
| **5 人内测暴露安全理解歧义或高危操作混淆** | 任一受试者答错“将写哪个库 / 是否已生效 / 能否重试”或误以为比较页点击按钮会直接改库 | 预留 `M5-12` 专属修复迭代缓冲；根据录屏/复盘立即优化环境锁定条文案、比较页「仅导出脚本，不会直接修改目标库」显式徽标或待核实引导，并重新验证至零误判 |

---

## 7. M5 执行追踪台账（每轮交付后原位更新）

> 落实 [AGENTS.md](../AGENTS.md) 要求：每完成一张开发卡，在此原位更新状态、实测命令、指标与阻断项；缺失实机/容器环境如实标为「未验证」。

### 7.1 M5 开发卡状态表

| 卡号 | 映射需求 | 任务名称 | 状态 | 完成日期 | 关键产出 / 验收文档 | 实测命令与结果摘要 | 阻断项 / 备注 |
|---|---|---|---|---|---|---|---|
| `M5-01` | `T05` 契约与 SPI | `tableray-domain` 比较模型与 `DialectNormalizer`/`Emitter` SPI | `已完成` | 2027-01-01 | `domain/src/compare.rs`、SPI 扩展；commit `b5b90c4` | `cargo test -p tableray-domain` 纳入 `check.sh` 全绿 | 无 |
| `M5-02` | `T05` MySQL 8.4 | `tableray-mysql` 批量快照、`MySqlNormalizer` 与 `MySqlMigrationEmitter` | `已完成` | 2027-01-01 | `mysql/src/{schema,normalizer}.rs`；commit `c89205e` | crate 单测 + 本轮 `--m5` 实库采集 | 无 |
| `M5-03` | `T05` PG 17 | `tableray-postgres` 批量快照、`PostgresNormalizer` 与 `PostgresMigrationEmitter` | `已完成` | 2027-01-01 | `postgres/src/{schema,normalizer}.rs`；commit `4c2e7cb` | crate 单测 + 本轮 `--m5` 实库采集 | 无 |
| `M5-04` | `T05` 差异引擎 | `tableray-runtime` 确定性差异引擎与候选改名人工裁决 | `已完成` | 2027-01-01 | `runtime/src/schema/compare.rs`；commit `a123c75` | `schema::compare::tests` 全绿 | 无 |
| `M5-05` | `T05` 迁移包与落库 | `MigrationPlan`、预检查询、`PlanOnly` 原子导出与快照落库 | `已完成` | 2027-01-01 | `runtime/src/schema/migration.rs`；commit `b8d8788` | `migration_plan_orders_phases_suppresses_redundant_index_and_exports_atomically` 全绿 | 无 |
| `M5-06` | FFI 边界 | `tableray_ffi_v1` M5 比较契约与 Swift `EngineClientM5` | `已完成` | 2027-01-01 | `ffi/src/m5_types.rs`、`EngineClientM5.swift`；commit `6c5e543` | `./scripts/gen-bindings.sh --check` 零漂移 | 无 |
| `M5-07` | `T05` UI 壳层 | 独立比较窗口场景、双端选择器与方向锁定/反转重置 | `已完成` | 2027-01-01 | `SchemaCompare/` 场景与入口；commit `fffa13f` | `swift test` + SwiftLint 全绿 | 真机入口走查待 `M5-12` |
| `M5-08` | `T05` UI 主视图 | 差异树、候选改名裁决卡、详情 Diff、SQL/预检预览与导出 | `已完成` | 2027-01-01 | 差异树/裁决卡/导出栏；commit `e88b433` | `swift test` + SwiftLint 全绿 | 真机视觉待 `M5-12` |
| `M5-09` | 可访问性 / 窄窗 | 全站 VoiceOver、高对比度、减少动态效果、IME 与窄窗双态 | `自动化已完成` | 2027-01-01 | `AppMotion.swift`、`AccessibilityHelpers.swift`；commit `e553a5a` | `M5AccessibilityAndCompareUiTests` 6/6 | 真机 IME/三断点/VoiceOver 朗读待人工 |
| `M5-10` | SQLite 迁移演练 | `V005` 索引迁移与 `v1/v4 → v5` 升级备份、`v99` 降级拒写 | `已完成` | 2027-01-01 | `V005`、升降级演练；commit `8ed839a` | `m5_upgrades_v1/v4_fixture_to_v5_*` 与 `v99` 拒写单测全绿 | 无 |
| `M5-11` | 双库与离线一致性 | 双库 `T05` 闭环、黄金快照字节级一致与全量回归 | `已完成` | 2027-01-01 | `fixtures/snapshots/`、`m5_t05_compare.rs`、`M5SchemaCompareParityTests`、[T05.md](acceptance/T05.md) | `./scripts/check.sh` 全绿（Rust 86 passed / 2 ignored；Swift Testing 82）；重置夹具后 `./scripts/test-dbs.sh --all` 全绿 | 首次 `--all` 因 4 日容器残留 D07 行导致 M2 失败，reset 后复跑通过 |
| `M5-12` | `R4` & 5 人内测 | `R4 · 比较` 视觉评审、5 人安全理解内测与 M6 准入签收 | `整改收口已完成 / 待人工执行` | — | [m5-review-and-remediation.md](m5-review-and-remediation.md)、[M5-manual-acceptance.md](acceptance/M5-manual-acceptance.md)、[M5-beta-study.md](acceptance/M5-beta-study.md)、[fixtures/m5/](../fixtures/m5/) | 已完成 M5 全面审查与 P0/P1/P2 整改（双端库/Schema/表联动下拉选择、弹窗统一、PG 默认值与 `COLLATE`/`IDENTITY` 修复、裁决卡方向修正、主动作层级与可访问性收口）；Rust 全量单测、`cargo deny`、边界/UniFFI 零漂移、SwiftLint `--strict` 0 违例、Swift Testing 83/83、`./scripts/test-dbs.sh --m5` 均全绿 | **阻断 M6 签收**：R4 真机截图与 15/15 5 人内测待人工；远端双轨 CI 未验证 |

### 7.2 `R4 · 比较` 视觉与交互评审记录（`M5-12` 填写）

| 评审项 | 检查范围（`1440×900` / `1280×800` / `1024×700`，浅色 / 深色 / 提高对比度） | 实测结果 | 截图索引 / 备注 |
|---|---|---|---|
| 5 大比较界面状态 | 整库/Schema 差异树 / 单表聚焦与范围切换 / 方向反转清空重置 / 候选改名人工二选一 / 迁移 SQL 与未覆盖清单 | `待执行` | 按 `M5-manual-acceptance.md` 固定数据集采集 |
| 可访问性与系统矩阵 | VoiceOver 核心朗读 / 提高对比度 / 减少动态效果 / 中文 IME 零误触 / `1×` & `2×` 缩放 / 窄窗双态切换 | `待执行` | 校验环境锁定条与「导出迁移 SQL」永不裁切 |
| `R4` 准出关键提问 | 能否 10 秒内准确指出“哪一端会变化”“哪些差异不在脚本中” | `待执行` | 零误判准出 |

### 7.3 5 人安全理解内测记录（`M5-12` 填写）

| 试用者编号 | 主要常用引擎 | 核心任务完成情况 | Q1：将写哪个库 | Q2：是否已生效 | Q3：能否重试 | 暴露问题与回退旧工具原因 |
|---|---|---|---|---|---|---|
| `P1` | `待填写` | `待执行` | `待测` | `待测` | `待测` | — |
| `P2` | `待填写` | `待执行` | `待测` | `待测` | `待测` | — |
| `P3` | `待填写` | `待执行` | `待测` | `待测` | `待测` | — |
| `P4` | `待填写` | `待执行` | `待测` | `待测` | `待测` | — |
| `P5` | `待填写` | `待执行` | `待测` | `待测` | `待测` | — |

### 7.4 M6 交接预留项（`M5-12` 复盘时锁定）

- **1.0 发布前打包与签名衔接**：M5 交付的 `v1/v4 → v5` SQLite 升级与降级演练样本及救援文档将直接纳入 `M6` 全新 macOS 标准用户安装/升级/恢复清单（`docs/ops/release-checklist.md`）。
- **5 人内测反馈分流**：阻断级安全理解缺陷必须在 M5 内清零；非阻断体验细节与 1.x 呼声按回退频次排入 `M6` 收口清单或 1.x 路线图。
