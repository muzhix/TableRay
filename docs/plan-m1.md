# TableRay M1 阶段详细技术方案与实施计划（plan-m1.md）

> M1 · 原型验证（0.0）：覆盖 `blueprint.md §14 M1` 与开发卡 `D01–D06`，验证原生双环境查表与菜单栏交互、MySQL 8.4 与 PostgreSQL 17 真实只读流式查询与防竞态取消、无界面双库验收，以及宽表与百万行流式导出性能预算。

| 元信息 | 内容 |
|---|---|
| **阶段编号** | `M1`（原型验证 · `0.0`） |
| **文档版本** | `Plan M1 V1.0` |
| **编制日期** | `2026-12-26` |
| **权威层级** | `blueprint.md > DESIGN.md > dev-landing.md > plan-*.md > code` |
| **依据文档** | [blueprint.md](../blueprint.md)（V1.2） · [DESIGN.md](../DESIGN.md)（V1.1） · [dev-landing.md](../dev-landing.md)（V1.2） · [GLOSSARY.md](../GLOSSARY.md) · [AGENTS.md](../AGENTS.md) · [plan-m0.md](plan-m0.md) |
| **关联 ADR** | [ADR-0001](adr/0001-row-level-loaded-column-conflict-verification.md) · [ADR-0002](adr/0002-verification-items-and-object-write-gating.md) · [ADR-0003](adr/0003-uniffi-pull-event-stream-and-opaque-batch-payload.md) · [ADR-0004](adr/0004-thin-xcodeproj-with-local-swiftpm-app-package.md) · [ADR-0007](adr/0007-mysql-8-4-driver-and-tls-verification.md) · [ADR-0008](adr/0008-postgres-17-driver-and-extended-query.md)（及 M0 实机产出的 `ADR-0005` / `0006` / `0009`） |
| **参考工时** | `45～80 h`（双引擎基线，按单人 + AI 协作口径估算） |
| **阶段状态** | `已完成（M1-01～M1-08 全部落地，./scripts/check.sh、./scripts/test-dbs.sh --all、./scripts/bench-results.sh --all 与 Release 构建全绿；仅实体桌面 R1 人工截图待补录）` |

> 本文档受 [AGENTS.md](../AGENTS.md) 约束，既是 M1 的详细工程技术方案，也是本阶段的动态执行台账；每完成一张开发卡，须在第 7 节原位更新完成状态、实测证据、验收文档链接与阻断项。

---

## 1. M1 目标、前置基线与范围边界

### 1.1 阶段目标

M1（0.0 原型验证）聚焦在进入重业务逻辑（M2 只读自用 / M3 受控编辑）前，用端到端可交互原型与无界面双库压测回答三个决定性工程命题：

1. **原生交互体验命题（`D01` + `R1`）**：在多环境同名表（含 PostgreSQL 多模式命名空间）场景下，键盘优先路径 `⌘K → 选中测试环境 → 定位行 → Space 看完整超长 JSON → Esc 回原单元格`、中文输入法（IME）防误触、四种诚实异常态与最小化菜单栏三态入口是否达到 TablePlus 级流畅且零泄露。
2. **双引擎独立与防竞态正确性命题（`D02` + `D03` + `D04`）**：核心引擎脱离 AppKit/Keychain 能否通过同一套抽象 SPI 驱动 **MySQL 8.4.4** 与 **PostgreSQL 17.2**，实现有界流式背压读取（`512 行 / 1 MiB`、`max_inflight_batches = 2`）、超长值二次按需拉取与 **100 轮双标签并发取消零误杀**，并让合成数据源与真实双库数据源无缝复用同一套 macOS 网格界面。
3. **性能与内存预算命题（`D05` + `D06`）**：在 Apple Silicon 实机与双库容器上拿到冷启动、10 万行首屏、200 列 + `8 MiB` 长值与 100 万行流式导出增量内存（$\le 128\text{ MiB}$）的真实基线数据，形成 `D06` 复盘决策以锁定 M2 范围。

### 1.2 M0 基线交接盘点

| 维度 | 仓库当前已就绪基线 | M1 启动前核对项 |
|---|---|---|
| **Rust 核心引擎（7-Crate）** | `domain`、`transport`、`runtime`、`mysql`、`postgres`、`ffi`、`acceptance` 骨架已建；`check-boundaries.sh`、14 项单测、`S3a`（MySQL 8.4.4）与 `S3b`（PostgreSQL 17.2）5/5 矩阵全部通过 | 锁定 Rust `1.101.0` 已同步；在 M1 首个引擎卡中将 `domain` 升级为完整异步 SPI trait 并把 `runtime` 从合成流扩展为统一会话/查询执行运行时 |
| **UniFFI 桥接（`TableRayBridge`）** | `tableray_ffi_v1`、`scripts/gen-bindings.sh`（含 `--check` 零漂移校验）与 `S2` Rust 侧批次基准（首批 `P95 = 1.37 ms`）已就绪 | M1 新增会话/查询/取消/长值拉取导出方法后，每次变更须运行 `./scripts/gen-bindings.sh` 刷新只读生成物并保持 `--check` 零漂移 |
| **macOS 薄壳与 `S1/S2/S4` 实机成果** | 仓库当前主干已含 `Packages/TableRayBridge/` 与三渠道/SwiftLint 守卫配置；若 M0 实机验收（`TableRay.xcodeproj`、`TableRayShell/`、`Packages/TableRayApp/` 及 `ADR-0005` / `0006` / `0009`）位于本地分支，开始 `M1-01` 前须先合入主干并核对 `./scripts/check.sh` 与 `./scripts/build-macos.sh` 全绿 | 若 `ADR-0006` 决定采用紧凑二进制批次帧或 `ADR-0009` 启用虚拟列裁剪，`M1-01` 与 `M1-03` 直接沿用该决策实现，不推倒重来 |
| **双库容器与测试夹具** | `scripts/dev-dbs.sh`、`scripts/test-dbs.sh`、`fixtures/m0/`（`mysql:8.4.4` + `postgres:17.2` + 四档 TLS 证书夹具）已就绪 | M1 扩充 `fixtures/m1/`（双环境同名订单表、200 列宽表、百万行流式导出表生成脚本），保持 `fixtures/m0/` 回归零破坏 |

### 1.3 范围边界（严格防膨胀）

| M1 必交付（Do） | M1 明确不做（Don't，严格留待后续阶段） |
|---|---|
| 合成双环境（开发 / 测试）同名 `orders` 表查表原型（含 PG `public` / `audit` 模式命名空间展示）、`⌘K`、`NSTableView` 网格、`Space` 右侧行检查器（含字段搜索与超长 JSON 展开）、`Esc` 焦点恢复与 4 种可重现异常态 | 完整连接中心管理表单、Keychain 正式增删改流程、本地 SQLite `V001` 持久化表迁移、左侧对象树延迟加载（全部留待 M2） |
| 统一 `CommandRegistry`（菜单 / 工具栏 / 快捷键 / `⌘K` 单一真源）与最小化菜单栏唯一 `NSStatusItem`（三档偏好、三态 18 pt 模板、零敏感信息、双窗口恢复） | SQL 编辑器 TextKit 2 + Tree-sitter 语法高亮（`S6` 属进 M2 前尖刺）、SQL 词法切分与多语句脚本运行（留待 M2 / M4） |
| `tableray-domain` 无 `tokio` 异步 `DatabaseDriver` / `DriverSession` SPI、`tableray-runtime` 物理会话隔离（`Browse` / `Query` / `Control`）+ `SessionGeneration` + 有界背压流 + 防竞态取消状态机（MySQL `KILL QUERY` / PG `CancelToken` + `pg_cancel_backend`） | 图形单元格编辑暂存、并发锁定复核（`D07` / `ADR-0001`）、真实 TCP 故障注入代理与 `VerificationItem` 持久化门控（全部留待 M3） |
| 真实 MySQL 8.4.4 与 PostgreSQL 17.2 只读流式读取、`fetch_cell_full_value` 长值按需拉取，与合成源接入**同一套** SwiftUI/AppKit 网格界面 | 表结构设计器、DDL 执行、跨环境结构比较与迁移脚本导出（留待 M4 / M5） |
| `scripts/bench-results.sh` 性能采样脚本：百万行（$256\text{ B/行}$）双库流式 CSV 导出基准样例（原子临时文件 + 内存 $\le 128\text{ MiB}$）、200 列 + `8 MiB` 宽表采样、冷启动 10 轮采样 | 面向终端用户的正式导入/导出 UI 面板与任务中心（留待 M3 / M4）；SSH 隧道（`S5` 留进 M4 前）；发布签名公证（留待 M6） |
| `R1` 查表设计评审（宽窄窗明暗截图）与 `D06` 原型复盘决策文档 | 不为了演示另写第二套独立网格控件，不添加无后端实现的空白菜单项 |

---

## 2. M1 总体架构与推进主线

M1 采用「**前端交互原型（`D01`）与双引擎核心数据边界（`D02`）并行开工 → 跨 FFI 统一合流（`D03`）→ 并发取消压测（`D04`）与性能预算实验（`D05`）并行验证 → `R1` 评审与 `D06` 复盘定案**」的收敛拓扑：

```mermaid
flowchart LR
    subgraph TrackUI["macOS 原生交互轨道（Apple Silicon 实机）"]
        M101["M1-01 D01a 统一命令总线、双环境工作区、⌘K 与行检查器"]
        M103["M1-03 D01b 最小化菜单栏三态、4 种异常态与窄窗适配"]
    end

    subgraph TrackEngine["Rust 核心引擎与双库轨道（Linux / macOS + Docker）"]
        M102["M1-02 D02 双引擎 SPI、会话代次与真实只读数据边界"]
        M104["M1-04 D03a runtime 有界流式运行态与 UniFFI v1 扩展"]
        M106["M1-06 D04 防竞态取消状态机与双库 100 轮压测"]
    end

    subgraph Convergence["端到端合流、预算实验与复盘"]
        M105["M1-05 D03b Swift EngineClient 接入双源统一网格与长值拉取"]
        M107["M1-07 D05 百万行流式导出样例、宽表与冷启动基准脚本"]
        M108["M1-08 D06 R1 视觉交互评审、三维证据归档与 M2 决策"]
    end

    M101 --> M103
    M102 --> M104
    M104 --> M106
    M103 --> M105
    M104 --> M105
    M105 --> M107
    M106 --> M107
    M106 --> M108
    M107 --> M108
```

### 2.1 双数据源统一架构（消除原型返工）

M1 坚决禁止为合成演示（`D01`）和真实数据库（`D03`）写两套界面状态机。Swift 侧抽象统一 `GridSessionSource` 协议，由两个实现提供相同语义的事件流、分页批次、`Unloaded` 全值拉取与异常态注入：

```mermaid
flowchart TB
    Grid["DataGridView (NSTableView) + RowInspectorView"]
    WS["WorkspaceStore & CommandRegistry"]
    Proto["GridSessionSource 协议 (events / readBatch / fetchFullValue / cancel)"]
    Demo["SyntheticDemoSource (D01 离线合成双环境 · 显式标演示)"]
    Live["EngineClient (D03 唯一 import TableRayBridge · 真实双库 + 合成流)"]
    FFI["tableray-ffi (UniFFI 拉取式长轮询 + 批次传输)"]
    RT["tableray-runtime (SessionRegistry / RunRegistry / Backpressure / Cancel)"]
    MySQL["tableray-mysql (MySQL 8.4.4)"]
    PG["tableray-postgres (PostgreSQL 17.2)"]

    WS --> Grid
    Grid --> Proto
    Proto --> Demo
    Proto --> Live
    Live --> FFI
    FFI --> RT
    RT -.->|domain::spi BoxFuture| MySQL
    RT -.->|domain::spi BoxFuture| PG
```

---

## 3. 详细技术方案

### 3.1 子方案 A：零 `tokio` 异步驱动 SPI 与双库只读数据边界（`D02`）

#### 3.1.1 坚守 Crate DAG 的 `tableray-domain::spi` 设计

根据 [scripts/check-boundaries.sh](../scripts/check-boundaries.sh)，`tableray-domain` 严禁直接或传递依赖 `tokio`、`rustls`、`mysql_async` 或 `tokio-postgres`，而 `tableray-runtime` 严禁依赖 `tableray-mysql` 或 `tableray-postgres`。为在严格满足 DAG 的前提下让 `tableray-runtime` 统一编排双库异步流式读取与背压，在 `engine/crates/domain/src/spi.rs` 中仅基于标准库 `core::future::Future` + `std::pin::Pin` 定义对象安全的异步 SPI：

```rust
pub type BoxFuture<'a, T> = std::pin::Pin<Box<dyn core::future::Future<Output = T> + Send + 'a>>;

/// 单次建立物理会话的参数包（凭据在握手结束立即 zeroize）。
pub struct SessionConnectRequest {
    pub connection_id: ConnectionId,
    pub config_revision: u64,
    pub dialect: Dialect,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub credential: EphemeralCredential,
    pub database: Option<String>,
    pub schema: Option<String>,
    pub tls_policy: TlsPolicy,
    pub safety_profile: SafetyProfile,
    pub purpose: SessionPurpose,
    pub timezone_policy: Option<String>,
}

/// 由 tableray-runtime 用有界 tokio::sync::mpsc(cap = 2) 实现的背压批次接收器。
pub trait BatchSink: Send {
    fn send_batch<'a>(&'a mut self, batch: TypedBatch) -> BoxFuture<'a, Result<BatchFlow, EngineError>>;
}

pub enum BatchFlow {
    Continue,
    /// 达到 result_cache_cap_rows (10,000) 或被取消时通知驱动立即停止拉取并尝试排空。
    StopTruncated,
    StopCancelled,
}

/// 防竞态取消控制句柄（MySQL 绑定 (instance_id, pid, session_gen) + Control 会话配置；
/// PostgreSQL 绑定协议级 CancelToken + pg_cancel_backend 回退）。
pub trait DriverCancelHandle: Send + Sync {
    fn session_gen(&self) -> SessionGeneration;
    fn backend_id(&self) -> String;
    fn cancel_in_flight<'a>(&'a self) -> BoxFuture<'a, Result<CancelDispatchOutcome, EngineError>>;
}

/// 单个物理数据库连接抽象（严格串行独占，跨会话不共享）。
pub trait DriverSession: Send {
    fn session_gen(&self) -> SessionGeneration;
    fn purpose(&self) -> SessionPurpose;
    fn session_tz(&self) -> &str;
    fn transaction_state(&self) -> TransactionState;
    fn cancel_handle(&self) -> Arc<dyn DriverCancelHandle>;

    /// 流式执行单条只读查询并按 (max_rows <= 512, max_bytes <= 1 MiB) 分块推送至 BatchSink。
    fn execute_streaming<'a>(
        &'a mut self,
        sql: &'a str,
        limits: BatchLimits,
        sink: &'a mut dyn BatchSink,
    ) -> BoxFuture<'a, Result<StreamFinishSummary, EngineError>>;

    /// 按完整目标身份与主键行定位二次拉取被截断为 Unloaded 的超长原始值。
    fn fetch_cell_full_value<'a>(
        &'a mut self,
        target: &'a ObjectIdentity,
        pk_columns: &'a [(String, TypedValue)],
        target_column: &'a str,
    ) -> BoxFuture<'a, Result<TypedValue, EngineError>>;

    /// 校验底层协议流在取消或截断后是否已干净排空（不可复用则返回 false，由 runtime 销毁重建）。
    fn probe_reusable<'a>(&'a mut self) -> BoxFuture<'a, bool>;

    fn close(self: Box<Self>) -> BoxFuture<'static, Result<(), EngineError>>;
}

/// 编译期注册到 CoreEngineFacade 的数据库驱动工厂（仅 ffi 与 acceptance 组装注入）。
pub trait DatabaseDriver: Send + Sync {
    fn descriptor(&self) -> DriverDescriptor;
    fn connect<'a>(
        &'a self,
        req: SessionConnectRequest,
        session_gen: SessionGeneration,
    ) -> BoxFuture<'a, Result<Box<dyn DriverSession>, EngineError>>;
}
```

- **设计收益**：`tableray-domain` 零外部运行时依赖；`tableray-runtime` 仅依赖 `tableray-domain` 就能完整驱动 MySQL 8.4、PostgreSQL 17 以及单测中的 Mock 驱动；`check-boundaries.sh` 全绿。

#### 3.1.2 双引擎流式读取与按需长值拉取实现

1. **`tableray-mysql`（MySQL 8.4.4）**：
   - 在 `MySqlDriver` 实现 `DatabaseDriver`，沿用 M0 `ADR-0007` 锁定方案（`mysql_async 0.36.x` + `tableray-transport` 四档 `rustls` StartTLS 预检）；
   - `execute_streaming` 使用 `query_iter` + `query_result.stream::<Row>()` 逐行解码为 `TypedRow`，累计满足 `rows.len() == 512` 或 `approx_bytes >= 1 MiB` 立即经 `sink.send_batch(...)` 交付并等待背压，**绝不在驱动内把整个结果集 `collect` 进内存**；
   - 当 `sink` 返回 `BatchFlow::StopTruncated` 或 `StopCancelled` 时，停止读取新行并尝试在有界超时（如 `500 ms`）内 `drop_result()` 排空协议流；若超时或底层报错，标记 `protocol_dirty = true`，`probe_reusable()` 返回 `false` 通知上层销毁重建连接；
   - `fetch_cell_full_value` 构造严格反引号标识符限定（``SELECT `col` FROM `db`.`tbl` WHERE `pk1` = ? AND ... LIMIT 1``）并全参数化绑定 `pk_columns` 原始 `TypedValue`，**绕过 4 KiB 预览阈值直接解码返回完整 `TypedValue::Text` / `TypedValue::Blob`**（同时受 `max_large_cell_bytes` 保护，如默认 `16 MiB`）；
   - 取消句柄绑定目标 `(host, port, tls_policy, server_uuid_or_instance, connection_id, session_gen)`，触发时经独立 `Control` 会话核对 `@@server_uuid` 与目标会话存在后执行 `KILL QUERY <pid>`。
2. **`tableray-postgres`（PostgreSQL 17.2）**：
   - 在 `PostgresDriver` 实现 `DatabaseDriver`，沿用 M0 `ADR-0008` 锁定方案（`tokio-postgres 0.7.19` + `tokio-postgres-rustls 0.13.0` + Extended Query `prepare` + `query_raw`）；
   - `execute_streaming` 逐行消费 `RowStream`，按 `512 行 / 1 MiB` 组批并等待 `BatchSink` 背压，重复列名以 `ColumnMeta.ordinal` 唯一索引，空表返回完整 `columns` 与 0 行；
   - `fetch_cell_full_value` 构造严格双引号三层限定（`SELECT "col" FROM "schema"."tbl" WHERE "pk1" = $1 ... LIMIT 1`）全参数化查询，关闭预览截断返回完整 `TypedValue`（包含 `JSONB`、`TEXT`、`BYTEA` 与自定义 OID）；
   - 取消句柄优先使用协议级 `PostgresCancelHandle::cancel_query()`（天然绑定 `(backend_pid, secret_key)` 与同构 TLS 通道），若被策略要求回退则走独立 `Control` 会话 `pg_cancel_backend(pid)`。

#### 3.1.3 M1 合成与双库测试夹具（`fixtures/m1/`）

新建 `fixtures/m1/`（不修改 `fixtures/m0/`，保持 M0 回归独立稳定）：
- **双环境同名订单表**：在 MySQL 8.4.4 建立 `sales_dev.orders` 与 `sales_test.orders`（或双库各自模拟两环境库名 + `EnvironmentTag`）；在 PostgreSQL 17.2 建立 `sales` 库下的 `public.orders` 与 `audit.orders`（验证三层命名空间消歧），各表包含：`order_id`（`BIGINT UNSIGNED` / `BIGINT` 大整数边界）、`order_no`、`amount`（`DECIMAL(20,6)` / `NUMERIC(20,6)` 尾零）、`status`、`customer_note`（含 `NULL`、空串 `''`、中文与 Emoji）、`payload_json`（含 `> 4 KiB` 与 `8 MiB` 多行中文 JSON，触发 `Unloaded` 按需加载）、`created_at`（微秒精度）。
- **宽表与百万行基准表**：
  - `wide_200_cols`：200 列合成表（MySQL + PG），其中 3 列为长文本/JSON（含 `8 MiB` 样本行）；
  - `export_1m_rows`：按需通过数据库端集合生成语句（MySQL 递归 CTE / PG `generate_series(1, 1000000)`）在数秒内生成的 100 万行 × 约 `256 B/行` 基准表，包含周期性边界值（`NULL`、空串、含逗号/双引号/换行/中文/大整数/小数），测试结束按 `run_tag` 或重建清理。
- **只读与受限权限账号**：沿用并扩展 `tableray_ro`（具备 `sales` 查询权，但对 `restricted_secrets` 表显式无 `SELECT` 权限），用于端到端验证 `Permission` 与空表 `0 行` 精确区分。

---

### 3.2 子方案 B：`tableray-runtime` 会话调度、有界流式运行态与防竞态取消（`D03` + `D04`）

在 `engine/crates/runtime/src/` 中将 M0 的单文件原型演进为清晰的领域子模块（对齐 `dev-landing.md §5.2`）：

```text
engine/crates/runtime/src/
├── lib.rs                  # CoreEngineFacade 公开门面与 CoreEngineConfig
├── session/
│   ├── mod.rs              # SessionRegistry（按用途物理隔离 + SessionGeneration 递增）
│   ├── actor.rs            # 单会话独占 Tokio Actor（严格串行派发 + 取消冻结锁 + 坏连接销毁重建）
│   └── cancel.rs           # 防竞态取消协调器（核验代次、独立 Control 通道、协议排空校验）
├── query/
│   ├── mod.rs              # RunRegistry（统一管理合成流与真实双库 QueryRun）
│   ├── stream.rs           # 有界背压通道 (mpsc cap=2)、result_cache_cap_rows=10,000 截断策略
│   └── events.rs           # 拉取式长轮询 (tokio::sync::Notify 真正异步等待 + 进度事件合并 + 终态幂等重取)
├── transfer/
│   └── bench_export.rs     # M1 百万行流式 CSV 导出基准器（同目录 0600 临时文件 + fsync + 原子 rename）
└── synthetic_stream.rs     # 保留 M0 合成宽表发生器（供 S2 回归与无库基准复现）
```

#### 3.2.1 有界流式背压与事件合并机制

- **内存上界执行**：每条 `QueryRun` 持有一个容量为 `2`（`max_inflight_batches = 2`）的有界 `tokio::sync::mpsc::channel::<TypedBatch>(2)`，驱动侧实现 `BatchSink::send_batch` 向该通道 `send().await`，消费端（Swift `read_batch` 或导出流）拉取一批后才会唤醒驱动继续从数据库 socket 读取下一批。
- **浏览缓存封顶（`10,000 行`）**：当 `QueryRun` 为交互式表格浏览（`result_cache_cap_rows = 10_000`）时，累计送达达到 `10,000` 行且后端仍有剩余行时，引擎向驱动返回 `BatchFlow::StopTruncated`，发射 `RunEvent { state: RunState::Truncated, rows_read: 10_000, ... }`，并在后台排空协议流（排空失败则销毁该物理连接并递增 `session_gen`）。导出基准模式则不设行数上限，直接流式消费至末尾并保持在途 $\le 2$ 批。
- **真正阻塞的拉取式长轮询 `next_events(run_id, last_seq)`**：
  - 若已有 `seq > last_seq` 的新事件（包括合并后的最新 `Streaming(rows_read)` 进度事件或终态事件），立即返回；
  - 若尚未终态且无新事件，借助 `tokio::sync::Notify` 异步挂起（带心跳超时如 `5 s` 返回空数组以便检测客户端取消），事件到达立即唤醒；
  - 一旦进入终态（`Completed` / `Truncated` / `Failed` / `Cancelled` / `UnknownAfterDisconnect`），允许任意次按旧 `last_seq` 幂等重取，按 `last_seq >= terminal_seq` 返回空切片且永不阻塞；
  - 所有事件严格携带 `(session_gen, run_id, seq)` 三元组，上层丢弃任何不匹配当前激活 `session_gen` 或 `run_id` 的迟到事件。

#### 3.2.2 防竞态取消状态机（落地 `blueprint.md §5.3`）

```mermaid
stateDiagram-v2
    [*] --> Idle : 会话就绪 (gen = N)
    Idle --> Running : start_query (分配 run_id, 持串行锁)
    Running --> Streaming : 首批 TypedBatch 到达
    Running --> Completed : 零行/语句完成
    Streaming --> Completed : 全量读完
    Streaming --> Truncated : 达 10,000 行封顶并排空
    Running --> Failed : 服务端报错/权限不足
    Streaming --> Failed : 中途流报错

    Running --> CancelRequested : cancel_run(run_id) 冻结派发锁
    Streaming --> CancelRequested : cancel_run(run_id) 冻结派发锁
    CancelRequested --> Draining : Control/CancelToken 下发并收到服务端终态
    CancelRequested --> Rebuilding : 排空超时或协议异常 (丢弃旧连接)
    Draining --> Idle : probe_reusable == true (解冻派发锁, 保持 gen = N)
    Draining --> Rebuilding : probe_reusable == false
    Rebuilding --> Idle : 销毁旧连接并按需重建 (gen = N + 1)

    Completed --> Idle : 释放串行锁
    Truncated --> Idle : 释放串行锁
    Failed --> Idle : 释放串行锁
```

**关键防竞态硬约束**：
1. **请求与终态严格分离**：`cancel_run(run_id)` 仅立即发射 `RunState::CancelRequested`（UI 显示「正在请求停止…」），同时在 `SessionActor` 置位 `dispatch_frozen = true`，在原语句彻底终结并完成协议清理前，该会话拒绝接受任何新 `start_query`（返回明确状态或按会话队列严格等待排空完成）。
2. **自然结束竞态处理**：若在发出取消指令瞬间原查询已自然 `Completed`，`cancel_run` 不会向新查询误发取消，也不篡改已达成的 `Completed` 终态。
3. **代理环境与跨重连防护**：仅当取消句柄绑定的 `session_gen` 与当前物理会话完全一致、且能校验目标后端身份（MySQL 实例校验 / PG `CancelToken`）时才下发取消；无法验证目标身份的代理模式显式返回 `EngineError(Cancelled/Protocol)` 提示阻断控制取消，避免误杀无关查询。
4. **百轮压测指标（`D04`）**：在 `tableray-acceptance` 中对 MySQL 8.4.4 与 PostgreSQL 17.2 各自启动双独立 `Query` 会话（A 标签执行慢查询 `SLEEP(10)` / `pg_sleep(10)`，B 标签并行执行高频校验查询），对 A 标签连续执行 **100 轮**「发起 → 随机延迟 `5～50 ms` → `cancel_run` → 等终态清理 → 立即执行校验查询 `SELECT <round>`」，断言：
   - A 标签 100/100 轮准确终止或自然完成，后续校验查询 100/100 轮结果严格等于 `<round>`；
   - B 标签全程零误杀、零串流；
   - 关闭会话后检查服务端 `information_schema.PROCESSLIST` / `pg_stat_activity` 确认本轮会话连接数归零、无遗留控制任务。

---

### 3.3 子方案 C：`tableray-ffi` 扩展契约与 Swift `EngineClient` 适配（`D03`）

在 `engine/crates/ffi/src/lib.rs`（命名空间 `tableray_ffi_v1`）增量扩展以下接口（遵循 `ADR-0003` 拉取式长轮询 + 不可变值语义 Record/Enum，所有生成绑定仍由 `./scripts/gen-bindings.sh` 产出，严禁手改）：

| UniFFI 接口 | 参数摘要 | 返回值 | 关键约束 |
|---|---|---|---|
| `open_session` | `FfiSessionConnectRequest`（含 `FfiDialect`、`host`、`port`、`user`、`password`、`database`、`schema`、`FfiTlsPolicy`、`FfiSafetyProfile`、`FfiSessionPurpose`） | `Result<FfiSessionHandle, FfiError>`（含 `session_id`、`session_gen`、`session_tz`） | 凭据进入 Rust 即转为 `EphemeralCredential` 握手后 `zeroize`，不回传、不落日志 |
| `close_session` | `session_id: u64` | `Result<FfiCloseOutcome, FfiError>` | 终止在途取消/读流，关闭物理连接并释放全部结果缓冲 |
| `start_query` | `session_id: u64`, `sql: String`, `row_cap: Option<u64>` | `Result<FfiRunHandle, FfiError>`（含 `run_id`、`session_gen`） | 会话串行派发；取消冻结期间拒绝并发启动 |
| `cancel_run` | `run_id: u64` | `Result<FfiCancelReceipt, FfiError>` | 仅表示取消请求受理（`CancelRequested`），不伪报已终止 |
| `next_events` | `run_id: u64`, `last_seq: u64` | `Result<Vec<FfiRunEvent>, FfiError>` | 异步长轮询，进度可合并、终态可重取 |
| `read_batch` | `run_id: u64`, `cursor: u64`, `max_rows: u32`, `max_bytes: u64` | `Result<FfiTypedBatch, FfiError>` | 单批 `≤ 512 行` 或 `≤ 1 MiB`；按 M0 `S2` 结论保持结构化记录或内部切换紧凑二进制帧 |
| `fetch_cell_full_value` | `session_id: u64`, `target: FfiObjectIdentity`, `pk_values: Vec<FfiNamedTypedValue>`, `column_name: String` | `Result<FfiTypedValue, FfiError>` | 按需拉取 `Unloaded` 超长原始值，不修改网格预览状态 |
| `close_result` | `run_id: u64` | `bool` | 立即释放该次查询的在途缓冲与事件状态 |

- **Swift 侧封装铁律**：
  - `apps/macos/Packages/TableRayApp/Sources/TableRayApp/Services/EngineClient.swift` 是整个 `TableRayApp` 包中**唯一**允许 `import TableRayBridge` 的位置（由 `scripts/check-boundaries.sh` CI 阻断检查）；
  - `EngineClient` 将 `FfiTypedBatch` / `FfiRunEvent` / `FfiError` 转换为纯 Swift `Sendable` 领域模型（`GridBatch`、`QueryEvent`、`AppEngineError`），确保 `DataGrid` 与 `RowInspector` 完全不感知底层 FFI 形态；
  - Swift 侧为每个活跃 `run_id` 启动唯一结构化并发 `Task` 循环调用 `await nextEvents(runId:lastSeq:)`；视图关闭或用户发起新查询时 `task.cancel()`，立即退出轮询并调用 `closeResult` 防止内存/句柄滞留。

---

### 3.4 子方案 D：macOS 原生双环境查表原型与最小化菜单栏（`D01` + `D03`）

在 `apps/macos/Packages/TableRayApp/Sources/TableRayApp/` 下按 `dev-landing.md §6.2` 落地 M1 所需模块（严格遵守 Swift 6 严格并发、`DESIGN.md` 与 SwiftLint 四条自定义设计守卫）：

```text
apps/macos/Packages/TableRayApp/Sources/TableRayApp/
├── App/
│   ├── AppCoordinator.swift          # 多工作窗口管理（开发窗 / 测试窗）与窗口生命周期追踪
│   └── WorkspaceWindowScene.swift    # 单连接工作窗口容器（绑定唯一 EnvironmentContext）
├── DesignSystem/
│   ├── AppAssets.swift               # 唯一 Bundle.main 图标/模板读取入口 + SF Symbol 回退
│   ├── SemanticTokens.swift          # 系统语义色与排版（唯一允许颜色 Token 定义的白名单目录）
│   ├── EnvironmentBadge.swift        # 三元环境徽标（符号 + 文字 + 系统语义色）+ SafetyProfile 徽标
│   └── StateBannerView.swift         # 标准空态 / 无权限 / 断线 / 截断 / 上次结果(刷新中) 视图
├── Services/
│   ├── EngineClient.swift            # 唯一 import TableRayBridge，实现 GridSessionSource（真实双库）
│   ├── SyntheticDemoSource.swift     # 离线合成双环境数据源（开发/测试同名 orders + 200 列 + 8 MiB JSON），显式标“演示数据”
│   ├── CommandRegistry.swift         # 统一 CommandDescriptor 注册与上下文可用性解析
│   └── WorkspaceStore.swift          # @Observable 瞬态 UI 状态（聚焦单元格、滚动锚点、检查器开关、数据源切换）
├── Workspace/
│   ├── WorkspaceView.swift           # 标题栏、渐进工具栏、主内容区与底部状态条（1440 / 1280 / 1024 断点适配）
│   └── QuickOpenSheet.swift          # ⌘K 全局快速打开面板（本地优先排序、同名环境/库/Schema 消歧、IME 防误触）
├── DataGrid/
│   ├── GridTableViewRepresentable.swift # AppKit NSTableView 高密度网格（复用 M0 S4 调优策略 + Space/Esc/方向键路由）
│   ├── TypedValueFormatter.swift     # monospacedDigit、NULL 胶囊、空串、Unloaded 省略摘要、原始精度展示
│   └── RowInspectorView.swift        # 右侧整行检查器（字段搜索、超长 JSON 按需拉取与格式化、原值复制、不抢焦点）
└── MenuBar/
    └── StatusBarController.swift     # 唯一应用级 NSStatusItem（三态 18 pt 模板、三档显示偏好、零敏感信息菜单）
```

#### 3.4.1 关键交互细节与硬契约

1. **统一命令总线（`CommandRegistry`）**：
   - M1 注册核心命令：`quickOpen (⌘K)`、`toggleRowInspector (Space，仅网格非编辑态可用)`、`cancelActiveRun (⌘.)`、`refreshCurrentTable (⌘R)`、`copySelectedCell (⌘C，若为 Unloaded 先异步拉取全值)`、`saveLocalStub (⌘S，明确仅本地语义、禁用态提示“当前无可保存的本地文件，绝不提交数据库”)`、`dismissLayer (Esc)`。
   - 菜单栏、工具栏、右键与 `⌘K` 全部从同一 `CommandRegistry.resolve(context)` 取值，单测断言任意焦点上下文下四处启用态与禁用原因 100% 一致。
2. **`⌘K` 快速打开与 IME 防误触**：
   - 搜索匹配排序严格为：「当前窗口环境对象 → 最近访问对象 → 其他已打开/已授权环境对象」；
   - 同名表条目强制三元呈现：`[符号 · 开发 · sales · orders]`、`[符号 · 测试 · sales · orders]`、PG 三层 `[符号 · 测试 · sales · public · orders]` 与 `[符号 · 测试 · sales · audit · orders]`；
   - 后台异步刷新元数据列表时，仅以稳定对象 ID 维持当前高亮项，**绝不重置或跳变用户已用方向键选中的条目**；
   - 输入框监听 `NSTextView` / `NSTextField` 的 `hasMarkedText()`（组合输入法态）：处于拼音候选选词期间按 `Return` 仅提交输入法候选文本，绝不触发打开对象。
3. **网格、行检查器与焦点守恒**：
   - `NSTableView` 严格保留焦点并响应键盘导航；非编辑态按 `Space` 打开/收起右侧 `RowInspectorView`（初始 `320 pt`，默认收起）；若当前进入单元格/搜索框文本输入态，按 `Space` 仍输入空格，绝不误触检查器；
   - 打开 `RowInspectorView` 时**不抢夺表格第一响应者**（用户可用 `↓`/`↑` 继续切换行并实时联动检查器内容；仅当用户显式点击检查器字段搜索框时输入焦点才进入检查器，按 `Esc` 先清空/退出搜索框，再按 `Esc` 收起检查器并将焦点精准还给 `NSTableView` 的原行原列）；
   - 当检查器选中 `Unloaded` 超长 JSON 字段（如 `8 MiB`）时，主线程仅渲染摘要与加载态，后台异步经 `GridSessionSource.fetchFullValue` 拉取完整原始文本并在后台格式化后回显，期间网格滚动与键盘退出（`Esc`）零卡顿；
   - 4+1 种诚实状态切换演示（合成源内置一键状态切换开关供 `D01` 验收，真实双库源由真实服务端行为自然触发）：
     - 加载中保留旧结果：顶部进度指示 + 蒙层角标 `上次结果（刷新中）`；
     - 空表：`表为空（0 行）`（仍显示完整列头）；
     - 权限不足：`当前账号无权查看该对象`（`ErrorCategory::Permission` 专属图标与说明，绝不混同空表）；
     - 连接断开：`连接已断开（点击手动重连）`（绝不后台静默重连掩盖）；
     - 截断结果：底部状态栏明确标注 `已读取 10,000 行，结果不完整`。
4. **最小化菜单栏入口（`MenuBar/StatusBarController.swift`）**：
   - 仅监听主工作窗口（标记为 `WorkspaceWindow`）的 `willMiniaturizeNotification` / `didDeminiaturizeNotification` / `willCloseNotification`，显式过滤设置窗、关于窗与浮动面板；
   - 唯一 `NSStatusItem` 实例按偏好策略控制显隐：
     - `whenMinimized`（默认）：只要有 $\ge 1$ 个工作窗口处于最小化态即显示，恢复最后一个最小化工作窗口后自动隐藏；
     - `always`：始终显示；
     - `never`：从不显示；
   - 三态图标全部通过 `AppAssets.swift` 从 `Bundle.main` 读取 18 pt 模板并强制 `image.isTemplate = true`，严格按优先级判定：`Attention (TableRayAttentionTemplate)` > `Busy (TableRayBusyTemplate)` > `Idle (TableRayMenuTemplate)`；
   - 菜单内容与 Tooltip 仅使用固定中英文文案（`显示 TableRay` / `工作窗口 1` / `工作窗口 2` / `任务中心` / `设置…` / `退出 TableRay`），由 `.swiftlint.yml` 的 `no_sensitive_menubar_interpolation` 与单元测试双重校验绝不出现 `host`、`database`、`table`、`sql` 或凭据字段。

---

### 3.5 子方案 E：预算实验、百万行流式导出样例与 `scripts/bench-results.sh`（`D05`）

#### 3.5.1 百万行流式 CSV 导出基准样例（`tableray-runtime::transfer::bench_export`）

> 明确边界（对齐 `需求.md D05` 与 `dev-landing.md §1.4`）：本模块是 M1 验证百万行背压内存峰值与原子落盘正确性的**引擎基准样例**，不暴露为 M1 桌面正式发布功能；其流式落盘内核将直接演进为 M3 正式导出引擎。

- **引入依赖**：在 `engine/Cargo.toml` 新增锁定 `csv = "1.3"`（MIT / Unlicense 双许可，完全符合 `engine/deny.toml` 白名单，同步登记入 `docs/ops/third-party-licenses.md`）。
- **流式零物化管线**：
  1. 在目标文件同目录创建 `.tableray-export-<ulid>.tmp`，Unix 权限强制设为 `0600`；
  2. 以无行数封顶的流式只读 `QueryRun` 读取 `export_1m_rows`（`1,000,000 行 × ~256 B/行`），借助 `max_inflight_batches = 2` 有界通道，每收到一批（`≤ 512 行` 或 `≤ 1 MiB`）即直接经 `BufWriter`（固定 `64 KiB`）+ `csv::Writer`（RFC 4180 原始无损模式：空串 `""`、`NULL` 未加引号空字段）写入磁盘临时文件并立刻释放该批内存；
  3. 全部批次写完后执行 `flush()` + `File::sync_all()`，再调用 `std::fs::rename(tmp_path, final_path)` 原子覆盖目标路径；
  4. 中途收到取消信号或发生 I/O 错误时立即 `drop` 句柄并 `remove_file(tmp_path)`，校验已有目标文件内容字节级未受损；
  5. 完成后流式回读导出的 CSV 核对总数据行数 `== 1,000,000` 及抽样边界值（`NULL`、空串、引号、中文、换行、大整数、`DECIMAL`）全一致。

#### 3.5.2 统一性能基准脚本 `scripts/bench-results.sh`

- 遵循 `scripts/lib.sh` 规范，支持 `--all`（默认）/ `--export-1m` / `--wide-table` / `--cold-start`；
- 缺少 Docker 双库容器或 Release 二进制时**明确非零退出**，绝不打印预期数字假装通过；
- 三项基准输出统一写入结构化报告（同时打印到终端并可归档至 `docs/acceptance/D05.md`）：

| 基准项目 | 测量方法与口径 | M1 预算门禁 |
|---|---|---|
| **100 万行双库流式导出** | Release 构建 `tableray-acceptance --suite d05-export-1m` 分别对 MySQL 8.4.4 与 PostgreSQL 17.2 执行；用 `/usr/bin/time -l`（macOS）或 `/usr/bin/time -v`（Linux）采集峰值物理内存（Max RSS）并与空跑基线做差计算增量峰值，同时验证取消清理与原子保护 | 增量物理内存峰值 **$\le 128\text{ MiB}$**；1,000,000 行与边界值 100% 一致；取消后无残留 `.tmp` |
| **10 万行首屏 + 200 列宽表 & `8 MiB` 长值** | Release 构建实测分段打点：`T_db_first_row`、`T_rust_batch`、`T_ffi_decode`、`T_ui_first_paint`（20 轮取 `P50 / P95`）；并在 `200 列 + 8 MiB` 样本下验证横向导航与检查器按需拉取 | 引擎首批可读至首屏可交互 **$P95 \le 150\text{ ms}$**；展开 `8 MiB` 不阻塞输入、不误写预览 |
| **无连接冷启动与空闲内存** | Apple Silicon macOS 实机 Release 构建 `TableRay.app` 连续冷启动 10 次，由应用首帧可交互打点记录启动时间并经 `footprint` / `ps` 采样空闲物理内存 | 冷启动中位数 **$\le 1.5\text{ s}$**；空闲物理内存 **$\le 180\text{ MiB}$** |

---

### 3.6 子方案 F：`R1` 查表设计评审与 `D06` 原型复盘决策（`D06`）

1. **`R1` 查表视觉与交互评审（对齐 `DESIGN.md §8.2`）**：
   - 使用固定合成数据集与相同选区，在三个窗口断点（`1440×900`、`1280×800`、`1024×700 pt`）与浅色 / 深色 / 提高对比度外观下留存可复现截图（仅限合成数据，严禁真实业务数据）；
   - 必检 6 组状态：初始工作区、同名表 `⌘K` 搜索、200 列 + 超长 JSON 检查器、窄窗布局、权限不足/空态/断线/截断、最小化菜单栏三态（含多窗恢复）；
   - 记录关键提问的实测答案：**不看教程能否准确确认环境、找到长字段并回到原单元格？** 并记录主路径操作步数与焦点恢复验证结果。
2. **`D06` 原型复盘与 M2 准入报告（`docs/acceptance/D06.md`）**：
   - 汇总 `D01`～`D05` 三维证据（专业能力、原生交互、Rust 核心引擎）；
   - 明确给出 `Go（进入 M2） / 局部调整 / 暂停` 架构结论；
   - 列出残余项、已发现的 UI/引擎小缺陷清零计划，并锁定 M2 启动前首个必过尖刺 **`S6`（TextKit 2 + IME + Tree-sitter）** 的具体验证指标与输入文件。

---

## 4. 分步实施计划（开发卡拆解）

按 [AGENTS.md](../AGENTS.md)「每次聚焦单张开发卡」原则，将 M1（`D01–D06`）拆分为 **8 张微任务卡**，总参考工时 `50～78 h`（落入 `dev-landing.md §13.1` 的 `45～80 h` 预算区间）：

| 卡号 | 映射开发卡 | 核心交付物 | 前置依赖 | 可执行环境 | 参考工时 | 验收证据 |
|---|---|---|---|---|---:|---|
| **M1-01** | `D01a` 查表交互核心原型 | `CommandRegistry`、双环境合成数据源（`SyntheticDemoSource`，明示“演示数据”，含开发/测试同名 `orders` 及 PG `public`/`audit`、`8 MiB` JSON、`NULL`、大整数）、`⌘K` 快速打开（含 IME 防误触）、`NSTableView` 网格、`Space` 右侧行检查器（字段搜索 + 展开）与 `Esc` 焦点恢复 | M0 已验收（薄壳 + `S1/S2/S4` 已合入） | Apple Silicon macOS 15+ | 10～14 h | `swift test` 覆盖 `CommandRegistry`、焦点状态机与排序规则；实机走通 `⌘K → 选测试环境 → Space 看完整长 JSON → Esc 回原格`；IME 选词与输入态空格零误触 |
| **M1-02** | `D02` 双引擎 SPI 与真实只读数据边界 | `tableray-domain::spi`（无 `tokio` `BoxFuture` SPI）、`tableray-mysql` 与 `tableray-postgres` 驱动实现流式读取 + `fetch_cell_full_value`、`fixtures/m1/` 双库合成夹具、`tableray-acceptance` `d02` 双库无界面测试 | M0 已验收 | Linux / macOS + Docker | 8～12 h | `./scripts/check.sh --engine-only` 全绿（DAG 零违例）；`./scripts/test-dbs.sh` 通过双库动态列、重复列名、零行、`Unloaded` 按需全值回读、只读权限错误与 `run_tag` 清理 |
| **M1-03** | `D01b` 菜单栏三态、4 异常态与窄窗适配 | `MenuBar/StatusBarController.swift`（唯一 `NSStatusItem`、三档偏好、三态 18 pt 模板、零敏感信息菜单、双窗最小化与恢复）、4+1 诚实状态视图（加载保留上次结果/空表/无权限/断线/截断）、`1440 / 1280 / 1024` 窄窗响应、归档 `docs/acceptance/D01.md` | M1-01 | Apple Silicon macOS 15+ | 6～10 h | `swiftlint --strict` 零违例（含 `no_sensitive_menubar_interpolation`）；双工作窗最小化仅现 1 图标、恢复最后一个自动隐藏；3 断点明暗外观截图归档 |
| **M1-04** | `D03a` 运行时会话调度与 UniFFI v1 扩展 | `tableray-runtime` 物理会话隔离（`SessionRegistry` + `SessionActor` + `SessionGeneration`）、有界背压流（`cap = 2`、`10,000 行` 截断）、真正阻塞 `Notify` 长轮询与事件合并；`tableray-ffi` 扩展会话/查询/长值拉取接口并刷新 `TableRayBridge` | M1-02 | Linux / macOS + Docker | 7～11 h | `./scripts/gen-bindings.sh --check` 零漂移；Rust 单测与无界面双库测试验证背压停流、`Truncated` 截断与会话关闭资源释放 |
| **M1-05** | `D03b` Swift `EngineClient` 双源统一网格接入 | `EngineClient.swift` 接入真实 `open_session` / `start_query` / `next_events` / `read_batch` / `fetch_cell_full_value` / `close_session`，与 `SyntheticDemoSource` 共用统一 `GridSessionSource` 协议驱动同一网格与检查器；分段记录首批延迟与关闭会话句柄回落；归档 `docs/acceptance/D03.md` | M1-03, M1-04 | Apple Silicon macOS 15+ + Docker | 6～10 h | 合成源、本机 Docker MySQL 8.4 与 PostgreSQL 17 三源走同一套界面；实测引擎首批可读至首屏可交互 `P95 ≤ 150 ms`；关闭标签后双库连接数回落为 0 |
| **M1-06** | `D04` 防竞态取消状态机与双库百轮压测 | `tableray-runtime::session::cancel`（冻结派发锁、代次核验、MySQL `KILL QUERY` / PG `CancelToken` + `pg_cancel_backend`、排空校验与坏连接销毁重建、旧代次迟到事件丢弃）、桌面端 `⌘.` 取消与「正在请求停止…」态提示、`tableray-acceptance` 双库 100 轮并发取消压测；归档 `docs/acceptance/D04.md` | M1-04（UI 联调依赖 M1-05） | Linux + Docker（无界面百轮压测）+ macOS（UI 联调） | 6～10 h | MySQL 8.4.4 与 PostgreSQL 17.2 各自通过 100 轮双标签并发取消零误杀、自然结束竞态、权限不足与旧代次迟到事件丢弃测试，关闭后零残留连接 |
| **M1-07** | `D05` 预算实验、百万行流式导出与基准脚本 | `tableray-runtime::transfer::bench_export`（引入 `csv 1.3`，同目录 `0600` 临时文件 + `fsync` + 原子重命名 + 取消清理）、`scripts/bench-results.sh`、百万行双库流式导出、200 列 + `8 MiB` 长值与 10 轮冷启动实测采样；归档 `docs/acceptance/D05.md` 与许可更新 | M1-05, M1-06 | Linux + Docker（百万行初测）+ Apple Silicon macOS 实机（全量基线） | 5～8 h | 百万行流式导出增量内存峰值 `≤ 128 MiB`、行数与边界值 100% 一致、取消零残留；冷启动中位数 `≤ 1.5 s`、空闲内存 `≤ 180 MiB`；`cargo-deny` 全绿 |
| **M1-08** | `D06` `R1` 查表评审、原型复盘与 M2 决策 | 完成 `DESIGN.md §8.2 R1` 查表视觉/交互评审、汇总 `D01–D05` 三维证据、产出 `docs/acceptance/D06.md`（Go/调整/暂停决策 + M2 与 `S6` 准入范围）、同步更新本文件第 7 节台账 | M1-03, M1-05, M1-06, M1-07 | Apple Silicon macOS 15+ | 2～3 h | `./scripts/check.sh`、`./scripts/test-dbs.sh`、`./scripts/build-macos.sh` 与双轨 CI 全绿；`D01`～`D06` 验收归档齐全，M2 启动边界清晰 |

### 4.1 跨平台推进节奏建议

- **并行双轨提速**：
  - **引擎与双库轨道（可在 Linux + Docker 或 macOS 独立推进）**：`M1-02 (D02) → M1-04 (D03a) → M1-06 引擎侧 (D04 百轮压测) → M1-07 引擎导出侧 (D05 百万行流式基准)`，每一卡均可直接在无界面环境经 `./scripts/check.sh --engine-only` 与 `./scripts/test-dbs.sh` 实测闭环；
  - **macOS 原生交互轨道（Apple Silicon 实机）**：同步推进 `M1-01 (D01a) → M1-03 (D01b)`，随后与引擎轨道在 `M1-05 (D03b)` 合流，收口 `M1-06 UI 取消联调`、`M1-07 实机冷启动/宽表采样` 与 `M1-08 (D06 复盘)`。
- **单卡交付铁律**：每张开发卡独立提交短生命周期特性分支，交付前必跑 `./scripts/check.sh`（涉及数据库时加跑 `./scripts/test-dbs.sh`），并在本文件第 7 节如实登记命令与结果；缺失环境或未测指标一律标为「未验证」。

---

## 5. M1 准出门禁（进入 M2 的 Go / No-Go 清单）

进入 M2（0.1 只读自用，含前置尖刺 `S6`）前，以下全部条目必须**真实实测通过**，任一未过即阻断准出：

1. **蓝图 §14 M1 四项核心端到端验收**：
   - [ ] 合成同名两环境按键盘路径 `⌘K → 选测试环境 → 空格看完整长 JSON → Esc 回原单元格` 一次走通、零误选、焦点与滚动位置精准恢复，且中文 IME 选词与编辑态空格均无误触；
   - [ ] 两个工作窗口最小化后菜单栏仅现 1 个图标，恢复最后一个按偏好自动隐藏；三态模板（`待核实 > 处理中 > 普通`）在浅/深背景着色正确，菜单文本与 Tooltip 零敏感信息；
   - [ ] MySQL 8.4.4 与 PostgreSQL 17.2 均通过双标签并发执行，A 标签连续取消 **100 次** 不误杀 B 标签或后续查询，关闭会话后服务端活跃连接与本地句柄完全回落；
   - [ ] 双库 **100 万行**（$256\text{ B/行}$）流式导出增量物理内存峰值 **$\le 128\text{ MiB}$**，行数与边界值全一致，取消或错误不损毁已有目标文件；无界面 `tableray-acceptance` 双库独立通过。
2. **性能与体验基线（Apple Silicon Release 实测）**：
   - [ ] 无连接冷启动至可操作：10 轮中位数 **$\le 1.5\text{ s}$**，空闲物理内存 **$\le 180\text{ MiB}$**；
   - [ ] `10 万行 × 20 列` 端到端首屏可交互（引擎首批可读至 UI 首帧）：**$P95 \le 150\text{ ms}$**；
   - [ ] `200 列 + 8 MiB` 长值横向导航流畅，展开检查器不阻塞键盘输入，绝不误写预览文本；
   - [ ] 合成源、真实 MySQL 8.4、真实 PostgreSQL 17 三种数据源共用同一套界面，且模拟数据明确标记“演示数据”。
3. **视觉交互评审与工程质量门禁**：
   - [ ] 完成 `DESIGN.md §8.2 R1` 评审，留存 `1440×900` / `1280×800` / `1024×700` 宽窄窗与浅/深/高对比度截图（含加载中保留上次结果、空表、无权限、断线、截断五态）；
   - [ ] `./scripts/check.sh`、`./scripts/test-dbs.sh --all`、`./scripts/bench-results.sh`、`./scripts/build-macos.sh` 及 GitHub Actions 双轨 CI（`engine-linux` + `macos-app`）全绿；
   - [ ] 许可审计 `cargo-deny` 零 GPL/AGPL 引入，`docs/ops/third-party-licenses.md` 已同步新增依赖（如 `csv`）；
   - [ ] 验收记录 `docs/acceptance/D01.md`、`D03.md`、`D04.md`、`D05.md`、`D06.md`（及 `D02` 实测证据）归档完整，无真实凭据或真实业务数据入库。

---

## 6. M1 关键风险与缓解预案

| 风险 | 触发信号 | M1 内应对预案 |
|---|---|---|
| **`tableray-domain` 无 `tokio` 异步 SPI 带来生命周期/装箱复杂度** | `M1-02` 编译期频繁出现 `BoxFuture` 借用生命周期冲突或流式 `BatchSink` 借用不可跨任务 | 优先在 `M1-02` 保持 `DriverSession::execute_streaming` 为单次独占 `&mut self` 调用并在单 `SessionActor` 内顺序执行（绝不把 `&mut dyn DriverSession` 跨多任务共享），如 `BatchSink` 借用过重则改为所有权传递的 `Box<dyn BatchSink>` |
| **MySQL / PG 在截断或取消后排空大结果集耗时过长导致复用卡顿** | `M1-04` / `M1-06` 取消 100 万行查询后 `drop_result()` 或 `RowStream` 排空超过 `500 ms` | 为协议排空设置严格上限超时（默认 `300～500 ms`）；超时即判定底层连接不可复用，立即 `abort` 并关闭物理 socket、递增 `SessionGeneration` 重建新连接，确保会话在 1 秒内恢复可用且无串流 |
| **百万行流式导出时驱动内部读缓冲或 allocator 滞留推高 RSS 超 `128 MiB`** | `M1-07` `bench-results.sh` 测得增量物理内存超 `128 MiB` | 逐段排查：`1)` 核对 `mpsc` 容量严格为 `2` 且每批 `approx_bytes ≤ 1 MiB`；`2)` 避免在导出路径构造多余中间 `String`（对每行直接复用单一字段缓冲写入 `csv::Writer`）；`3)` 对 `tokio-postgres` / `mysql_async` 限制单次 TCP 读缓冲大小并在每批后显式 `drop(batch)` 释放堆块 |
| **`NSTableView` 在 200 列宽表流式追加批次期间触发表格全量 `reloadData()` 导致掉帧** | `M1-05` / `M1-07` 边流式到达边滚动出现 `> 100 ms` 主线程卡顿 | 首批（≤ 512 行）到达即刻完成列构建与首帧渲染；后续增量批次采用节流合并（每 `100～150 ms` 最多更新一次总行数与 `noteNumberOfRowsChanged()`），避免每批全表重建列视图 |
| **中文 IME 组合态与 `⌘K` / `Space` / `Esc` 快捷键路由冲突** | `M1-01` 实机使用系统中文拼音输入法在 `⌘K` 搜索框或表格内按键时误打开对象或误唤起检查器 | 在 AppKit 事件入口统一检查当前 `firstResponder` 的 `NSTextInputClient.hasMarkedText()` 与 `markedRange().length > 0`；输入法组合态下仅放行输入法自身消费，`Space` 仅在非 `NSTextView`/`NSTextField` 编辑态且聚焦 `NSTableView` 时触发检查器 |
| **Rust `1.101.0` 升级后的历史依赖追踪项（`ctutils` / `mysql_async 0.37`）** | `M1-02` / `M1-07` 改动 `Cargo.lock` 时触发 `cargo-deny` 校验变动 | M1 保持最小依赖变动（仅引入 `csv 1.3`）；若同步顺带升级 `ctutils >= 0.4.4` 以移除 `RUSTSEC-2026-0385` 豁免，须独立成小提交并重跑全量 `./scripts/check.sh` 与 `./scripts/test-dbs.sh` 验证零回归 |

---

## 7. M1 执行追踪台账（每轮交付后原位更新）

> 落实 [AGENTS.md](../AGENTS.md) 要求：每完成一张开发卡，在此原位更新状态、实测命令、指标与阻断项。

### 7.1 开发卡状态表

| 卡号 | 映射卡 | 任务名称 | 状态 | 完成日期 | 关键产出 / 验收文档 | 实测命令与结果摘要 | 阻断项 / 备注 |
|---|---|---|---|---|---|---|---|
| `M1-01` | `D01a` | 统一命令总线、双环境工作区、`⌘K` 与行检查器 | `已完成` | `2026-12-26` | `CommandRegistry`、`SyntheticDemoSource`、`WorkspaceStore`、`QuickOpenSheet`、`GridTableViewRepresentable`、`RowInspectorView`（commit `fc8afcb`） | `swift test` 10/10 通过（含 `⌘K → 测试环境 → Space 8 MiB JSON → Esc` 焦点闭环）、`swiftlint --strict` 0 违例 | 实体桌面人工视觉截图待补录 |
| `M1-02` | `D02` | 双引擎异步 SPI、会话代次与真实只读数据边界 | `已完成` | `2026-12-26` | `domain::spi`、`mysql`/`postgres` 流式与 `fetch_cell_full_value`、`fixtures/m1/`、`d02_boundary.rs`（commit `48dc5d6`） | `./scripts/test-dbs.sh --d02` 双库全绿（动态/重复列、128 KiB 回读、空表、Permission 拦截、200 列、`run_tag` 清理） | 无 |
| `M1-03` | `D01b` | 最小化菜单栏三态、4+1 异常态与窄窗适配 | `已完成` | `2026-12-26` | `MenuBar/StatusBarController.swift`、`StateBannerView`、`WorkspaceView`、[D01.md](acceptance/D01.md)（commit `fc8afcb`） | 双窗最小化单图标、三态优先级与零泄露单测全绿、`no_sensitive_menubar_interpolation` 零违例 | 实体桌面三断点明暗截图待人工补录 |
| `M1-04` | `D03a` | 运行时有界流式调度与 UniFFI v1 扩展 | `已完成` | `2026-12-26` | `runtime::session`、`runtime::query`、`tableray-ffi` 扩展、刷新 `TableRayBridge`（commit `02259ca`） | `./scripts/gen-bindings.sh --check` 零漂移、`check-boundaries.sh` 全绿、Rust 单测全绿 | 无 |
| `M1-05` | `D03b` | Swift `EngineClient` 双源统一网格接入 | `已完成` | `2026-12-26` | `EngineClient.swift`、`LiveEngineGridSource.swift`、[D03.md](acceptance/D03.md)（commit `fc8afcb`） | `M1PrototypeTests.liveDualDatabaseEndToEndRead` 实连 Docker MySQL 8.4 + PG 17 全绿（`0.066 s`） | 无 |
| `M1-06` | `D04` | 防竞态取消状态机与双库 100 轮并发取消压测 | `已完成` | `2026-12-26` | `SessionActor` 守卫先释后发终态、`d04_cancel.rs`、[D04.md](acceptance/D04.md)（commit `02259ca`） | `./scripts/test-dbs.sh --d04`：MySQL `100/100 + 8483` 并行（`1.87 s`）；PG `100/100 + 3367` 并行（`1.77 s`） | 无 |
| `M1-07` | `D05` | 百万行流式导出样例、宽表与冷启动基准脚本 | `已完成` | `2026-12-26` | `runtime::transfer::bench_export`、`d05_bench.rs`、`scripts/bench-results.sh`、[D05.md](acceptance/D05.md)（commit `108df62`） | `./scripts/bench-results.sh --all` 全绿：MySQL/PG 100 万行 RSS `12.72 / 11.83 MiB`；冷启动 `197.2 ms` / `43.9 MiB` | 无 |
| `M1-08` | `D06` | `R1` 查表视觉评审、原型复盘与 M2 准入决策 | `已完成` | `2026-12-26` | [D00.md](acceptance/D00.md)、[D01.md](acceptance/D01.md)、[D03.md](acceptance/D03.md)、[D04.md](acceptance/D04.md)、[D05.md](acceptance/D05.md)、[D06.md](acceptance/D06.md) | `./scripts/check.sh`、`./scripts/test-dbs.sh --all`、`./scripts/bench-results.sh --all`、`./scripts/build-macos.sh --release` 全绿 | 决策：**Go 进入 M2（先过 `S6`）** |

### 7.2 实测指标与基准汇总（Apple Silicon `macOS 26.2 / Xcode 26.6 / rustc 1.101.0` Release）

| 指标项 | 预算目标 | MySQL 8.4.4 实测 | PostgreSQL 17.2 实测 | macOS 实机 / 合成源实测 | 结论 |
|---|---|---|---|---|---|
| 无连接冷启动耗时（10 轮中位数） | $\le 1.5\text{ s}$ | — | — | `197.2 ms`（Max `213.2 ms`） | `通过` |
| 无连接空闲物理内存 | $\le 180\text{ MiB}$ | — | — | `43.9 MiB` | `通过` |
| `10 万行 × 20 列` 首屏可交互（`P95`） | $\le 150\text{ ms}$ | 首批 `1.06 ms`（200 列） | 首批 `1.63 ms`（200 列） | 跨 FFI `5.91 ms` + 网格 `2.37 ms` | `通过` |
| `200 列 + 8 MiB` 长值横向导航与检查器展开 | 流畅、零误写预览 | `128 KiB` 回读 `1.21 ms` | `128 KiB` 回读 `1.17 ms` | `NSTableView P95 = 2.37 ms`、`8 MiB` 按需加载通过 | `通过` |
| `100 万行 × 256 B` 流式导出增量 RSS 峰值 | $\le 128\text{ MiB}$ | `12.72 MiB`（`1.37 s`） | `11.83 MiB`（`1.30 s`） | — | `通过` |
| 双标签并发取消 `100` 轮（零误杀、零残留） | `100/100` 通过 | `100/100`（+8,483 Tab B，`1.87 s`） | `100/100`（+3,367 Tab B，`1.77 s`） | `CommandRegistry` 取消态验证通过 | `通过` |
| 最小化菜单栏三态、多窗恢复与零泄露 | 全部满足 | — | — | 自动化单测 + SwiftLint 规则全绿 | `通过` |
| `R1` 三断点宽窄窗与浅/深/高对比度截图 | 全部留存 | — | — | 响应式代码已落地；实体桌面截图待人工补录 | `部分完成（待手工截图）` |

### 7.3 阻断项与 M2 前置交接记录

- **M1 启动前核对**：确认本地已完成验收的 M0 macOS 薄壳工程（`apps/macos/TableRay.xcodeproj`、`TableRayShell/`、`Packages/TableRayApp/`）及 `ADR-0005` / `0006` / `0009` 已合入当前开发分支，并更新 [docs/plan-m0.md](plan-m0.md) 与 [docs/acceptance/D00.md](acceptance/D00.md) 归档状态。
- **M2 准入预留（`D06` 复盘时锁定）**：M1 准出后进入 M2（0.1 只读自用）前，按 `dev-landing.md §13.2` 须先执行 Just-In-Time 尖刺 **`S6`（TextKit 2 `NSTextView` + 中文 IME + 后台 Tree-sitter 10,000 行 SQL 高亮）** 并落盘 ADR。
