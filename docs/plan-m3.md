# TableRay M3 阶段详细技术方案与实施计划（plan-m3.md）

> M3 · 编辑与导出（0.3）：严格遵循「**先无界面故障注入闭环（`D07`），再接桌面端写入 UI**」原则，完整交付 `blueprint.md §14 M3` 的 **`T02`（MySQL 8.4 InnoDB 与 PostgreSQL 17 主键表本地暂存编辑、短事务整行已加载列锁定复核 `ADR-0001`、三值并发冲突与 `RowAlreadyDeleted`）**、**统一 `VerificationItem` 写前落盘与分级门控闭环（`ADR-0002`）**、**`T06` 导出部分（RFC 4180 / 电子表格安全 CSV 与 JSON 流式原子导出 + 百万行内存门禁 + 统一任务中心）**，并完成 `DESIGN.md §8.2` 的 **`R2 · 编辑`** 视觉与安全理解评审。

| 元信息 | 内容 |
|---|---|
| **阶段编号** | `M3`（编辑与导出 · `0.3`） |
| **文档版本** | `Plan M3 V1.0` |
| **编制日期** | `2026-12-27` |
| **权威层级** | `blueprint.md > DESIGN.md > dev-landing.md > plan-*.md > code` |
| **依据文档** | [blueprint.md](../blueprint.md)（V1.2） · [DESIGN.md](../DESIGN.md)（V1.1） · [dev-landing.md](../dev-landing.md)（V1.2） · [GLOSSARY.md](../GLOSSARY.md) · [AGENTS.md](../AGENTS.md) · [plan-m2.md](plan-m2.md) |
| **关联 ADR** | [ADR-0001](adr/0001-row-level-loaded-column-conflict-verification.md) · [ADR-0002](adr/0002-verification-items-and-object-write-gating.md) · [ADR-0003](adr/0003-uniffi-pull-event-stream-and-opaque-batch-payload.md) · [ADR-0004](adr/0004-thin-xcodeproj-with-local-swiftpm-app-package.md) · [ADR-0006](adr/0006-uniffi-batch-encoding-and-polling.md) · [ADR-0007](adr/0007-mysql-8-4-driver-and-tls-verification.md) · [ADR-0008](adr/0008-postgres-17-driver-and-extended-query.md) · [ADR-0009](adr/0009-nstableview-wide-grid-performance.md) |
| **参考工时** | `125～220 h`（双引擎基线，按单人 + AI 协作口径估算） |
| **阶段状态** | `M3-01～M3-09 工程实现与双库自动化验收（含 D07 硬闸门、全量 check.sh 与 Debug .app 构建）全部完成；待人类桌面执行 M3-11/R2 人工验收（见 docs/acceptance/M3-manual-acceptance.md）与百万行导出正式压测补录` |

> 本文档受 [AGENTS.md](../AGENTS.md) 约束，既是 M3 的详细工程技术方案，也是本阶段的动态执行台账；每完成一张开发卡，须在第 7 节原位更新完成状态、实测证据、验收文档链接与阻断项。

---

## 1. M3 目标、M2 交接基线与范围边界

### 1.1 阶段目标

M3（0.3 编辑与导出）是 TableRay **首次向目标数据库执行结构化图形写入**的关键安全里程碑。本阶段以「数据误写、精度损失、凭据泄漏、未知提交自动重试四项零缺陷」为硬门禁，交付四大工程闭环：

1. **双库无界面并发复核与真实 TCP 协议帧故障注入前置（`D07`）**：在接通桌面端编辑 UI 之前，先在 Rust 引擎落地完整的 `EditDraft → RowChangePlan → Apply 短事务整行已加载列锁定复核（ADR-0001）` 与统一 `VerificationItem` 写前落盘/分级门控/一键只读核验（`ADR-0002`），并在 `tableray-acceptance` 内嵌本地真实 TCP 协议帧代理（`127.0.0.1:0` → Docker `mysql:8.4.4` / `postgres:17.2`，**生产驱动零 `#[cfg(test)]` 模拟钩子**），实测通过并发冲突、`RowAlreadyDeleted` 与发送 `COMMIT` 前/中/回包前断线注入。
2. **双引擎受控图形编辑与冲突审查闭环（`T02`）**：在既有 `NSTableView` 网格之上落地仅驻留内存的本地 `EditDraft`（新增/修改/删除三元标记、单格撤销与 `⌘Z`、批量粘贴越界映射预览、超长 `Unloaded` 编辑前必拉全值、只读/二进制列保护、草稿关闭保护）、目标绑定的变更审查面板（`Protected` 二次输入库名确认、默认折叠参数化 SQL）、三值并发冲突审查（默认聚焦「返回修改」，绝不预选强制覆盖）与「已提交但回读失败仅允许重试读取」保护。
3. **统一 `VerificationItem` 核验消警与分级门控闭环（`ADR-0002`）**：打通结构化写入产生 `Object` 级待核实项（硬阻断同表写入）与手写 SQL 断线产生 `Database` 级待核实项（同库窗口顶部常驻横幅 + 写前二次知情确认）的完整生命周期；提供「一键只读核验比对（预期 vs 实时回读）」为首选出口、「记录原因后手动消警」为兜底，且进程崩溃或重启后状态持久保留、永不自动重放，同步驱动菜单栏最高优先级 `Attention` 态（零敏感信息）。
4. **CSV / JSON 流式原子导出与统一任务中心（`T06` 导出）**：将 M1 的 `bench_export.rs` 基准演进为正式产品化导出引擎，支持三类互斥范围（`Selection` / `LoadedBuffer` / `FullQuery`，严禁将截断结果标为全量或暗中重跑手写 SQL）、CSV 双模式（默认 RFC 4180 无损交换 + 可选电子表格公式防注入转义 + 自定义 `NULL` 哨兵）与 JSON 双格式（流式 Array / NDJSON），落地 `mpsc(2)` 背压、同目录 `0600` 临时文件 + `fsync` + 原子重命名、取消/磁盘满零损毁与 `100 万行 ≤ 128 MiB` 正式内存门禁，并交付统一任务中心 UI 与 `R2 · 编辑` 视觉评审归档。

### 1.2 M2 基线交接盘点

| 维度 | 仓库当前已就绪基线（M2 终态） | M3 衔接与增量演进点 |
|---|---|---|
| **Rust 7-Crate 架构与守卫** | `domain`、`transport`、`runtime`、`mysql`、`postgres`、`ffi`、`acceptance` 7-crate 边界稳固；`scripts/check-boundaries.sh`、`cargo-deny`（零豁免）与双轨 CI 全绿 | M3 在 `tableray-domain` 新增 `edit.rs` / `task.rs` / `export.rs`（纯无 I/O）；在 `tableray-runtime` 新增 `grid/`（`draft`/`plan`/`apply`）、`task/`（`manager`/`verification`）与 `transfer/export.rs`；在 `tableray-acceptance` 新增 `tcp_fault_proxy.rs` 与 `d07_t02_t06.rs`，不新增 crate、不破坏 DAG |
| **本地 SQLite 持久化** | `LocalStore` 单写通道（WAL、`0600` 权限、ULID、RFC 3339）已运行至 `V002`；`V001__init.sql` 已建齐 `change_plans`、`task_jobs`、`execution_receipts`、`verification_items` 4 张表 | 严格保持 `V001`、`V002` 不可变；追加 `V003__m3_plan_and_receipt_indexes.sql` 补充 `execution_receipts(task_id)`、`task_jobs(plan_id)` 唯一防重索引及 `change_plans(plan_status)` 查询索引，同时验证 `V002 → V003` 自动备份升级 |
| **双引擎元数据与值解码** | `TypedValue` 11 态完备、`fetch_cell_full_value` 按 `RowIdentity` 拉全值已通；`describe_table_keys` 已读取主键与 `is_partitioned_parent` / `is_foreign_table` | `describe_table_keys` 需扩展表级/列级可编辑性元数据：MySQL 补采 `ENGINE`（校验 `InnoDB`）、`EXTRA`（生成列/自增）与默认值；PG 补采 `attgenerated`、`attidentity`、`atthasdef` 与表写权限（`INSERT`/`UPDATE`/`DELETE`） |
| **流式导出基准** | `runtime/src/transfer/bench_export.rs` 已跑通 RFC 4180 CSV 写入、同目录 `0600` 临时文件、`sync_all` + 原子 `rename` 与 `mpsc(2)` 背压（M1 `D05` 实测通过） | 将 `bench_export.rs` 泛化并重构为正式 `runtime::transfer::export`：补齐 `Selection`/`LoadedBuffer`/`FullQuery` 范围、自定义 `NULL` 哨兵、电子表格公式安全转义、JSON Array/NDJSON 编解码，并接入 `TaskManager` 进度/取消/回执体系 |
| **macOS 网格与工作区 UI** | `PaginatedTableTabView`、`GridTableViewCoordinator`（200 列可视列裁剪 `ADR-0009`）、`RowInspectorView`、`TableBottomFooterView`、`WorkspaceToolbarView`、`StatusBarController` 与关闭保护框架已落地 | 在 `DataGrid/` 原位增加本地 `EditDraft` 暂存态、三元角标/行标、内联单元格编辑器与越界粘贴预览；新增 `DataGrid/EditReviewSheet.swift`、`ConflictResolutionSheet.swift`；新增 `TransferTasks/` 目录承接导出面板、任务中心与待核实核验弹窗；`MenuBar` 接入任务中心 `Busy`/`Attention` 实时联动 |
| **待核实项基础** | M2 已落地 `verification_items` 表的 `QueryRun` 断线库级落盘、查询与手动消警 | M3 补齐 `TaskJob` 对象级待核实项落盘、`runtime` 统一写前门控（`Object` 硬阻断 + `Database` 二次知情确认令牌）与 `probe_verification` 一键只读核验比对引擎 |

### 1.3 范围边界（严格防膨胀）

| M3 必交付（Do） | M3 明确不做（Don't，严格留待后续阶段） |
|---|---|
| `D07` 双库无界面并发冲突与真实 TCP 协议帧断线故障注入代理（零生产驱动测试钩子） | SSH 隧道与 `SSH_ASKPASS`（尖刺 `S5` 属进 M4 前必过） |
| `T02` MySQL 8.4 InnoDB 与 PostgreSQL 17 普通主键表图形编辑：本地暂存 `EditDraft`、增删改、单项/`⌘Z` 撤销、粘贴越界映射预览、`Unloaded` 编辑前先拉全值、二进制/生成列/主键列只读护栏、短事务整行已加载列锁定复核（`ADR-0001`）、三值并发冲突与 `RowAlreadyDeleted`、单批 `200 行` 上限、`CommittedReadbackFailed` 仅重读保护、草稿关闭保护 | 无主键表或靠唯一键编辑、修改主键列值、联合查询/视图编辑、二进制原位十六进制编辑（仅支持查看/导出/可空置 `NULL`）；表结构设计器与白名单 DDL 执行（`T04` 留待 M4） |
| `ADR-0002` 统一 `VerificationItem` 写前落盘、崩溃/重启残留任务恢复、`Object` 级同表硬阻断、`Database` 级顶部横幅 + 写前二次知情确认、`probe_verification` 一键只读核验比对、`clear_verification_manually` 手动消警、菜单栏 `Attention` 三态联动 | 跨环境结构比较、候选改名裁决与迁移包导出（`T05` 留待 M5）；多语句 `ScriptRun` 后台任务三段报告（留待 M4） |
| `T06` 导出部分：`Selection` / `LoadedBuffer` / `FullQuery` 三互斥范围、CSV 原始 RFC 4180 无损模式 + 电子表格安全转义模式 + 自定义 `NULL` 哨兵、JSON Array / NDJSON、流式背压与同目录 `0600` 临时文件原子重命名、取消与磁盘满零损毁已有目标文件、`100 万行 ≤ 128 MiB` 正式门禁、统一任务中心（进度/取消/回执） | CSV 全文件预检、映射与分批遇错即停导入及导出未导入剩余行（`T06` 导入部分留待 M4）；XLSX / SQL 转储编解码器（留待 1.x+） |
| `R2 · 编辑` 设计与交互评审（6 大界面状态、三断点宽窄窗、浅/深/高对比度、VoiceOver、中文 IME、5 项零误判安全核验）与 `docs/acceptance/D07.md`、`T02.md`、`T06-export.md` 归档 | SQL 代码补全联想（留待 M4）；签名公证与 `.dmg` 发行打包（留待 M6） |

---

## 2. M3 总体架构与推进主线

### 2.1 模块演进全景

M3 严格维持 7-crate Rust 依赖 DAG 与薄壳 SwiftPM 边界，把「草稿计划 / 短事务复核 / 写前门控 / 流式原子导出 / 任务回执」全部收敛在 `tableray-runtime`，把「真实 TCP 故障注入代理」隔离在 `tableray-acceptance`，Swift 侧只负责交互暂存视图、审查/冲突弹窗与任务中心呈现：

```mermaid
flowchart TB
    subgraph Swift["macOS 原生壳层 (TableRayApp SwiftPM 包)"]
        DG["DataGrid (暂存草稿三元标记 / 内联编辑 / 越界粘贴预览 / 关闭保护)"]
        RV["EditReview & Conflict Sheets (目标绑定审查 / Protected核对 / 三值冲突)"]
        TT["TransferTasks (导出面板 / 统一任务中心 / 待核实核验弹窗 / 库级横幅)"]
        MB["MenuBar/StatusBarController (Attention > Busy > Idle 实时联动 · 零泄露)"]
        EC["Services/EngineClientM3* (唯一 import TableRayBridge)"]
    end

    subgraph Engine["Rust 核心引擎 (tableray-ffi → tableray-runtime → domain + mysql + postgres)"]
        DOM["tableray-domain (edit / task / export 纯无 I/O 契约 · TableEditCapability)"]
        GR["runtime::grid (draft校验 / RowChangePlan冻结 / Apply短事务锁定复核 ADR-0001)"]
        TK["runtime::task (TaskManager调度 / VerificationGate分级门控 / probe只读核验 ADR-0002)"]
        EX["runtime::transfer::export (CSV双模式 / JSON流式 / mpsc(2)背压 / 0600原子落盘)"]
        ST["runtime::storage (SQLite单写 · V003防重索引 · change_plans/task_jobs/receipts/verifications)"]
        DRV["tableray-mysql (8.4.4) & tableray-postgres (17.2) (Apply短事务 / FOR UPDATE / 写权限探测)"]
    end

    subgraph Acc["tableray-acceptance (无界面验收 + 故障注入)"]
        PX["tcp_fault_proxy (本地 127.0.0.1:0 协议帧代理 · COMMIT前/应答前真实 TCP RST)"]
        D07["d07_t02_t06 (双库并发冲突 / 断线门控 / 百万行导出内存门禁)"]
    end

    DG & RV & TT --> EC
    TT --> MB
    EC --> GR & TK & EX
    GR --> TK
    GR & TK & EX --> ST
    GR & TK & EX -.->|domain::spi| DRV
    GR & TK & EX --> DOM
    D07 --> PX
    D07 --> GR & TK & EX
    PX -.->|Docker MySQL 8.4.4 / PG 17.2| DRV
```

### 2.2 关键路径与「先无界面 `D07` 再接 UI」推进拓扑

遵循 `dev-landing.md §13.3` 与 `plan-m2.md §7.4` 的硬性顺序：引擎侧必须先完成 `M3-01 → M3-02 → M3-03 → M3-04 (D07)` 并在无界面真实双库 + TCP 断线代理下全绿，之后才合入桌面端写入 UI；导出与任务中心后端（`M3-05`）可在 `M3-03` 落定 `TaskManager` 后并行推进：

```mermaid
flowchart LR
    subgraph GateD07["第一阶段 · D07 引擎核心与真实故障注入闭环 (无界面必先全绿)"]
        M301["M3-01 可编辑性探测、领域模型与 V003 存储"]
        M302["M3-02 双库短事务整行锁定复核引擎 (ADR-0001)"]
        M303["M3-03 统一任务中心、写前门控与只读核验引擎 (ADR-0002)"]
        M304["M3-04 【D07 硬闸门】真实 TCP 协议帧故障代理与双库无界面验收"]
    end

    subgraph TransferEngine["第二阶段 · T06 导出引擎与 FFI 契约"]
        M305["M3-05 CSV/JSON 正式流式原子导出引擎与百万行内存门禁"]
        M306["M3-06 tableray-ffi v1 增量契约与 Swift EngineClientM3 绑定"]
    end

    subgraph MacUI["第三阶段 · macOS 原生编辑、冲突与任务中心 UI"]
        M307["M3-07 DataGrid 本地暂存编辑、三元标记、越界粘贴与草稿关闭保护"]
        M308["M3-08 变更审查、Protected 二次核对与三值并发冲突面板"]
        M309["M3-09 导出面板、统一任务中心、待核实核验弹窗与菜单栏联动"]
    end

    subgraph FinalVerify["第四阶段 · 双库端到端验收与 R2 评审"]
        M310["M3-10 T02/T06 双库端到端回归与 100 万行导出正式压测"]
        M311["M3-11 R2 编辑视觉/安全理解评审与三维验收归档 (M4 准入)"]
    end

    M301 --> M302
    M301 --> M303
    M302 --> M304
    M303 --> M304
    M303 --> M305
    M304 --> M306
    M305 --> M306
    M306 --> M307
    M306 --> M309
    M307 --> M308
    M308 --> M310
    M309 --> M310
    M310 --> M311
```

---

## 3. 详细技术方案

### 3.1 子方案 A：可编辑性探测、领域模型与不可变 `RowChangePlan`（`M3-01`）

#### 3.1.1 双引擎表/列可编辑性元数据扩展

M2 的 `TableKeyInfo` 仅包含主键列名、基础 `ColumnMeta`、`is_partitioned_parent` 和 `is_foreign_table`。为严格落地 `blueprint.md §6.1` 首版可编辑性边界，在 `tableray-domain/src/metadata.rs` 扩展 `ColumnEditability` 与 `TableEditMetadata`（向后兼容 M2 字段）：

```rust
pub enum ColumnEditMode {
    /// 允许原位文本/类型编辑（以及可空列设为 NULL / 新增行设为 DbDefault）。
    Editable,
    /// 二进制 / 几何 / 复杂自定义类型 / 未知 OID：禁止原位文本编辑；
    /// 仅当列允许 NULL 时，允许显式置为 NULL（查看/十六进制/导出始终可用）。
    NullOnlyWhenNullable { reason: String },
    /// 主键列（修改已有行时只读）、生成列或无写权限：完全只读。
    ReadOnly { reason: String },
}

pub struct ColumnEditInfo {
    pub meta: ColumnMeta,
    pub is_primary_key: bool,
    pub is_generated: bool,
    pub is_auto_increment_or_identity: bool,
    pub has_default: bool,
    pub edit_mode: ColumnEditMode,
}

pub struct TableEditCapability {
    pub target: ObjectIdentity,
    pub schema_digest: String,            // 基于列序/类型/主键/可空计算的确定性 SHA-256 指纹
    pub editable: bool,
    pub read_only_reason: Option<String>, // 如 "无主键" / "MySQL 非 InnoDB 引擎" / "PG 分区父表" / "ReadOnlyGuard" / "账号无写权限"
    pub primary_key_columns: Vec<String>,
    pub columns: Vec<ColumnEditInfo>,
}
```

- **MySQL 8.4 探测规则（`tableray-mysql/src/metadata.rs`）**：
  - 查 `information_schema.TABLES` 的 `ENGINE` 与 `TABLE_TYPE`：仅 `TABLE_TYPE = 'BASE TABLE'` 且 `ENGINE = 'InnoDB'` 才允许图形编辑（视图、MyISAM、MEMORY 等显式返回 `editable = false` 及原因）；
  - 查 `information_schema.COLUMNS` 补采 `EXTRA`、`COLUMN_DEFAULT`、`DATA_TYPE`：
    - `EXTRA` 含 `GENERATED`（`VIRTUAL GENERATED` / `STORED GENERATED`）→ `is_generated = true`、`ReadOnly`；
    - `DATA_TYPE` 为 `blob` / `tinyblob` / `mediumblob` / `longblob` / `binary` / `varbinary` / `geometry` / `point` / `linestring` / `polygon` / `multipoint` / `multilinestring` / `multipolygon` / `geomcollection` → `NullOnlyWhenNullable`；
  - 结合 `SafetyProfile::ReadOnlyGuard` 与账号 `server_read_only_enforced` 封顶为只读。
- **PostgreSQL 17 探测规则（`tableray-postgres/src/metadata.rs`）**：
  - 仅 `relkind = 'r'`（普通表）且有主键才允许图形编辑；`'p'`（分区父表）、`'f'`（外部表）、`'v'`/`'m'`（视图/物化视图）返回 `editable = false` 及明确原因；
  - 查 `pg_attribute` 补采 `a.attgenerated::text`、`a.attidentity::text`、`a.atthasdef` 及 `t.typname` / `t.typtype`：
    - `attgenerated != ''` → `is_generated = true`、`ReadOnly`；
    - `attidentity == 'a'`（`GENERATED ALWAYS AS IDENTITY`）→ 新增/修改均只读（除非显式采用 `DbDefault`）；
    - `bytea`、`geometry`、`geography`、未知自定义复合/域类型 → `NullOnlyWhenNullable`；
    - `numeric`、`uuid`、`json`、`jsonb` 及标准基础数组（如 `text[]`、`int4[]`）保持 `Editable` 并按原始字符串/文本字面保真参数化传递；
  - 用 `has_table_privilege(c.oid, 'INSERT')` / `'UPDATE'` / `'DELETE'` 精确反映账号级写权限，权限不足时直接给出“当前账号无本表写入权限”，不等到提交时报错。

#### 3.1.2 `EditDraft` 与不可变 `RowChangePlan` 领域契约（`tableray-domain/src/edit.rs`）

```rust
pub const MAX_ROWS_PER_COMMIT_BATCH: usize = 200;

pub enum RowChangeKind {
    Insert,
    Update,
    Delete,
}

/// 单行修改意图：强制携带该行读取时全部已加载非生成列的原始 TypedValue（用于 ADR-0001 整行复核）。
pub struct RowUpdateDraft {
    pub row_identity: RowIdentity,
    /// 读取时该行所有已加载非生成列快照（未修改的 Unloaded 列以 TypedValue::Unloaded 占位，复核时跳过）。
    pub loaded_original_cells: Vec<NamedTypedValue>,
    /// 仅包含本次真正被用户修改的列及目标值（不得包含主键列或生成列）。
    pub changed_cells: Vec<NamedTypedValue>,
}

/// 单行删除意图：同样携带读取时全部已加载非生成列快照，防止误删已被他会话修改的记录。
pub struct RowDeleteDraft {
    pub row_identity: RowIdentity,
    pub loaded_original_cells: Vec<NamedTypedValue>,
}

/// 单行新增意图：显式支持 TypedValue::DbDefault / Null / EmptyString。
pub struct RowInsertDraft {
    pub client_row_key: String,
    pub cells: Vec<NamedTypedValue>,
}

pub struct EditDraftSubmission {
    pub target: ObjectIdentity,
    pub base_schema_digest: String,
    pub inserts: Vec<RowInsertDraft>,
    pub updates: Vec<RowUpdateDraft>,
    pub deletes: Vec<RowDeleteDraft>,
}
```

- **`prepare_row_changes` 校验与冻结规则（预览阶段零写锁）**：
  1. 校验 `ConnectionProfile` 当前 `config_revision == target.config_revision`（防止修改配置后旧草稿错写）；
  2. 校验 `SafetyProfile != ReadOnlyGuard`；
  3. 校验 `VerificationGate`：若同表存在未消警 `Object` 级 `VerificationItem`，直接阻断生成可执行计划并返回核验跳转引导；
  4. 校验实时 `TableEditCapability.schema_digest == base_schema_digest`（若表结构漂移则作废草稿计划并提示刷新）；
  5. 校验总变更行数 `inserts + updates + deletes` 在 `1..=200` 区间内（超 `200` 行返回明确分批提示，绝不静默截断）；
  6. 校验无修改主键列、无写入生成列、无对 `NullOnlyWhenNullable` 列写入非 `Null` 文本、无把 `TypedValue::Unloaded` 作为目标值提交（杜绝以截断预览覆写真实长值！）；
  7. 将 `updates` 与 `deletes` 合并按 `RowIdentity.pk_values` 原始 `TypedValue` 确定性字典序升序排序（统一加锁顺序，消除并发批提交交叉死锁风险）；
  8. 冻结生成不可变 `RowChangePlan`（带 `plan_id = "plan_<ULID>"`、受影响行列汇总、按方言生成的脱敏参数化 SQL 预览文本、`requires_protected_confirmation` 与 `unacknowledged_db_verifications` 标记），写入 SQLite `change_plans(plan_kind='row_edit', plan_status='prepared')`。

#### 3.1.3 本地 SQLite `V003` 不可变追加迁移

严格保持 `V001__init.sql` 与 `V002__sidebar_queries_and_history_enrichment.sql` 原字不动，追加 `engine/crates/runtime/migrations/V003__m3_plan_and_receipt_indexes.sql`（升级 `CURRENT_SCHEMA_VERSION = 3`）：

```sql
-- TableRay Local SQLite Schema V003 (Immutable once shipped; append V004+ for future changes).
-- Adds M3 lookup indexes and DB-level single-execution idempotency guard for change plans.

CREATE INDEX IF NOT EXISTS idx_change_plans_status_time
    ON change_plans(plan_kind, plan_status, created_at DESC);

CREATE UNIQUE INDEX IF NOT EXISTS idx_task_jobs_unique_plan_id
    ON task_jobs(plan_id)
    WHERE plan_id IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_execution_receipts_task_step
    ON execution_receipts(task_id, step_index ASC, recorded_at ASC);
```

> **设计价值**：`idx_task_jobs_unique_plan_id` 在数据库物理层锁死了「同一 `plan_id` 永不可被二次启动执行」，哪怕 UI 连点、并发调用或崩溃重启后重放，SQLite 唯一索引也会直接阻断重复提交。

---

### 3.2 子方案 B：双引擎短事务整行锁定复核引擎（落地 `ADR-0001`，`M3-02`）

#### 3.2.1 独立 `Apply` 会话与驱动 SPI 扩展

变更执行一律通过专用 `SessionPurpose::Apply` 物理会话执行，绝不复用 `Browse` 或 `Query` 会话（彻底杜绝与用户手写显式事务混用）。在 `tableray-domain/src/spi.rs` 为 `DriverSession` 增量添加结构化短事务原语：

```rust
/// Driver-level atomic short-transaction primitives for `SessionPurpose::Apply` (ADR-0001).
fn begin_apply_tx<'a>(&'a mut self) -> BoxFuture<'a, Result<(), EngineError>>;

/// Executes `SELECT <loaded_non_gen_cols> FROM <qualified_table> WHERE <pk> FOR UPDATE`
/// returning `Ok(None)` when the row was deleted by another session (`RowAlreadyDeleted`).
fn lock_and_read_row_for_update<'a>(
    &'a mut self,
    target: &'a ObjectIdentity,
    row_identity: &'a RowIdentity,
    columns_to_read: &'a [String],
) -> BoxFuture<'a, Result<Option<Vec<NamedTypedValue>>, EngineError>>;

/// Executes `UPDATE <qualified_table> SET <changed_cols_only> WHERE <pk>`.
fn execute_row_update<'a>(
    &'a mut self,
    target: &'a ObjectIdentity,
    row_identity: &'a RowIdentity,
    changed_cells: &'a [NamedTypedValue],
) -> BoxFuture<'a, Result<u64, EngineError>>;

/// Executes `DELETE FROM <qualified_table> WHERE <pk>`.
fn execute_row_delete<'a>(
    &'a mut self,
    target: &'a ObjectIdentity,
    row_identity: &'a RowIdentity,
) -> BoxFuture<'a, Result<u64, EngineError>>;

/// Executes `INSERT INTO <qualified_table> (<cols>) VALUES (...)` omitting or emitting `DEFAULT` for `DbDefault`.
fn execute_row_insert<'a>(
    &'a mut self,
    target: &'a ObjectIdentity,
    cells: &'a [NamedTypedValue],
) -> BoxFuture<'a, Result<u64, EngineError>>;

/// Sends `COMMIT` and waits for explicit server acknowledgement.
/// Network drop after sending `COMMIT` MUST return `EngineError(UnknownCommit, ExecutionPhase::Commit, KnownEffect::Unknown)`.
fn commit_apply_tx<'a>(&'a mut self) -> BoxFuture<'a, Result<(), EngineError>>;

fn rollback_apply_tx<'a>(&'a mut self) -> BoxFuture<'a, Result<(), EngineError>>;
```

#### 3.2.2 引擎侧 `TypedValue` 精确比对契约（零 SQL 隐式类型转换误差）

在 `tableray-runtime/src/grid/compare.rs` 实现纯确定性 `typed_values_match_for_conflict(original: &TypedValue, current: &TypedValue) -> bool`：

| 原值类型 | 比对规则 | 设计说明 |
|---|---|---|
| `Unloaded { .. }`（未修改列） | **显式跳过**（不参与 `SELECT` 列列表也不触发误报冲突） | 落实 `ADR-0001`：免于为未修改的 `8 MiB` 超长列重复传输全值；若用户修改了该列，则在编辑前已先拉全值，此时 `original` 已是完整 `Text`/`Blob` 并参与比对 |
| `Null` vs `EmptyString` | **严格不等** | 绝不将空串与 `NULL` 混同 |
| `Int64` / `UInt64` | 数值精确相等（含跨符号无损数值比较如 `Int64(42) == UInt64(42)`） | 无浮点近似，64 位边界保真 |
| `Decimal { raw, .. }` | 规范化十进制数值比较（如 `"10.50"` 与 `"10.50"` 相等，精确比对整数与小数有效位；绝不转 `f64`） | 防止 MySQL/PG 标度尾零表达差异误报，同时保证金额 `0.000001` 变化 100% 捕获 |
| `Text` / `Temporal` / `Blob` / `Unknown` | 按字面/原始字节精确相等 | 微秒时间戳、UTF-8 多行 JSON、二进制与未知 OID 逐字节保真 |

#### 3.2.3 短事务执行与三值冲突/异常分支

1. **开启短事务与短锁等待保护**：
   - MySQL `Apply` 会话设置局部 `SET SESSION innodb_lock_wait_timeout = 10`；PostgreSQL `Apply` 会话设置 `SET LOCAL lock_timeout = '10s'`，防止被长事务无限阻塞主控体验（锁超时归类为 `Conflict` 并提示「目标记录正被其他会话锁定，请稍后重试」，自动回滚整批）。
2. **逐行按主键升序锁定与复核**：
   - 对每一条修改行与删除行，仅拉取 `loaded_original_cells` 中非 `Unloaded` 的列名列表执行 `SELECT <cols> FROM <qualified> WHERE <pk> FOR UPDATE`（注：使用 `preview_threshold_bytes = usize::MAX`，确保若原值本为短文本但被他会话改为超长文本时仍能完整读回并准确判为冲突）；
   - 若回读为 `None` → 收集 `ConflictRecord { kind: ConflictKind::RowAlreadyDeleted, ... }`；
   - 若任一列 `!typed_values_match_for_conflict(orig, curr)` → 收集 `ConflictRecord { kind: ConflictKind::ValueChanged, column, original_value, current_value, intended_value }`；
   - 扫描完所有待改/待删行（以便一次性向用户展示整批全部冲突，无需修完一行再撞下一行）：**只要冲突列表非空，立即执行 `ROLLBACK`**，更新 `change_plans(plan_status = 'conflicted')`、`task_jobs(status = 'failed')` 与回执，返回完整 `ConflictRecord` 列表，**本地 `EditDraft` 保持原样不丢弃**。
3. **无冲突后落写与提交**：
   - 仅对修改行的 `changed_cells` 执行 `UPDATE`（未改动列绝不出现在 `SET` 子句中）；对删除行执行 `DELETE`；对新增行执行 `INSERT`（均参数化绑定 `TypedValue`，PG 对 `uuid`/`jsonb`/`numeric`/`timestamptz` 等显式附加类型参数或 `::type` 转换避免类型推导歧义）；
   - 发送 `COMMIT`：
     - **分支 1 · 明确提交成功**：立即更新 SQLite `change_plans(applied)`、`task_jobs(succeeded)` 与 `execution_receipts(phase='commit', known_effect='committed')`；随后用独立只读 `Browse` 会话回读刷新当前页——若回读失败，返回 `ApplyOutcome::CommittedReadbackFailed { task_id, receipt_id, readback_error }`（`safe_to_retry = false`），UI 锁定只能点击「重试刷新」，绝不允许重新提交原计划！
     - **分支 2 · 发送 `COMMIT` 期间或应答前断线**：驱动精确返回 `EngineError(UnknownCommit, ExecutionPhase::Commit, KnownEffect::Unknown, safe_to_retry = false)` → 引擎立即持久化 `task_jobs(pending_verification)`、`execution_receipts` 与 `Object` 级 `VerificationItem`（详见 §3.3）。

---

### 3.3 子方案 C：统一 `VerificationItem` 写前落盘、只读核验与分级门控（落地 `ADR-0002`，`M3-03`）

#### 3.3.1 Write-Before-Act 写前落盘与未知提交时序

```mermaid
sequenceDiagram
    participant UI as macOS UI
    participant RT as tableray-runtime (Grid/Task)
    participant DBLocal as SQLite LocalStore
    participant Apply as Apply Session (DB)
    participant Probe as Browse Session (只读)

    UI->>RT: apply_row_changes(plan_id, approval_token)
    RT->>DBLocal: 1. 校验 config_revision / 门控(Object & Database) / Protected 核对
    RT->>DBLocal: 2. 写前落盘 task_jobs(running) + change_plans(applying) + expected_summary
    RT->>Apply: 3. BEGIN → FOR UPDATE 整行复核 → UPDATE/DELETE/INSERT
    RT->>Apply: 4. 发送 COMMIT
    alt 收到服务端明确 OK
        Apply-->>RT: COMMIT OK
        RT->>DBLocal: 5a. 落盘 task_jobs(succeeded) + execution_receipts
        RT-->>UI: Committed (或 CommittedReadbackFailed)
    else 发送中或应答前断线 (TCP RST / EOF / Timeout)
        Apply--xRT: UnknownCommit (phase=Commit, known_effect=Unknown)
        RT->>DBLocal: 5b. 事务落盘 task_jobs(pending_verification) + verification_items(Object, open)
        RT-->>UI: PendingVerification (锁定本表写入 + 菜单栏切 Attention)
        UI->>RT: 用户点击“一键只读核验” probe_verification(verification_id)
        RT->>Probe: 按 expected_summary 主键只读回读目标行
        Probe-->>RT: 实时 TypedValue 行数据
        RT-->>UI: VerificationProbeResult (AllMatchedCommitted / StillAtOriginal / Mixed)
        UI->>RT: 用户确认核验结果 → confirm_verification_readback / clear_verification_manually
        RT->>DBLocal: 更新 status='verified_by_readback' | 'manually_cleared' → 解除门控
    end
```

#### 3.3.2 统一写前门控服务（`runtime::task::verification`）

所有结构化写入口（M3 的 `prepare_row_changes` / `apply_row_changes`，以及 M4 的 `apply_ddl_plan` / `start_import`）均强制经过统一门控函数 `check_write_gate`：

```rust
pub struct WriteApproval {
    pub expected_config_revision: u64,
    /// Protected 档位要求用户显式输入目标数据库名（或连接名）核对。
    pub protected_confirmation_text: Option<String>,
    /// Database 级待核实项存在时，必须携带用户本次显式勾选知情的 verification_id 列表。
    pub acknowledged_db_verifications: Vec<String>,
}
```

- **门控优先级（严格落实 `ADR-0002`）**：
  1. `SafetyProfile::ReadOnlyGuard` → 永久拒绝写入；
  2. `Object` 级未决 `VerificationItem` 命中同一 `(connection_id, database, schema, object_name)` → **硬阻断**（任何参数都无法绕过，必须先核验消警）；
  3. `Database` 级未决 `VerificationItem` 命中同一 `(connection_id, database)` → 若存在未被 `acknowledged_db_verifications` 全覆盖的 `verification_id`，返回 `EngineError(Conflict)` 并附待确认清单，UI 弹出「当前库存在未决手写 SQL 待核实项」二次知情确认；
  4. `SafetyProfile::Protected` → 校验 `protected_confirmation_text` 与目标 `database`（或连接名）精确一致，不匹配则拒绝。

#### 3.3.3 `expected_summary_json` 与一键只读核验算法（`probe_verification`）

- 当 `row_apply` 进入 `PendingVerification` 时，`expected_summary_json` 持久化结构化核验清单（`schema_v: 1`）：
  - `target: ObjectIdentity`
  - `expected_rows`: 每条修改行记录 `{ op: "update", row_identity, original_changed_cells, intended_changed_cells }`；每条删除行记录 `{ op: "delete", row_identity, original_sample_cells }`；每条新增行记录 `{ op: "insert", pk_if_explicit, inserted_cells }`。
- `probe_verification(verification_id)` 执行只读查询（通过 `Browse` 会话按主键 `SELECT` 回读，绝不持写锁）：
  - 逐行判定：
    - `MatchedIntended`：修改行当前值与拟写值全一致，或删除行已不存在，或显式主键新增行已存在且值一致；
    - `MatchedOriginal`：修改行仍等于原值，或删除行仍存在且等于原值，或显式主键新增行不存在；
    - `Diverged`：既不等于原值也不等于拟写值（期间被其他会话修改），或无显式主键的自增新增行（需人工对照业务条件确认）。
  - 汇总结论：
    - `AllMatchedCommitted` → 提示「只读回读显示目标数据已与拟提交结果一致（服务端上次提交已生效），请勿重复提交；确认后可消警解锁」；
    - `StillAtOriginal` → 提示「只读回读显示目标数据仍保持修改前原值（服务端上次提交未生效），确认消警后可重新核对并提交」；
    - `MixedOrNeedsManualCheck` → 逐行展示「原值 / 预期值 / 当前实时值」，引导人工确认后再消警。
  - 核验完成后由用户显式点击「确认消警」（`resolve_verification_by_readback`）更新 `status = 'verified_by_readback'`；若网络不可达或为无法定表的手写 SQL 库级待核实项，提供「记录原因后手动消警」（`clear_verification_manually`，原因非空校验）。
- **进程异常崩溃重启自保**：
  - `LocalStore::open` 启动时扫描 `task_jobs WHERE task_kind IN ('row_apply','ddl_apply','import') AND status = 'running'`：凡上次进程在写入执行中途崩溃遗留的 `running` 任务，自动置为 `pending_verification` 并补齐一条 `open` 态 `VerificationItem`（标注「上次运行期间应用异常退出，提交结果未知」），确保崩溃后零盲区且绝不自动重放。

---

### 3.4 子方案 D：硬前置卡 `D07` — 真实 TCP 协议帧故障注入代理与双库无界面验收（`M3-04`）

按 `dev-landing.md §12`、`docs/agents/verification.md` 与 `plan-m2.md §7.4`，这是 M3 **最核心的可靠性工程基石与 UI 准入硬闸门**：**严禁往生产驱动中塞入 `#[cfg(test)]` 模拟钩子**，全部断线测试必须经过真实 TCP 套接字断开（`TCP RST` / `SO_LINGER(0)`）驱动生产代码路径。

#### 3.4.1 内嵌本地 TCP 协议帧故障代理（`engine/crates/acceptance/src/tcp_fault_proxy.rs`）

- **工作原理**：
  - 在 `tableray-acceptance` 内启动本地异步 `TcpListener::bind("127.0.0.1:0")` 代理，将流量双向转发至本机 Docker `mysql:8.4.4`（`127.0.0.1:13306`）或 `postgres:17.2`（`127.0.0.1:15432`）；
  - 代理测试连接使用 `127.0.0.1` 的 `TlsPolicy::Disabled`（`blueprint.md §4.2` 明确允许本机回环明文），使代理能 100% 透明解析明文线协议帧，不改动任何生产驱动代码；同时补充 1 条 TLS 通道传输中途强制 `RST` 用例验证 `rustls` 断线映射一致；
  - 代理支持可编程的 `FaultRule` 触发器，并通过 `SO_LINGER(Some(Duration::ZERO))` 向客户端发送真实内核级 `TCP RST`（而非优雅 `FIN`），精准复现生产网络闪断与 NAT 丢包：
    1. **`DropBeforeForwardCommit`（发送 `COMMIT` 转发前阻断）**：
       - **MySQL 8.4**：匹配客户端到服务端报文头 `payload[0] == 0x03 (COM_QUERY)` 且 SQL 文本去除空白后不区分大小写等于 `COMMIT` → **不转发给 MySQL**，直接向客户端注入 `TCP RST` 并关闭后端连接（此时 DB 未提交，客户端已发 `COMMIT` 处于未知态）；
       - **PostgreSQL 17**：匹配客户端报文类型为 `'Q'`（Simple Query）或 `'P'`（Parse）且语句等于 `COMMIT`，或对应 `'S'`（Sync）紧随其后 → **在转发 `COMMIT` 给 PG 之前**注入 `TCP RST`（此时 DB 未提交，客户端处于未知态）。
    2. **`DropAfterCommitBeforeAck`（转发 `COMMIT` 给 DB 后、回包应答前阻断）**：
       - **MySQL 8.4**：放行客户端 `COM_QUERY COMMIT` 至 MySQL，等待服务端返回第一帧 `OK` 报文（`payload[0] == 0x00`）→ **拦截该 `OK` 包不回传客户端**，立即向客户端注入 `TCP RST`（此时 DB 100% 已提交，客户端未收到确认）；
       - **PostgreSQL 17**：放行 `COMMIT` 帧至 PG，等待服务端返回 `'C'`（`CommandComplete` 含 `COMMIT`）或 `'Z'`（`ReadyForQuery`）→ **拦截该确认包不回传客户端**，立即向客户端注入 `TCP RST`（此时 DB 100% 已提交，客户端未收到确认）。
    3. **`DropMidDmlBeforeCommit`（发送 `UPDATE` / 手写 SQL 中途阻断）**：拦截 DML 语句应答前注入 `TCP RST`，验证短事务未发 `COMMIT` 的回滚处理与手写 SQL `QueryRun` 落盘 `Database` 级 `VerificationItem`。

#### 3.4.2 `D07` 双库强制验收用例矩阵（MySQL 8.4.4 与 PostgreSQL 17.2 各跑全套）

新建 `fixtures/m3/mysql-init.sql` 与 `fixtures/m3/postgres-init.sql`（含双库主键订单表 `orders_m3`：含 `BIGINT UNSIGNED` / `BIGINT`、`DECIMAL(18,6)` / `NUMERIC(18,6)`、状态列 `status`、备注列 `remark`、生成列 `total_cents_gen`、超长 `> 8 KiB` JSON 列 `payload_json`、二进制列 `raw_bin` / `raw_bytea`、可空列、默认值列；外加无主键表、MySQL MyISAM 表、PG 分区父表、只读账号），在 `tableray-acceptance` 固化 `--suite d07` 并接入 `./scripts/test-dbs.sh --d07` 与 `--all`：

| 用例 ID | 场景 | 双库核心断言 |
|---|---|---|
| `D07-01` | 常规增删改完整短事务提交 | 新增（含 `DbDefault`/`Null`/`EmptyString`）、修改（仅 `SET` 改动列，保留高精度小数尾零与 `UInt64::MAX`）、删除行全部成功；`task_jobs` 与 `execution_receipts` 完整落盘；二次启动同一 `plan_id` 被拒绝 |
| `D07-02` | 跨字段并发冲突（`ADR-0001`） | 计划修改订单 A 的 `remark` 与订单 B 的 `remark`；提交前由独立会话把订单 A 的 `status` 改为 `cancelled` → 整批 `ROLLBACK`，**订单 B 零部分写入**，返回准确三值 `ConflictRecord(column="status", orig, curr="cancelled", intended)` |
| `D07-03` | 已删行并发冲突（`RowAlreadyDeleted`） | 提交前由独立会话 `DELETE` 订单 A → 整批 `ROLLBACK`，返回 `ConflictKind::RowAlreadyDeleted`，订单 B 未被写入 |
| `D07-04` | 未修改 `Unloaded` 超长列保护 | 订单含 `> 8 KiB` JSON（处于 `Unloaded` 态），仅修改 `remark` 提交 → 成功且数据库内 `payload_json` 字节级零篡改；尝试把 `Unloaded` 直接作为目标值提交在 `prepare` 阶段被硬拒绝 |
| `D07-05` | `COMMIT` 转发前 `TCP RST` + 只读核验 | 代理在转发 `COMMIT` 前注入 `RST` → 引擎返回 `UnknownCommit`、落盘 `Object` 级 `VerificationItem`；此时再次发起同表写入被硬阻断；执行 `probe_verification` 返回 `StillAtOriginal`（未生效）；核验消警后同表恢复可写 |
| `D07-06` | `COMMIT` 应答前 `TCP RST` + 只读核验 + 重启不重放 | 代理放行 `COMMIT` 并在拦回包前注入 `RST` → 引擎落盘 `Object` 级 `VerificationItem`；重建全新 `CoreEngineFacade`（模拟应用重启）确认未决待核实项仍存在、同表写入仍被硬阻断且零自动重放；执行 `probe_verification` 返回 `AllMatchedCommitted`（服务端已生效），确认消警后解锁 |
| `D07-07` | 手写 SQL 断线 → 库级门控 | 经代理在手写 `UPDATE` 应答前注入 `RST` → 落盘 `Database` 级 `VerificationItem`；同库新发起图形编辑不带 `acknowledged_db_verifications` 被拦截，携带显式知情确认令牌后放行；手动消警后恢复正常 |
| `D07-08` | 不可编辑边界与护栏 | 无主键表、MySQL MyISAM 表、PG 分区父表、生成列、主键列修改、二进制列写入非空文本、`ReadOnlyGuard`、`Protected` 缺二次确认文本、`> 200 行` 单批均被 `prepare/apply` 精确拒绝 |

---

### 3.5 子方案 E：CSV / JSON 流式原子导出与统一任务中心引擎（`T06` 导出，`M3-05`）

#### 3.5.1 `ExportSpec` 领域契约（`tableray-domain/src/export.rs`）

```rust
pub enum ExportFormat {
    Csv {
        mode: CsvExportMode,
        null_sentinel: CsvNullSentinel, // Default: EmptyUnquoted (NULL→空未加引号, ""→"") | Custom(String) 如 "\\N"
        include_header: bool,
        delimiter: u8,                  // 默认 b','
    },
    Json {
        style: JsonExportStyle,         // JsonArray | Ndjson
        preserve_big_numbers_as_string: bool, // 默认 true：超 IEEE-754 安全整数与 Decimal 以字符串保真
    },
}

pub enum CsvExportMode {
    /// 默认：RFC 4180 原始数据交换模式（保证导出再导入严格往返一致）。
    Rfc4180Lossless,
    /// 可选：电子表格安全转义模式（对以 = + - @ \t \r 开头的文本单元格加前缀单引号，标注不可无损往返）。
    SpreadsheetSafe,
}

pub enum ExportScope {
    /// 当前选中行列（含 Unloaded 单元格时先按 RowIdentity 拉全值，绝不导出省略预览）。
    Selection {
        columns: Vec<ColumnMeta>,
        rows: Vec<TypedRow>,
        unloaded_resolutions: Vec<UnloadedCellLocator>,
    },
    /// 当前结果缓冲区已读行（若结果已截断，UI 明确标注“仅导出已读 N 行”，绝不伪装全量）。
    LoadedBuffer {
        columns: Vec<ColumnMeta>,
        rows: Vec<TypedRow>,
        is_truncated: bool,
    },
    /// 用户显式发起的全量流式读取（表浏览基于 BrowseSpec 去分页；手写 SQL 必须经用户复核原 SQL 显式确认）。
    FullTableBrowse {
        connection_id: ConnectionId,
        config_revision: u64,
        browse_spec: BrowseSpec,
    },
    FullConfirmedQuery {
        connection_id: ConnectionId,
        config_revision: u64,
        database: String,
        schema: Option<String>,
        confirmed_sql: String,
    },
}
```

#### 3.5.2 编码边界与防注入精确规则

1. **CSV `Rfc4180Lossless`（默认）**：
   - `Null` → 按 `CsvNullSentinel` 输出（默认未加引号空字段；若配置 `\N` 则输出 `\N`）；
   - `EmptyString` → 恒输出 `""`（与未加引号 `Null` 100% 往返可分）；
   - `Int64` / `UInt64` / `Decimal { raw }` / `Temporal { raw }` → 原样十进制/字面量输出，保留精度与尾零；
   - `Blob` / `Unknown` → `0x<lowercase_hex>`；
   - 行分隔符统一 `\r\n`（RFC 4180 标准）。
2. **CSV `SpreadsheetSafe`（电子表格安全转义）**：
   - 仅作用于 `TypedValue::Text`（及展开后的超长文本）：若去除前导 ASCII 空格后首字符属于 `['=', '+', '-', '@', '\t', '\r']`，则在原始值最前添加 `'` 再按 RFC 4180 引号转义，防止 Excel/Numbers 打开时执行 DDE/公式注入；
   - **纯数值类型保留数值语义**：`TypedValue::Int64(-123)` 与 `TypedValue::Decimal { raw: "-99.50" }` 本身是经过数据库类型校验的合法负数，不加单引号污染数值列，仅对文本型列执行公式防注入转义，避免财务导出负数全变成文本！
3. **JSON（`JsonArray` / `Ndjson`）**：
   - 流式直写 `BufWriter`，不把全量 `Vec<serde_json::Value>` 物化在内存中；
   - `Null` → `null`，`EmptyString` → `""`，`Text` → JSON 字符串；
   - `Int64(v)` 当 `|v| > 9_007_199_254_740_991`、`UInt64(v)` 当 `v > 9_007_199_254_740_991` 以及 `Decimal { raw }` 在 `preserve_big_numbers_as_string = true`（默认）下编码为 JSON 字符串，杜绝下游 JS/JSON 解析器静默丢精度；
   - 重复列名按列序号自动去重或附加后缀策略明确定义（默认重复列追加 `_<ordinal>` 并在导出摘要中提示，避免 JSON 对象键静默覆盖）。

#### 3.5.3 流式原子落盘、取消清理与统一任务中心（`runtime::task`）

- **流式原子落盘与负例保证**：
  - 在目标文件同目录创建 `.tableray-export-<ulid>.tmp`（`0600` 权限），`BufWriter(64 KiB)` 逐批编码写入，背压严格保持 `max_inflight_batches = 2`（`512 行 / 1 MiB`），导出全量流式读取时 `preview_threshold_bytes = usize::MAX`、`max_total_rows = None`；
  - 写完所有批次后调用 `writer.flush()` + `file.sync_all()`，再执行 POSIX 原子 `fs::rename(&tmp_path, target_path)`；
  - 中途取消（任务中心点击取消或 `⌘.`）→ 通知 `cancel_run` 停止数据库流式查询 → 清理并 `remove_file(&tmp_path)` → 落盘 `task_jobs(cancelled)`；
  - 磁盘满或 I/O 失败（单测通过注入有限容量 `Write` 包装器模拟 `ENOSPC` + 集成测试验证已有目标文件内容 SHA-256 不变）→ 立即取消查询、删除 `.tmp`、保留既有目标文件零损毁、落盘 `task_jobs(failed)` 与 `execution_receipts`。
- **统一任务管理器（`runtime::task::TaskManager`）**：
  - 管理全应用所有活跃与历史 `TaskJob`（`RowApply`、`Export`，预留 `DdlApply`/`Import`/`ScriptRun`）；
  - 通过拉取式增量接口 `list_tasks` / `next_task_events(last_seq)` 向 UI 推送可合并进度（`rows_processed`、`bytes_written`、`elapsed_ms`、`status`），零回调循环引用；
  - 统一暴露 `active_attention_summary()` 返回 `(open_verification_count, failed_attention_count, running_task_count)`，直接驱动 macOS 菜单栏三态优先级 `Attention > Busy > Idle`。

---

### 3.6 子方案 F：UniFFI `tableray_ffi_v1` 增量契约与 macOS 编辑/冲突/导出/任务中心 UI（`M3-06` ～ `M3-09`）

#### 3.6.1 `tableray-ffi` 新增接口清单（保持 `tableray_ffi_v1` 兼容）

在 `engine/crates/ffi/src/` 新增 `m3_types.rs` 与对应导出方法，Swift 侧仅在 `Services/EngineClientM3*.swift` 引入 `TableRayBridge`（严格守住 `check-boundaries.sh` 红线）：

| 领域 | 新增 UniFFI 方法 | 输入 / 输出摘要与约束 |
|---|---|---|
| **可编辑性探测** | `describe_table_edit_capability(session_id, target)` | 返回 `FfiTableEditCapability`（含 `schema_digest`、表级只读原因、逐列 `ColumnEditMode`） |
| **行变更计划** | `prepare_row_changes(session_id, submission)` | 零写锁校验并返回不可变 `FfiRowChangePlan`（`plan_id`、排序后步骤、脱敏 SQL 预览、门控提示） |
| **受控提交** | `apply_row_changes(plan_id, approval, ephemeral_credential)` | 启动独立 `Apply` 短事务；返回 `FfiRowApplyOutcome`（`Committed` / `CommittedReadbackFailed` / `Conflict` / `PendingVerification` / `BlockedByGate`） |
| **待核实闭环** | `list_verifications(status_filter)` / `probe_verification(verification_id, ephemeral_credential)` / `resolve_verification_by_readback(verification_id, note)` / `clear_verification_manually(verification_id, reason)` | 驱动对象级硬阻断、库级顶部横幅、一键只读核验比对与消警解锁 |
| **流式导出** | `preview_export_sample(spec)` / `start_export(spec, target_path, ephemeral_credential)` | 预览 `NULL`/空串样本；流式原子导出返回 `task_id`（路径经 Swift `NSSavePanel` 授权后传入） |
| **统一任务中心** | `list_tasks(limit)` / `get_task_receipts(task_id)` / `cancel_task(task_id)` / `attention_summary()` | 驱动任务中心进度、回执详情、取消导出与菜单栏 `Attention > Busy > Idle` 三态 |

#### 3.6.2 `DataGrid/` 暂存编辑、越界粘贴预览与草稿关闭保护（`M3-07`）

- **内存草稿状态模型（`DataGrid/TableEditDraftStore.swift`）**：
  - 严格绑定单个表标签的 `ObjectIdentity`、`schema_digest` 与当前页基线行数据；切换标签或切换「数据 / 结构」子视图时完整保留，不触发任何数据库写入；
  - 维护操作栈支持单格/单行撤销与 `⌘Z` 逐步撤销（绝不撤销已提交数据库写入）；
  - 单元格三元视觉表达（严格对齐 `DESIGN.md §3.1`，零硬编码色值）：
    - 新增行：`+` 行号徽标 + 轻量系统绿前景/浅底提示；
    - 修改单元格：`•` 右上角小圆点角标 + 系统蓝轻底提示；
    - 待删行：`−` 行号徽标 + 删除线 + 系统红轻底提示；
    - 冲突单元格：`!` 角标 + 系统橙红高亮提示。
- **内联编辑与安全边界**：
  - 双击或按 `Return` 进入可编辑单元格编辑态；处于编辑态时 `Space` 仍输入空格、`Esc` 仅取消当前格编辑不丢弃其他暂存草稿、`Tab` / `⇧Tab` 顺畅横向跳转下一可编辑格；中文 IME 组合态回车绝不误触发提交；
  - 点击/双击 `Unloaded` 超长单元格触发编辑前，先异步调用 `fetch_cell_full_value` 拉取完整原始值（或直接在右侧行检查器大文本区编辑），**严禁把截断省略预览载入输入框**；
  - 右键单元格快捷动作：设 `NULL`（对可空列含 `NullOnlyWhenNullable` 二进制列可用）、设空字符串 `""`（字符串列）、设为 `DEFAULT`（仅新增行）、撤销此单元格修改、新增行、标记删除当前行；
  - 工具栏渐进展示（`DESIGN.md §4.2`）：无修改时零提交按钮；一旦产生本地暂存，动态浮现「已修改 N 行（M 字段），尚未写入」状态胶囊 + 「审查变更 (`⌘⇧P`)」主按钮 + 「全部撤销」次按钮；`⌘S` 严禁绑定提交（由 SwiftLint `no_cmd_s_for_db_commit` CI 阻断）。
- **批量粘贴越界预览（`DataGrid/PastePreviewSheet.swift`）**：
  - 在网格非编辑态按 `⌘V` 时，解析剪贴板 TSV 矩阵并映射到当前选中单元格起始的 `(row, col)` 范围；
  - 当粘贴范围超出当前可视行数/列数，或命中只读列/主键列/生成列/`NullOnlyWhenNullable` 列时，**拦截静默粘贴**，弹出映射预览 Sheet：明确列出「可写入格数」「被跳过的只读列」「超出边界未写入的行/列数」，用户显式确认后仅写入合法映射区间，绝不自动新增行或静默覆写越界单元格。
- **草稿关闭与刷新保护（`DESIGN.md §6.2`）**：
  - 关闭含未提交 `EditDraft` 的表标签、关闭窗口或退出应用时，接入 M2 已建立的 `CloseProtectionGuard`，强制弹出「放弃本地暂存并关闭 / 返回审查 / 取消」；
  - 存在未提交草稿时点击「翻页」或「刷新」，同样先弹出提示避免静默冲掉本地草稿。

#### 3.6.3 变更审查、三值并发冲突与待核实门控 UI（`M3-08`）

- **变更审查面板（`DataGrid/EditReviewSheet.swift`，`⌘⇧P`）**：
  - 顶部锁定目标身份横幅：`EnvironmentTag`（符号+文字+色）+ 连接名 + 库 + Schema（PG）+ 表名 + `SafetyProfile` 徽标；
  - 若存在同表 `Object` 级待核实项：顶部红色/橙色阻断卡「连接已断开，本表存在待核实提交（已锁定写入）」，禁用提交按钮并提供「立即核验」主入口；
  - 若存在同库 `Database` 级待核实项：展示未决 SQL 摘要与强制勾选框「我已知晓当前库存在未决手写 SQL，仍确认本次提交」；
  - 若为 `Protected` 档位：提供目标核对输入框「受保护环境：请输入目标库名 `<db>` 确认提交」，输入精确匹配前禁用提交按钮；
  - 中部按行展示变更明细（新增/修改字段前后值/删除行主键摘要），底部「参数化 SQL 预览」默认折叠可一键展开；
  - 主动作按钮带环境名（如「提交到测试库」），点击期间幂等防连点。
- **三值并发冲突面板（`DataGrid/ConflictResolutionSheet.swift`）**：
  - 按冲突行清晰并列展示：`列名 | 修改前原值 | 数据库当前值 | 你的拟写值`（已删行明确标示「记录 `<pk>` 已被其他会话删除」）；
  - **默认聚焦按钮为「返回修改」**（保留本地草稿），提供「放弃冲突行并刷新」次动作，**绝不提供预选的“强制覆盖”按钮**。
- **已提交但回读失败态**：
  - 弹窗/横幅明确显示「已提交，暂时无法刷新当前视图」，清除本地已提交草稿并**仅提供「重试刷新」按钮**，禁止再次提交原计划。

#### 3.6.4 导出面板、统一任务中心与菜单栏联动（`M3-09`）

在 `apps/macos/Packages/TableRayApp/Sources/TableRayApp/TransferTasks/` 新建四大视图模块：

1. **`ExportSheetView.swift`**：
   - 范围单选（自然语言清晰标注，如「当前选中 12 行」「当前已读 10,000 行（结果已截断，非全量）」「发起全量读取导出（展示目标表或确认原 SQL）」）；
   - 格式切换（CSV / JSON Array / NDJSON）；CSV 默认选中「RFC 4180 原始无损交换」，勾选「电子表格安全转义」时明确提示「将以 `'` 转义公式前缀，不可无损往返导入」；提供 `NULL` 哨兵选择（未加引号空字段 / `\N` / 自定义）并附实时 3 行预览对照表（显式展示 `NULL`、`""`、`=SUM(A1)`、`-42.50` 的编码结果）；
   - 点击「导出…」先调 `NSSavePanel` 获取系统文件授权路径，再提交引擎异步流式导出并自动在底部状态条/任务中心跟踪进度。
2. **`TaskCenterView.swift`**：
   - 从工具栏/主菜单/菜单栏「任务中心」唤出（独立 Sheet 或侧边抽屉），分「待核实（置顶高亮）」「进行中」「历史记录」三区；
   - 进行中导出任务显示实时已写行数、字节数、耗时与「取消」按钮；历史任务可展开查看 `ExecutionReceipt` 分步回执（阶段、影响摘要、错误分类、`server_code`/`sqlstate`、是否可安全重试与下一步建议）。
3. **`VerificationProbeSheet.swift`**：
   - 点击任意未决 `VerificationItem` 的「一键只读核验」后调用 `probe_verification`，以三列对比表展示「预期变更 vs 数据库实时回读」并给出明确判定结论（已生效 / 未生效 / 存在偏差），支持「确认已核实并解锁」；同步提供折叠的「无法连库？记录原因手动消警」兜底入口。
4. **`MenuBar/StatusBarController.swift` 实时联动**：
   - 订阅引擎 `attention_summary()`，严格维持三态优先级：`TableRayAttentionTemplate`（存在未决 `VerificationItem` 或需人工处理失败） > `TableRayBusyTemplate`（存在运行中导出/写入任务或查询） > `TableRayMenuTemplate`（常态）；
   - SwiftLint `no_sensitive_menubar_interpolation` 继续保障菜单栏文案零主机/库/表/SQL/凭据泄露。

---

## 4. 分步实施计划（开发卡拆解）

按 [AGENTS.md](../AGENTS.md)「每次聚焦单张开发卡」原则，将 M3（`D07` + `T02` + `T06 导出` + `R2`）拆分为 **11 张微任务卡**，总参考工时 `130～205 h`（严格落入 `dev-landing.md §13.1` 的 `125～220 h` 预算区间）：

| 卡号 | 映射需求 | 核心交付物 | 前置依赖 | 可执行环境 | 参考工时 | 验收证据 |
|---|---|---|---|---|---:|---|
| **M3-01** | `T02a` 可编辑性模型与 `V003` | `domain::edit`（`EditDraftSubmission`、`RowChangePlan`、`ConflictRecord`、`TableEditCapability`）；双驱动扩展表/列可编辑性探测（MySQL InnoDB/生成列/二进制；PG 普通表/生成列/identity/写权限）；`V003__m3_plan_and_receipt_indexes.sql`（含 `plan_id` 唯一防重索引）与 `runtime::storage` 计划/任务/回执读写 | M2 已验收 | Linux / macOS + Docker | 10～16 h | `./scripts/check.sh --engine-only` 全绿；单测覆盖 `V002→V003` 自动备份升级、`plan_id` DB 级防重、双库可编辑性探测与主键排序 |
| **M3-02** | `T02b` 双库短事务锁定复核引擎 | 扩展 `DriverSession` 独立 `Apply` 短事务原语；落地 `tableray-mysql` 与 `tableray-postgres` 的 `FOR UPDATE` 回读与参数化 `UPDATE`/`DELETE`/`INSERT`；落地 `runtime::grid`（`prepare_row_changes`、`typed_values_match_for_conflict`、`apply_row_changes`、`200 行` 上限、`CommittedReadbackFailed`） | M3-01 | Linux / macOS + Docker | 16～26 h | Rust 单测覆盖全类型 `TypedValue` 比对矩阵（含 `Null`/`EmptyString`/`Decimal`/`Unloaded` 跳过）；双库跑通正常增删改、跨字段冲突与 `RowAlreadyDeleted` |
| **M3-03** | `ADR-0002` 门控与只读核验引擎 | 落地 `runtime::task`（`TaskManager`、写前落盘、`VerificationGate` 对象级硬阻断 + 库级二次确认令牌、`probe_verification` 一键只读核验比对、`resolve_verification_by_readback` / `clear_verification_manually`、启动扫描崩溃遗留 `running` 任务自动转待核实） | M3-01 | Linux / macOS + Docker | 12～18 h | 单测与双库集成验证：`Object` 硬阻断、`Database` 需确认令牌、`Protected` 库名核对、重启恢复不重放、`AllMatchedCommitted`/`StillAtOriginal` 核验判定准确 |
| **M3-04** | **`D07` 硬闸门**（无界面故障注入） | 在 `tableray-acceptance` 实现本地真实 TCP 协议帧代理（`tcp_fault_proxy.rs`，支持 MySQL/PG `COMMIT` 转发前与应答前 `TCP RST`、零生产驱动钩子）；新增 `fixtures/m3/` 双库夹具；固化 `d07_t02_t06.rs` 8 大用例并接入 `./scripts/test-dbs.sh --d07` 与 `--all` 及 CI `engine-linux` | M3-02, M3-03 | Linux + Docker / macOS + Docker | 14～22 h | `./scripts/test-dbs.sh --d07` 在 MySQL 8.4.4 与 PG 17.2 双库 8/8 全绿；归档 `docs/acceptance/D07.md`；**本卡全绿后解锁 UI 写入合入** |
| **M3-05** | `T06a` CSV/JSON 流式原子导出引擎 | `domain::export` + `domain::task`；重构 `bench_export.rs` 为正式 `runtime::transfer::export`：三互斥范围（含 `Selection` 中 `Unloaded` 按 `RowIdentity` 拉全值）、CSV RFC 4180 无损 / 电子表格安全转义 / 自定义 `NULL` 哨兵、JSON Array & NDJSON、同目录 `0600` 临时文件 `fsync` + 原子 `rename`、取消与 `ENOSPC` 零损毁测试，接入 `TaskManager` | M3-03 | Linux / macOS + Docker | 12～20 h | 单测覆盖 CSV/JSON 全边界值、公式防注入（不污染负数数值）、`ENOSPC` 模拟与既有目标文件 SHA-256 不变；双库流式导出集成通过 |
| **M3-06** | UniFFI v1 增量契约与 Swift Client | `tableray-ffi/src/m3_types.rs` 暴露编辑计划、提交、核验、导出与任务中心接口；刷新 `TableRayBridge` 绑定；落地 `Services/EngineClientM3*.swift` 与 `EngineModelsM3.swift`（强类型映射、隔离 `TableRayBridge`） | M3-04, M3-05 | Apple Silicon macOS 15+ | 8～14 h | `./scripts/gen-bindings.sh --check` 零漂移、`./scripts/check-boundaries.sh` 全绿、`swift test` 覆盖新 DTO 与门控映射 |
| **M3-07** | `T02c` 网格暂存编辑与越界粘贴 UI | `DataGrid/TableEditDraftStore.swift`（仅内存、单格/`⌘Z` 撤销）、`NSTableView` 单元格三元标记（`+`/`•`/`−`/`!`）与内联编辑（IME/空格/`Tab`/`Esc` 守恒）、`Unloaded` 编辑前拉全值、右键置 `NULL`/`""`/`DEFAULT`、`PastePreviewSheet.swift` 越界映射预览、工具栏渐进审查条与表标签草稿关闭/翻页保护 | M3-06 | Apple Silicon macOS 15+ | 16～26 h | `swift test` 覆盖草稿状态机、撤销栈、越界粘贴裁剪与关闭保护；`swiftlint --strict` 0 违例（含 `no_cmd_s_for_db_commit`）；200 列网格滚动回归仍满足 `P95 ≤ 20 ms` |
| **M3-08** | `T02d` 审查、冲突与门控 UI | `DataGrid/EditReviewSheet.swift`（目标身份横幅、`Protected` 二次输入库名、库级待核实知情确认勾选、折叠参数化 SQL、对象级阻断跳转）、`ConflictResolutionSheet.swift`（三值对比 + `RowAlreadyDeleted` + 默认聚焦「返回修改」）、`CommittedReadbackFailed` 仅重读横幅 | M3-07 | Apple Silicon macOS 15+ + Docker | 12～18 h | `swift test` 覆盖审查/冲突/回读失败状态机；实机双库走通修改提交、跨字段冲突退回、已删行冲突、`Protected` 拦截与回读失败保护 |
| **M3-09** | `T06b` 导出面板、任务中心与待核实 UI | `TransferTasks/ExportSheetView.swift`（三互斥范围、截断诚实标注、CSV 双模式/`NULL` 哨兵实时预览、`NSSavePanel` 授权）、`TaskCenterView.swift`（待核实置顶 + 实时进度/取消 + 回执详情）、`VerificationProbeSheet.swift`（一键只读核验比对与手动消警）、窗口顶部库级/对象级待核实横幅、`StatusBarController` `Attention > Busy > Idle` 实时联动 | M3-06 | Apple Silicon macOS 15+ + Docker | 14～22 h | `swift test` 覆盖导出范围诚实性校验、任务中心状态与菜单栏零泄露；实机走通 CSV/JSON 导出取消清理、断线待核实弹窗与菜单栏三态切换 |
| **M3-10** | `T02/T06` 双库压测与端到端回归 | 跑通 MySQL 8.4.4 与 PG 17.2 `100 万行 × 256 B` 流式导出正式门禁（通过 `./scripts/bench-results.sh` 采样增量物理内存峰值 $\le 128\text{ MiB}$ 并校验总行数、首尾边界值与列序）；实机完整走通 `T02` + `T06` 双库验收场景（含断线重启不自动重放与磁盘满保护） | M3-08, M3-09 | Linux + Docker + Apple Silicon macOS 15+ | 8～12 h | `./scripts/check.sh`、`./scripts/test-dbs.sh --all`、`./scripts/bench-results.sh`、`./scripts/build-macos.sh --release` 与双轨 CI 全绿 |
| **M3-11** | `R2 · 编辑` 评审与三维验收归档 | 落实 `DESIGN.md §8.2 R2` 评审：固定三断点（`1440×900 / 1280×800 / 1024×700`）、浅/深/高对比度、VoiceOver 与中文 IME 实测 6 大界面状态留图；验证「本地暂存 / 已写入 / 能否安全重试」三项理解零误判；归档 `docs/acceptance/T02.md` 与 `docs/acceptance/T06-export.md` 并锁定 M4 交接 | M3-10 | Apple Silicon macOS 15+ | 8～13 h | 三维验收文档与 `R2` 截图归档完整；四项零缺陷红线全为 `0`；达到进入 M4（前置 `S5` OpenSSH 尖刺）准出标准 |

### 4.1 跨平台推进节奏建议

- **第一波（严格串行过 `D07` 硬闸门，优先在 Linux/macOS + Docker 跑满双库）**：
  - `M3-01` → 并行推进 `M3-02`（短事务复核）与 `M3-03`（任务/门控/只读核验） → 合流完成 **`M3-04`（`D07` 真实 TCP 故障注入代理与双库验收）**；
  - 只有在 `M3-04` 在 MySQL 8.4.4 与 PostgreSQL 17.2 上全部绿灯且归档 `docs/acceptance/D07.md` 后，才开放桌面端写入提交 UI 合入。
- **第二波（导出引擎与 UniFFI 合流）**：
  - `M3-05`（CSV/JSON 正式流式导出）紧接 `M3-03` 推进，可与 `M3-04` 部分重叠；完成后通过 `M3-06` 一次性收口 `tableray_ffi_v1` 增量绑定，避免 UI 开发期频繁重编 XCFramework。
- **第三波（macOS 原生两条 UI 线并行）**：
  - 编辑线（`M3-07` → `M3-08`）与导出/任务/待核实线（`M3-09`）共享 `M3-06` 契约，各自在独立目录（`DataGrid/` vs `TransferTasks/`）开发，零文件冲突；最终在 `M3-10` 与 `M3-11` 合流完成双库百万行压测与 `R2` 视觉/安全评审。
- **单卡交付铁律**：每张卡独立短分支推进，交付前必跑 `./scripts/check.sh`（涉及数据库加跑 `./scripts/test-dbs.sh`），并在本文件第 7 节原位更新实测命令、指标与阻断项；缺失实机或容器环境时如实标为「未验证」。

---

## 5. M3 准出门禁（进入 M4 的 Go / No-Go 清单）

进入 M4（0.6 开发主力，首个硬前置卡为进 M4 前必过尖刺 `S5` OpenSSH + `SSH_ASKPASS`）前，以下门禁必须全部实测通过：

1. **硬前置 `D07` 与零缺陷安全门禁**：
   - [ ] `tableray-acceptance` 内嵌本地真实 TCP 协议帧故障注入代理在 MySQL 8.4.4 与 PostgreSQL 17.2 双库均通过 `D07-01 ～ D07-08` 全部用例，生产驱动零 `#[cfg(test)]` 模拟钩子；
   - [ ] 四项阻断缺陷均为 `0`：**数据误写 = 0、精度损失 = 0、凭据/菜单栏敏感信息泄漏 = 0、未知提交自动重试 = 0**；
   - [ ] `V003` SQLite 迁移保留 `V001`/`V002` 不可变、`V002 → V003` 自动备份升级与高版本拒写单测全绿，`plan_id` 唯一防重索引实测生效。
2. **蓝图 §14 M3 三项端到端核心验收**：
   - [ ] **双库并发冲突与已删行（`T02`）**：MySQL 8.4.4 与 PostgreSQL 17.2 均通过两行订单并发提交冲突测试——他会话修改非编辑列或提前删除其一时，整批 `ROLLBACK` 零部分写入，三值对比准确；已删行报 `RowAlreadyDeleted`；冲突面板默认聚焦「返回修改」；
   - [ ] **断线未知提交、分级门控与重启恢复（`ADR-0002`）**：发送 `COMMIT` 前、中、应答前注入真实 `TCP RST` 后生成持久化 `VerificationItem`；结构化变更产生的 `Object` 级待核实项硬阻断同表写入，手写 SQL 断线产生的 `Database` 级待核实项在同库窗口顶部常驻横幅且新写入前须二次知情确认；「一键只读核验比对」准确区分已生效/未生效，手动消警留痕；应用重启后未决提醒仍保留且绝不自动重放；
   - [ ] **百万行流式导出与原子保护（`T06` 导出）**：MySQL 8.4.4 与 PostgreSQL 17.2 均通过 `1,000,000 行 × 256 B` 流式导出，增量物理内存峰值 **$\le 128\text{ MiB}$**，总行数、首尾边界值与字段顺序 100% 一致；中途取消或磁盘满时自动清理 `.tmp` 文件且既有同名目标文件零损毁；截断结果绝不伪装为全量；绝不暗中重跑手写 SQL。
3. **交互、性能与工程质量门禁（`R2` + CI）**：
   - [ ] 批量粘贴越界先弹映射预览（不自动增行、不静默覆写）；编辑 `Unloaded` 超长值前先拉全值；`⌘S` 严禁触发数据库提交；含未提交 `EditDraft` 的标签关闭或翻页触发显式保护；`CommittedReadbackFailed` 仅开放重试刷新；
   - [ ] 200 列宽表带暂存编辑标记下 60 Hz 连续滚动仍保持 `P95 ≤ 20 ms`；
   - [ ] 完成 `DESIGN.md §8.2 R2 · 编辑` 6 状态 × 3 断点 × 明暗/高对比度/VoiceOver/IME 评审与三项安全理解零误判验证，归档 `docs/acceptance/D07.md`、`T02.md`、`T06-export.md`；
   - [ ] `./scripts/check.sh`、`./scripts/test-dbs.sh --all`、`./scripts/bench-results.sh`、`./scripts/build-macos.sh --release` 与双轨 CI（`engine-linux` + `macos-app`）全绿。

---

## 6. M3 关键风险与缓解预案

| 风险 | 触发信号 | M3 内应对预案 |
|---|---|---|
| **TLS 加密流量阻碍 TCP 代理精准识别 `COMMIT` 协议帧** | 若强行在 TLS 密文上做代理，`tcp_fault_proxy` 无法定位 `COMMIT` 报文边界，退化为随机断线导致测试抖动 | 明确分层验证：protocol-frame 级 `COMMIT` 转发前/应答前注入通过本机 `127.0.0.1` `TlsPolicy::Disabled` 走透明明文帧精确触发（100% 确定性无抖动）；另配 1 条 TLS 通道传输中断线用例验证 `rustls` 连接异常同样归类为 `UnknownCommit`，兼顾确定性与 TLS 覆盖 |
| **`TypedValue` 跨驱动类型表示差异引发并发复核误报冲突** | 例如 MySQL `DECIMAL(10,2)` 读回 `"10.50"` 而用户输入 `"10.5"`，或 PG `TIMESTAMPTZ` 时区偏移格式 `+00` vs `+00:00` 导致原值/回读值误判不等 | 1) 复核仅比对「同驱动上一次读回的 `original_value`」与「本次 `FOR UPDATE` 读回的 `current_value`」（两者经由同一解码器产出，格式天然同源）；2) `compare.rs` 对 `Decimal` 做纯字符串十进制规范化比对（绝不转 `f64`），并在双库集成测试中覆盖 `DECIMAL`/`NUMERIC`/`DATETIME(6)`/`TIMESTAMPTZ(6)`/`JSONB`/`BYTEA` 零误报 |
| **批量多行 `FOR UPDATE` 遇到并发交叉更新引发死锁或长锁等待** | 并发会话以相反主键顺序锁定多行导致 MySQL `1213` / PG `40P01` 死锁，或锁等待拖垮响应 | 1) `prepare_row_changes` 强制按主键升序确定性排序，消除 TableRay 自身并发批次间交叉死锁；2) `Apply` 会话设置短锁超时（MySQL `innodb_lock_wait_timeout = 10` / PG `SET LOCAL lock_timeout = '10s'`），死锁或锁超时一律干净回滚整批、归类为 `Conflict` 并保留本地草稿 |
| **宽表编辑三元角标导致 `NSTableView` 200 列滚动退化** | `M3-07` 给每个单元格加 SwiftUI 子视图或重绘角标后，滚动 `P95` 突破 `20 ms` | 全部单元格角标与底色直接复用 AppKit `TableRayGridCellView` 的轻量 `CALayer`/静态 `NSImageView`（零 SwiftUI 嵌套），延续 `ADR-0009` 可视列裁剪；草稿查找表采用 `O(1)` 哈希索引 `CellDraftKey(rowKey, colOrdinal)`，并在 `M3-07` 复跑 `S4` 基准确认 `P95 ≤ 20 ms` |
| **CSV 电子表格公式防注入误伤合法负数数值** | 对所有 `-` 开头字段一刀切加单引号会导致 `-42.50` 金额列在 Excel 中变成文本无法求和 | 严格基于 `TypedValue` 类型分流：仅对文本类单元格（`TypedValue::Text` 与展开的文本型 `Unloaded`）执行 `= + - @ \t \r` 公式前缀转义；`Int64` / `UInt64` / `Decimal` 保持原始数值编码，兼顾安全与可用 |
| **提交发送 `COMMIT` 前异常崩溃留下 `running` 态孤儿任务** | 进程在 `task_jobs(running)` 落盘后、终态落盘前被 `SIGKILL` 终止，重启后状态卡在“进行中” | `LocalStore::open` 启动恢复扫描所有遗留 `status = 'running'` 的写任务，统一转为 `pending_verification` 并自动生成 `open` 态 `VerificationItem`，彻底消除崩溃盲区且保证重启绝不自动重放 |
| **磁盘满（`ENOSPC`）原子性测试在 CI Runner 上难以真填满磁盘** | 若依赖真实填满宿主机磁盘，CI 既危险又不可复现 | 采用双层验证：Rust 单元测试向导出编解码流注入受限字节配额 `FailingDiskWriter` 在第 `N` 字节返回 `io::ErrorKind::StorageFull` / `ENOSPC`，断言临时 `.tmp` 文件已删除且预先存在的目标文件字节内容 SHA-256 完全不变；再在双库集成测试中验证中途取消导出后目标文件零损毁 |

---

## 7. M3 执行追踪台账（每轮交付后原位更新）

> 落实 [AGENTS.md](../AGENTS.md) 要求：每完成一张开发卡，在此原位更新状态、实测命令、指标与阻断项。

### 7.1 开发卡状态表

| 卡号 | 映射需求 | 任务名称 | 状态 | 完成日期 | 关键产出 / 验收文档 | 实测命令与结果摘要 | 阻断项 / 备注 |
|---|---|---|---|---|---|---|---|
| `M3-01` | `T02a` | 可编辑性探测、领域模型与 `V003` 防重存储 | `已完成` | 2026-12-27 | `domain/{edit,task,export}.rs`、`V003__m3_plan_and_receipt_indexes.sql`、`runtime/src/storage/m3.rs`、双驱动可编辑性探测（`0a5df24`） | `cargo fmt`、`clippy -D warnings`、`check-boundaries.sh`、38/38 Rust 单测通过 | 无 |
| `M3-02` | `T02b` | 双库短事务整行锁定复核引擎（`ADR-0001`） | `已完成` | 2026-12-27 | `mysql/src/apply.rs`、`postgres/src/apply.rs`、`runtime/src/grid/{mod,compare,plan,apply}.rs`（`8d56b6f`） | 42/42 Rust 单测 + 真实双库 `D07-01..04/08` 全部通过 | 无 |
| `M3-03` | `ADR-0002` | 统一任务中心、写前分级门控与一键只读核验引擎 | `已完成` | 2026-12-27 | `runtime/src/task/{mod,manager,verification}.rs`、重启遗留 `running` 自动恢复（`8d56b6f`） | 42/42 Rust 单测 + 真实双库 `D07-05..07` 全部通过 | 无 |
| `M3-04` | **`D07` 硬闸门** | 本地真实 TCP 协议帧故障代理与双库无界面验收 | `已完成` | 2026-12-27 | `tcp_fault_proxy.rs`、`fixtures/m3/`、`d07_t02_t06.rs`、[docs/acceptance/D07.md](acceptance/D07.md)（`787f402`） | `TABLERAY_TEST_PG_PORT=15433 ./scripts/test-dbs.sh --d07` 在 MySQL 8.4.4 与 PG 17.2 8/8 全绿 | **硬闸门已通过，解锁 UI 合入** |
| `M3-05` | `T06a` | CSV/JSON 正式流式原子导出引擎 | `已完成` | 2026-12-27 | `runtime/src/transfer/export.rs`、`CoreEngineFacade` 预览/导出/任务集成（`4cc3cd4`） | 47/47 Rust 单测全绿（含公式防注入不误伤负数、大整数保真、`ENOSPC` 目标文件 SHA-256 不变） | 100 万行正式压测归入 `M3-10` 人工实测 |
| `M3-06` | FFI 边界 | `tableray_ffi_v1` M3 增量契约与 Swift `EngineClientM3` | `已完成` | 2026-12-27 | `ffi/src/m3_types.rs`、`TableRayBridge`、`Services/Engine{ModelsM3,ClientM3,ClientM3Mapping}.swift`（`954307d`） | `./scripts/gen-bindings.sh --check` 零漂移、`check-boundaries.sh` 全绿、`swiftlint --strict` 0 违例 | 无 |
| `M3-07` | `T02c` | `DataGrid` 本地暂存编辑、三元标记、越界粘贴与草稿关闭保护 | `已完成` | 2026-12-27 | `TableEditDraftStore`、`TablePasteAnalyzer`、`PastePreviewSheet`、`CellEditSheet`、`TableDraftOverlayViews`、`TableBottomFooterView` `+ 新增行`（`dfaff60`, `7cd5f81`） | `swift test` 41/41 通过、`S4` 200 列滚动 `P95=2.35ms <= 20ms`、`swiftlint --strict` 0/93 违例 | 实机桌面交互待人工验收 |
| `M3-08` | `T02d` | 变更审查、`Protected` 二次核对与三值并发冲突面板 | `已完成` | 2026-12-27 | `EditReviewSheet`、`ConflictResolutionSheet`、`TableCommittedReadbackFailedBanner`、`ConnectedWorkspaceController+Edit`（`dfaff60`, `7cd5f81`） | `M3EditAndExportTests` + `./scripts/check.sh` + `./scripts/build-macos.sh` 全绿 | 实机双库 GUI 流程待人工验收 |
| `M3-09` | `T06b` | 导出面板、统一任务中心、待核实核验弹窗与菜单栏联动 | `已完成` | 2026-12-27 | `TransferTasks/{ExportSheetView,TaskCenterView,VerificationProbeSheet}.swift`、`ConnectedWorkspaceController+Tasks`、`StatusBarController` 联动（`7cd5f81`） | `M3EditAndExportTests` + `./scripts/check.sh` + `./scripts/build-macos.sh` 全绿 | 实机导出取消与菜单栏联动待人工验收 |
| `M3-10` | `T02/T06` | 双库端到端回归与 100 万行流式导出正式内存压测 | `部分完成（待 Release 与百万行压测）` | 2026-12-27 | `./scripts/check.sh`、`./scripts/test-dbs.sh --all`、`./scripts/build-macos.sh`（Debug）全绿 | 双库 `--all`（`S3a/S3b/D02/D04/M2/D07`）全部通过；Debug `.app` 构建与签名通过 | `./scripts/bench-results.sh` 百万行导出实测与 `--release` 构建待人工验收期补跑 |
| `M3-11` | `R2` 评审 | `R2 · 编辑` 视觉/安全理解评审与人工验收手册 | `待人工桌面验收` | — | 已产出可执行人工验收手册 [docs/acceptance/M3-manual-acceptance.md](acceptance/M3-manual-acceptance.md) | 自动化门禁全绿；实体桌面 6 状态 × 3 断点截图与安全理解三问待人工执行并签收 | 需人类在 macOS 桌面操作实测 |
| `T04-提前` | `T04`（提前实施） | 双引擎结构/索引设计器与表内三视图 + DDL 轻量气泡统一重构 | `自动化已验收（GUI 待人工复核）` | 2026-12-28 | [docs/schema-designer-design.md](schema-designer-design.md)、[docs/schema-views-unification-redesign.md](schema-views-unification-redesign.md)、Rust 双库内省与精确 DDL 计划（A6/A7）、AppKit `StructureGrid` / `IndexGrid`、`ReadOnlySqlCodeView`、`TableDdlPopoverView`、重构版 `TableDdlPreviewDrawer`、统一底栏与跨视图修复（A1–A10） | `./scripts/check.sh` 全绿（Rust 52/52 单测、UniFFI 零漂移、SwiftLint 0/137 违例、Swift 60/60 测试通过）、双库实机 `schema_live`（MySQL 8.4 + PG 17）通过 | 实机多断点（`1440×900` / `1280×800` / `1024×700`）明暗外观视觉复核待人工确认 |
| `T04-优化` | `T04`（结构页体验与表属性编辑） | 精简 7 列结构网格、`非空` 原生 Checkbox、三页统一交互、字段级/表级独立字符集与排序规则及表属性弹窗 | `自动化已验收（GUI 待人工复核）` | 2026-12-29 | [docs/structure-grid-and-table-properties-design.md](structure-grid-and-table-properties-design.md)、Rust `DraftAlterTable` 与 `auto_increment` 采集、`TableRayGridCellView` 居中 Checkbox + `↕` 热区、`SchemaCharsetCatalog`、`TablePropertiesEditSheet`、左侧树右键「设计表结构 / 编辑表属性…」、可编辑列属性检查器 | `./scripts/check.sh` 全绿（Rust 57/57 单测、UniFFI 零漂移、SwiftLint 0/144 违例、Swift 62/62 测试通过，`S4` `P95=2.26ms`）、双库实机 `schema_live`（MySQL 8.4 表注释+默认字符集 + PG 17 表注释）PASS | 实机桌面视觉与交互复核待人工确认 |
| `T04-原位执行` | `T04`（原位分层确认直执与 DDL 预览气泡） | 单表 DDL 全量原位分层风险直执、取消「在 SQL 标签打开」、`TableDdlPreviewPopoverView` 统一气泡、默认字面量类型感知引号与 MySQL 无锁 `ALTER COLUMN SET DEFAULT`、表改名身份同步与手写 DDL 后台刷新 | `自动化已验收（GUI 待人工复核）` | 2026-12-29 | [docs/schema-apply-and-ddl-preview-redesign.md](schema-apply-and-ddl-preview-redesign.md)、`DdlExecutionEligibility` 三态与 `WriteApproval.risk_confirmed` 硬校验、PG `CONCURRENTLY` 事务外执行、`post_apply_target` 改名回读、`TableDdlPreviewPopoverView`、`UniqueTabRegistry.renameTableTab`、`SqlDdlChangeDetector` 后台快照刷新 | `./scripts/check.sh` 全绿（Rust 59/59 单测、UniFFI 零漂移、SwiftLint 0/147 违例、Swift 64/64 测试通过，`S4` `P95=2.52ms`）、双库实机 `schema_live`（MySQL 8.4 `ALTER COLUMN SET DEFAULT '1'` + 高风险改列/改表名确认 + PG 17 `CONCURRENTLY` 非事务执行）0.25s PASS | 实机桌面 Popover 与原位执行闭环待人工复核 |

### 7.2 核心指标与验收实测汇总（执行期回填）

| 验收项 | 目标标准 | MySQL 8.4.4 实测 | PostgreSQL 17.2 实测 | macOS 实机实测 | 结论 |
|---|---|---|---|---|---|
| 跨字段并发冲突与整批回滚（`ADR-0001`） | 零部分写入；三值 `ConflictRecord` 准确；保留本地草稿 | `D07-02 PASS` | `D07-02 PASS` | Swift 单元通过；GUI 待人工核验 | `引擎双库通过 / GUI 待人工验收` |
| 已删行冲突（`RowAlreadyDeleted`） | 精准识别并回滚整批，不误报成功 | `D07-03 PASS` | `D07-03 PASS` | Swift 单元通过；GUI 待人工核验 | `引擎双库通过 / GUI 待人工验收` |
| `COMMIT` 转发前 / 应答前真实 `TCP RST` | 落盘 `Object` 级待核实项、硬阻断同表写入、只读核验准确、重启不重放 | `D07-05 & D07-06 PASS` | `D07-05 & D07-06 PASS` | GUI 待人工核验 | `引擎双库通过 / GUI 待人工验收` |
| 手写 SQL 断线库级门控（`ADR-0002`） | 顶部常驻横幅 + 新写前二次知情确认 + 手动消警解锁 | `D07-07 PASS` | `D07-07 PASS` | GUI 待人工核验 | `引擎双库通过 / GUI 待人工验收` |
| 已提交回读失败保护 | 仅开放重试刷新，严禁重提原 `plan_id`（DB 唯一索引兜底） | `D07-01` + `V003` 唯一索引 PASS | `D07-01` + `V003` 唯一索引 PASS | `TableCommittedReadbackFailedBanner` 已接入 | `自动化通过 / GUI 待人工验收` |
| 100 万行 × 256 B 流式导出内存与一致性 | 增量物理内存峰值 $\le 128\text{ MiB}$；行数/边界值/字段序 100% 一致 | 流式单测与 M1 基准通过；M3 正式 `bench-results.sh` 未补跑 | 流式单测与 M1 基准通过；M3 正式 `bench-results.sh` 未补跑 | 本地 CSV/JSON 原子导出单测通过 | `未验证（待补跑 bench-results.sh）` |
| 导出取消与磁盘满（`ENOSPC`）原子保护 | 自动删除 `.tmp`，既有目标文件 SHA-256 零损毁 | Rust `ENOSPC` 模拟单测 PASS | Rust `ENOSPC` 模拟单测 PASS | GUI 取消导出待人工核验 | `自动化通过 / GUI 待人工验收` |
| 200 列含草稿标记网格 60 Hz 滚动 | `P95 ≤ 20 ms`，无 `> 100 ms` 主线程停顿 | — | — | `S4` 实测 `P50=2.19ms, P95=2.35ms, Max=2.63ms` | `PASS` |
| 四项零缺陷红线（误写/精度/泄露/重放） | 四项均为 `0` | `0`（自动化实测） | `0`（自动化实测） | `0`（自动化 + SwiftLint 0 违例） | `自动化 0 缺陷 / 待人工终审` |

### 7.3 `R2 · 编辑` 视觉与安全理解评审记录（`M3-11` 填写）

| 评审项 | 检查范围（`1440×900` / `1280×800` / `1024×700`，浅/深/高对比度） | 实测结果 | 截图索引 / 备注 |
|---|---|---|---|
| 6 大编辑界面状态 | 正常态 / 暂存修改 / 审查面板 / 三值并发冲突 / 已删行冲突 / 提交待核实（对象级+库级） | `待人工桌面验收` | 按 [docs/acceptance/M3-manual-acceptance.md](acceptance/M3-manual-acceptance.md) §5 逐项核验 |
| 键盘与 IME 路径 | `Tab` / `Esc` 逐层退出 / `⌘Z` / `⌘⇧P` / `⌘S` 不提交 / 中文 IME 选词 / VoiceOver | `自动化部分通过 / 桌面待人工验收` | `S6` IME 单测与 `swiftlint` `no_cmd_s_for_db_commit` 已过；VoiceOver 待人工实测 |
| 安全理解三问 | 明确区分「仅在本地暂存」「已写入目标库」「下一步能否安全重试」（零误判） | `待人工桌面验收` | 见 [docs/acceptance/M3-manual-acceptance.md](acceptance/M3-manual-acceptance.md) §5.D3 |

### 7.4 M4 交接预留项（`M3-11` 复盘时锁定）

- **进 M4 前必过尖刺（`S5`）**：进入 M4（0.6 开发主力）的首卡必须先完成 `tableray-transport` 系统 `/usr/bin/ssh` 隧道生命周期管理、`SSH_ASKPASS` + `SSH_ASKPASS_REQUIRE=force` 托管口令传递、`StrictHostKeyChecking=yes` 主机密钥阻断与 50 次开关零孤儿进程验证，并落盘对应 ADR；
- **M3 复用资产直通 M4**：M3 落地的 `TaskManager`、`VerificationGate`、`execution_receipts`、`V003` 防重索引与 `ExportSheetView` / `TaskCenterView` 契约将直接承接 M4 的 `T04`（白名单单表 DDL 执行与快照漂移复检）、`T06`（CSV 全文件预检与分批遇错即停导入）以及 `ScriptRun` 逐条三段报告，无需重构基础状态机。
