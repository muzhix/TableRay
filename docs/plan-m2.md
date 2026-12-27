# TableRay M2 阶段详细技术方案与实施计划（plan-m2.md）

> M2 · 只读自用（0.1）：先过进 M2 前必过尖刺 `S6`（TextKit 2 + 中文 IME + Tree-sitter SQL 高亮），随后完整交付 `blueprint.md §14 M2` 的 **`T01`（多环境连接治理、对象树延迟加载、稳定键分页浏览与精确复制）** 与 **`T03`（独立会话 SQL 执行、双引擎词法切分、零行与多结果集、PostgreSQL 事务中止态与活动事务关闭保护）**，并完成连续 7 天双库只读自用验收。

| 元信息 | 内容 |
|---|---|
| **阶段编号** | `M2`（只读自用 · `0.1`） |
| **文档版本** | `Plan M2 V1.0` |
| **编制日期** | `2026-12-27` |
| **权威层级** | `blueprint.md > DESIGN.md > dev-landing.md > plan-*.md > code` |
| **依据文档** | [blueprint.md](../blueprint.md)（V1.2） · [DESIGN.md](../DESIGN.md)（V1.1） · [dev-landing.md](../dev-landing.md)（V1.2） · [GLOSSARY.md](../GLOSSARY.md) · [AGENTS.md](../AGENTS.md) · [plan-m1.md](plan-m1.md) · [D06.md](acceptance/D06.md) |
| **关联 ADR** | [ADR-0002](adr/0002-verification-items-and-object-write-gating.md) · [ADR-0003](adr/0003-uniffi-pull-event-stream-and-opaque-batch-payload.md) · [ADR-0004](adr/0004-thin-xcodeproj-with-local-swiftpm-app-package.md) · [ADR-0006](adr/0006-uniffi-batch-encoding-and-polling.md) · [ADR-0007](adr/0007-mysql-8-4-driver-and-tls-verification.md) · [ADR-0008](adr/0008-postgres-17-driver-and-extended-query.md) · [ADR-0009](adr/0009-nstableview-wide-grid-performance.md)（及本阶段首卡产出的 `ADR-0010`） |
| **参考工时** | `90～150 h`（双引擎基线，按单人 + AI 协作口径估算） |
| **阶段状态** | `工程交付与双库自动化验收已完成（M2-00～M2-09 全部落地，./scripts/check.sh、./scripts/test-dbs.sh --all 与 Release 构建全绿；进入 M2-10 连续 7 天只读自用）` |

> 本文档受 [AGENTS.md](../AGENTS.md) 约束，既是 M2 的详细工程技术方案，也是本阶段的动态执行台账；每完成一张开发卡或尖刺，须在第 7 节原位更新完成状态、实测证据、验收文档链接与阻断项。

---

## 1. M2 目标、M1 交接基线与范围边界

### 1.1 阶段目标

M2（0.1 只读自用）是 TableRay 从“可验证原型”迈向“可每天真实打开自用的只读客户端”的转折阶段，核心交付四大工程闭环：

1. **前置尖刺定型（`S6` → `ADR-0010`）**：在写入正式 SQL 编辑器代码前，验证 TextKit 2 `NSTextView` + 中文输入法（IME）+ 后台 Tree-sitter 高亮在 `10,000` 行 SQL 下的输入流畅度、撤销栈稳定性与异常降级机制，确认引入语法包零 GPL/AGPL 许可风险。
2. **本地状态持久化与连接环境治理（`T01` 前半）**：落地 Rust 核心引擎独占写入的本地 SQLite 单写存储（`V001__init.sql` 覆盖 `blueprint.md §10` 全部 9 张表与升级备份/降级拒写保护）、`ConnectionProfile` 修订号管理、正交 `EnvironmentTag` / `SafetyProfile`、`CapabilityMatrix` 真实探测、macOS `KeychainStore` 渠道隔离凭据桥接与无密码连接清单导入导出。
3. **对象树延迟加载、稳定键分页与精确复制（`T01` 后半）**：实现 MySQL 8.4（`库 → 对象`）与 PostgreSQL 17（`库 → 模式命名空间 → 对象`）延迟采集对象树（`NSOutlineView`）、同窗单表唯一标签与跨环境窗口路由、带主键决胜项的 `BrowseSpec` 参数化筛选/多列排序分页、大整数/`DECIMAL`/`NUMERIC`/超长多行中文 JSON 按需拉取无损复制，以及「无权限 / 空表 / 加载失败」三态精确分离。
4. **独立会话 SQL 执行、多结果集与事务状态追踪（`T03`）**：实现纯无 I/O 双引擎确定性 SQL 词法切分器（处理引号、反斜杠、MySQL `#`、PostgreSQL 美元引号 `$$...$$` 与嵌套块注释 `/* /* ... */ */`、明确拦截未支持元命令）、零行完整列头与多结果集部分失败保留、MySQL 8.4 与 PostgreSQL 17 四态 `TransactionState`（重点落地 PG `InTransactionAborted` 检测与一键回滚）、活动事务/脏文件关闭保护、断线 `TransactionLost` 与手写 SQL 未决断线落盘库级 `VerificationItem`，最终完成 **连续 7 天双库日常只读自用** 并记录全部退回原因。

### 1.2 M1 基线交接盘点

| 维度 | 仓库当前已就绪基线（M1 终态） | M2 启动前/阶段内衔接点 |
|---|---|---|
| **Rust 7-Crate 骨架与边界** | `domain`、`transport`、`runtime`、`mysql`、`postgres`、`ffi`、`acceptance` 完备；`check-boundaries.sh` 锁死 7-crate DAG、`tableray-domain` 零 I/O（已禁用 `tokio`/`rustls`/`rusqlite`/驱动）与 `rustls` 唯一栈 | M2 在 `tableray-runtime` 引入 `rusqlite`（`bundled`），严禁泄漏到 `domain`；更新 `Cargo.lock` 时顺带升级 `ctutils >= 0.4.4` 并核验移除 `engine/deny.toml` 中的 `RUSTSEC-2026-0385` 临时豁免 |
| **双引擎会话与流式执行** | `DatabaseDriver` / `DriverSession` 无 `tokio` 异步 SPI；`SessionRegistry` + `SessionActor` 串行执行；`mpsc(2)` 背压与 `10,000` 行截断；MySQL/PG 各自通过 100 轮并发取消压测；`fetch_cell_full_value` 按需拉取已通 | M2 扩展 `DriverSession` 增加元数据采集、能力探测、参数化稳定键浏览、多结果集/警告流式返回与显式事务提交/回滚；复用 M1 防竞态取消与 `SessionGeneration` 机制不另起炉灶 |
| **UniFFI 边界（`tableray_ffi_v1`）** | `CoreEngineHandle` 已导出会话/查询/取消/长轮询/长值接口；`S2` 结构化批次 `P95 = 5.91 ms`（`ADR-0006`）；Swift 侧仅 `Services/EngineClient*.swift` 允许 `import TableRayBridge` | 沿用 `EngineClient*.swift` 拆文件方式（`EngineClientConnections.swift`、`EngineClientMetadata.swift`、`EngineClientSql.swift`），保持 `check-boundaries.sh` 与 `gen-bindings.sh --check` 零漂移 |
| **macOS 薄壳与高密度视图** | 薄 `TableRay.xcodeproj` + `TableRayApp` SwiftPM 包、三渠道 `.xcconfig` 隔离、`TableRay.icon`（`ADR-0005`）、`NSTableView` 200 列可视列裁剪（`ADR-0009`、`P95 = 2.37 ms`）、`CommandRegistry`、`⌘K`、`RowInspectorView`、`StatusBarController` 与 4 条 SwiftLint 设计守卫全绿 | M2 将 `WorkspaceStore` 从单表原型演进为多标签工作区（同窗单表唯一标签 + 独立 SQL 标签），复用同一 `NSTableView` 网格与行检查器承接表浏览和 SQL 多结果集；进 M2 评审前补齐 M1 遗留的实体桌面 `R1` 人工截图 |
| **测试基础设施** | `scripts/check.sh`、`scripts/test-dbs.sh`、`scripts/bench-results.sh`、`fixtures/m0/`、`fixtures/m1/`、双轨 CI（`engine-linux` + `macos-app`）全绿 | M2 新增 `fixtures/m2/`（多库、PG 多 Schema 同名表、无主键表、存储过程多结果集、部分失败多结果集、只读/受限权限账号），不破坏 `m0`/`m1` 回归 |

### 1.3 范围边界（严格防膨胀）

| M2 必交付（Do） | M2 明确不做（Don't，严格留待后续阶段） |
|---|---|
| `S6` 尖刺实测与 `ADR-0010`（TextKit 2 + IME + 后台 Tree-sitter 10,000 行 SQL 高亮 + 许可合规） | 代码补全弹窗与元数据符号联想（基础补全留待 M4） |
| 本地 SQLite `V001__init.sql`（全部 9 张表、单写通道、WAL、带前缀 ULID、升级自动备份与降级拒写）、`workspace_layouts` 仅恢复布局不自动重连、`query_history` 按 `SafetyProfile` 门控 | 旧版多版本 SQLite 跨版本迁移演练（`V002` 及发版前升级演练留待 M5/M6，但 M2 必须写齐迁移引擎、备份与高版本拒写单测） |
| `ConnectionProfile` CRUD、`config_revision` 分级递增、`EnvironmentTag` 模板与正交 `SafetyProfile`、`CapabilityMatrix` 五态探测、四档 `tls_policy` 配置接入、Apple `KeychainStore` 凭据隔离、无密码清单导入导出、欢迎首屏 | SSH 隧道配置与子进程管理（`S5` 属进 M4 前必过尖刺；M2 数据模型保留 `ssh_policy_json` 占位，UI 明确标 `不可用（M4 开放）`） |
| 对象树 `NSOutlineView`（收藏/最近/当前库延迟加载，MySQL 2 层 / PG 3 层 Schema）、同窗单表唯一标签、多环境多工作窗口路由、`BrowseSpec` 参数化筛选/多列排序/稳定键分页与无主键提示、无损精确复制（`Unloaded` 先拉全值） | 表内单元格编辑暂存（`EditDraft`）、粘贴越界预览、短事务锁定复核（`ADR-0001`）、三值并发冲突（`D07` / `T02` 全部留待 M3） |
| 独立 `Query` 会话 SQL 标签（`⌘T`）、纯 Rust 双引擎词法切分（含 PG `$$` / 嵌套块注释 / 拒认 `DELIMITER` 与 `\dt`）、选区/当前语句执行（`⌘Return`）、零行与多结果集部分失败保留、服务端警告、四态 `TransactionState`（含 PG `InTransactionAborted` + 一键回滚）、活动事务/脏 SQL 文件关闭保护、`⌘S` 仅存本地 `.sql` 文件、MySQL `USE` / PG `SET search_path` 会话隔离、断线 `TransactionLost` 与手写 SQL 断线落盘库级 `VerificationItem` | 后台多语句整份脚本任务 `ScriptRun` 三段报告（留待 M4）；真实 TCP 协议帧故障注入代理、结构化写入对象级 `VerificationItem` 硬门控与一键只读核验闭环（留待 M3）；CSV/JSON 正式导出面板、导入向导与任务中心 UI（留待 M3/M4）；表结构设计器与跨环境结构比较（留待 M4/M5） |
| `T01`、`T03` 三维验收归档与连续 7 天双库日常只读自用退回日志 | 不在 M2 提前塞入半成品写入按钮或未受控的自动重连逻辑 |

---

## 2. M2 总体架构与推进主线

### 2.1 模块演进全景

M2 在 M1 的 7-crate Rust 引擎与薄壳 SwiftPM 包之上，按「存储地基 → 连接治理 → 元数据与分页 → SQL 执行与事务 → 原生工作区合流」逐层补齐只读闭环：

```mermaid
flowchart TB
    subgraph Swift["macOS 原生壳层 (TableRayApp SwiftPM 包)"]
        CC["ConnectionCenter (连接分组 / TLS / SafetyProfile / 无密码导入导出)"]
        OB["ObjectBrowser (NSOutlineView 延迟加载 · MySQL 2层 / PG 3层)"]
        WS["Workspace (多连接窗口 / 同窗唯一表标签 / ⌘K 跨环境路由 / 关闭保护)"]
        DG["DataGrid (复用 M1 NSTableView · BrowseSpec 筛选分页 · 无损复制 · 检查器)"]
        SE["SqlEditor (S6 TextKit 2 + 后台 Tree-sitter · 多结果集 · PG 中止态横幅)"]
        KC["Services/KeychainStore (渠道隔离 Apple Keychain 桥接)"]
        EC["Services/EngineClient* (唯一 import TableRayBridge)"]
        MB["MenuBar/StatusBarController (复用三态 · 接入库级 VerificationItem 提醒)"]
    end

    subgraph Engine["Rust 核心引擎 (tableray-ffi → tableray-runtime → domain + mysql + postgres)"]
        ST["runtime::storage (rusqlite WAL 单写 · V001 9表 · 备份与降级拒写)"]
        CM["runtime::connection (Profile 修订 / 5类连通诊断 / 能力矩阵 / 脱敏导入导出)"]
        GR["runtime::grid::browse (BrowseSpec 参数化 SQL 生成 / 主键决胜分页)"]
        SS["runtime::session (Metadata / Browse / Query 隔离 · 多结果集 · 4态事务 · 断线库级待核实)"]
        LX["domain::sql_lexer (纯无 I/O 双引擎词法切分器 · PG $$ / 嵌套注释 / 禁元命令)"]
        DRV["tableray-mysql (8.4.4) & tableray-postgres (17.2) (元数据 / 能力 / 多结果集 / 事务)"]
    end

    CC & OB & WS & DG & SE --> EC
    CC & WS --> KC
    WS --> MB
    EC --> ST & CM & GR & SS
    SS --> LX
    CM & GR & SS -.->|domain::spi| DRV
    CM & SS --> ST
```

### 2.2 关键路径与并行双轨拓扑

```mermaid
flowchart LR
    M200["M2-00 尖刺 S6 TextKit 2 + IME + Tree-sitter (ADR-0010)"]

    subgraph EngineTrack["Rust 核心引擎与双库轨道 (Linux/macOS + Docker)"]
        M201["M2-01 SQLite 单写存储与 V001 迁移"]
        M202["M2-02 ConnectionProfile 修订、能力矩阵与无密码清单"]
        M204["M2-04 双引擎元数据延迟采集与稳定键 BrowseSpec"]
        M206["M2-06 纯 Rust 双引擎 SQL 词法切分器"]
        M207["M2-07 多结果集部分失败、4态事务(PG中止态)与断线待核实"]
    end

    subgraph MacTrack["macOS 原生工作区轨道 (Apple Silicon 实机)"]
        M203["M2-03 KeychainStore、欢迎首屏与连接中心 UI"]
        M205["M2-05 多标签工作区、NSOutlineView 对象树与分页网格接入"]
        M208["M2-08 TextKit 2 SQL 编辑器、多结果集与事务/关闭保护 UI"]
    end

    subgraph VerifyTrack["双库验收与 7 天只读自用"]
        M209["M2-09 双库 T01/T03 无界面与实机验收归档"]
        M210["M2-10 连续 7 天双库只读自用与退回复盘 (M3 准入)"]
    end

    M200 --> M208
    M201 --> M202
    M202 --> M203
    M202 --> M204
    M203 --> M205
    M204 --> M205
    M206 --> M207
    M204 --> M207
    M205 --> M208
    M207 --> M208
    M208 --> M209
    M209 --> M210
```

---

## 3. 详细技术方案

### 3.1 子方案 A：前置尖刺 `S6` — TextKit 2 `NSTextView` + 中文 IME + 后台 Tree-sitter（`M2-00`）

按 `dev-landing.md §13.2` 与 `D06.md §3`，进入正式 SQL 编辑器开发前**必须先闭环 `S6` 并产出 `docs/adr/0010-textkit2-sql-editor-and-treesitter-highlighting.md`**。

#### 3.1.1 候选技术方案与许可证审核红线

- **编辑器宿主**：AppKit `NSTextView` 强制启用 **TextKit 2**（`NSTextView(usingTextLayoutManager: true)`），关闭智能引号、智能破折号与自动拼写替换（避免把 SQL 的 `'...'` / `--` 篡改为弯引号或长破折号）。
- **语法高亮方案评估**：
  - 优先评估 **Tree-sitter 核心库（MIT）+ 宽松许可 SQL 语法（MIT / Apache-2.0 / BSD，如 `tree-sitter-sql` / 精简双引擎 SQL 语法 C 源码封装为本地 SwiftPM C target `TreeSitterSQL`）**；
  - **商业合规铁律**：引入任何 SwiftPM 依赖或内嵌语法 C 源码前，逐项核查 `LICENSE` 文件，**零容忍 GPL / AGPL / LGPL**，同步登记入 [docs/ops/third-party-licenses.md](ops/third-party-licenses.md)；同时确保依赖可离线性/锁定版本解析，不破坏 `macos-app` CI。
- **后台增量解析与主线程零阻塞架构**：
  - 文本修改经 `NSTextStorage` 递增单调 `documentRevision: UInt64`，触发防抖（`50～80 ms`）任务提交至串行后台 `actor TreeSitterHighlighter`；
  - 后台基于增量编辑区间更新 `TSTree`，提取**仅可视区域 + 上下各 200 行缓冲**的 token 范围与语义高亮类别（关键字、标识符、字面量、注释、美元引号、操作符、错误节点）；
  - 返回 `MainActor` 前校验 `result.revision == currentDocumentRevision`；**严禁修改 `NSTextStorage` 字符内容或触发 `UndoManager` 记录**，改用 TextKit 2 `NSTextLayoutManager.setRenderingAttributes(_:for:)`（临时渲染属性，天然不污染撤销栈与中文 IME 组合文本 `markedRange`！）；
  - **大文件与语法异常降级策略**：
    - 单文件超过 `10,000 行` 或 `1 MiB` 阈值时，自动切换为「仅可视窗口高亮」或平滑降级纯等宽文本并给出轻量提示；
    - 语法树含大面积 `ERROR` 节点或解析超时（`> 150 ms`）时，仅对已识别片段着色或回退纯文本，绝不卡顿或闪白。

#### 3.1.2 `S6` 量化通过标准与回退预案

| 验证维度 | 测试样本与方法 | 通过标准 | 失败回退预案 |
|---|---|---|---|
| **10,000 行 SQL 编辑与滚动流畅度** | 合成 `fixtures/m2/bench_10k.sql`（含 MySQL/PG 混合语句、长注释、美元引号、中文字符串），连续快速键入与 60 Hz 滚动 30 s | 键入响应延迟 `P95 ≤ 16 ms`，无 `> 100 ms` 主线程卡顿；增量高亮耗时 `P95 ≤ 40 ms` | 超过 `5,000` 行即切为可视窗口词法高亮（复用 Rust/Swift 轻量词法扫描），大文件零卡顿 |
| **中文 IME 与撤销栈（`UndoManager`）** | 系统中文拼音输入法在字符串字面量与注释内连续组合选词、取消候选、`⌘Z` / `⇧⌘Z` 撤销重做 20 次 | 候选选词零跳动、零截断；高亮渲染绝不插入虚假 `Undo` 步骤；组合态按 `⌘Return` / `Return` 零误执行 | 若 `setRenderingAttributes` 在某 macOS 版本与 IME `markedRange` 冲突，高亮阶段显式跳过 `markedRange` 区间 |
| **语法畸形与异常降级** | 未闭合 `$$`、嵌套 `/*`、乱码 SQL 连续输入 | 零崩溃、零主线程挂起，自动回退纯文本保持完整编辑能力 | 捕获解析异常并熔断至纯文本模式，用户重新合法化文本后自动恢复 |

---

### 3.2 子方案 B：本地 SQLite 单写存储与 `V001` 不可变迁移（`M2-01`）

#### 3.2.1 依赖与边界守卫

- 在 `engine/Cargo.toml` 锁定引入 `rusqlite = { version = "0.44", features = ["bundled"] }`（静态内嵌 SQLite `3.54+`，零宿主机系统库漂移且规避 `RUSTSEC-2026-0459`），仅由 `engine/crates/runtime/Cargo.toml` 依赖。
- **边界自检**：`scripts/check-boundaries.sh` 已将 `rusqlite` 列入 `tableray-domain` 禁止传递依赖名单；同时验证 `cargo-deny` 许可（`rusqlite` 为 MIT，内嵌 SQLite 为 Public Domain / MIT；如触发 `Unlicense` 需在 `engine/deny.toml` 核准并登记 `third-party-licenses.md`）。

#### 3.2.2 单写执行器与文件系统权限

在 `engine/crates/runtime/src/storage/` 落地单写持久化内核：

```text
engine/crates/runtime/
├── migrations/
│   └── V001__init.sql        # 不可变初始迁移（涵盖 blueprint.md §10 全部 9 张表与索引）
└── src/storage/
    ├── mod.rs                # LocalStore 公开门面（所有写操作收敛至单一 mpsc + 专用阻塞线程）
    ├── migration.rs          # PRAGMA user_version 检查、升级前原子备份、降级拒写、checksum 校验
    ├── profiles.rs           # connection_profiles CRUD、config_revision 判定
    ├── layouts.rs            # workspace_layouts 读写（仅布局/几何/标签引用，绝不存凭据）
    ├── history.rs            # query_history 写入与查询（强制校验 SafetyProfile 门控）
    └── verifications.rs      # verification_items 持久化与查询（支撑 M2 手写 SQL 断线与 M3 门控）
```

- **单写模型**：启动时打开 `<data_dir>/tableray.db`（目录 `0700`、DB 与 WAL/SHM 及备份文件 `0600`），立即执行：
  ```sql
  PRAGMA journal_mode = WAL;
  PRAGMA foreign_keys = ON;
  PRAGMA synchronous = NORMAL;
  PRAGMA busy_timeout = 5000;
  ```
  所有读写请求经专用单线程 `StorageActor`（`std::thread::spawn` + `tokio::sync::oneshot` 回复）串行化，**绝不在 Tokio 异步工作线程直接跑阻塞 SQLite I/O，也绝不跨越 `.await` 持锁**。
- **不可变迁移与降级保护（`blueprint.md §10` / `dev-landing.md §5.5`）**：
  - `CURRENT_SCHEMA_VERSION = 1`；
  - 打开库时读取 `PRAGMA user_version`：
    - 若 `db_version > CURRENT_SCHEMA_VERSION`：立即返回 `EngineError(Protocol, "本地数据格式版本高于当前 TableRay 版本，已拒绝写入以防数据损坏", safe_to_retry = false)`，**严禁执行任何写操作**；
    - 若 `db_version > 0 && db_version < CURRENT_SCHEMA_VERSION`：先原子拷贝并 `fsync` 备份文件 `tableray.db.bak-v<old>-<utc_ts>`（权限 `0600`），再在单一 SQLite 事务内按序执行增量迁移、`PRAGMA user_version = <new>` 并写入 `format_migrations`（记录 `schema_version`、`applied_at`、`backup_uri`、`checksum`）；
    - 若 `db_version == 0`（首次建库）：在事务内执行 `V001__init.sql`、置 `user_version = 1` 并写入 `format_migrations`。

#### 3.2.3 `V001__init.sql` 9 表契约核对（对齐 `blueprint.md §10`）

| 表名 | 主键格式 | M2 读写职责 | 关键索引与 JSON 契约 |
|---|---|---|---|
| `connection_profiles` | `conn_<ULID>` | M2 完整读写 | 含 `environment_tag_json`、`safety_profile`、`dialect`、`tls_policy_json`、`ssh_policy_json`（M2 存 `{"schema_v":1,"mode":"none"}`）、`credential_ref`、`config_revision`、`updated_at`（UTC RFC 3339） |
| `workspace_layouts` | `ws_<ULID>` | M2 完整读写 | 按 `connection_id` 唯一索引；仅存窗口几何、侧栏宽度、已打开文档路径/对象引用与列宽，**绝不存凭据/事务/待重放 SQL** |
| `query_history` | `hist_<ULID>` | M2 完整读写 | 索引 `(connection_id, executed_at DESC)`；仅当 `SafetyProfile::Standard` 时落盘，`Protected` 与 `ReadOnlyGuard` 默认拒绝落盘 |
| `verification_items` | `verif_<ULID>` | M2 写入与消警（库级） | 索引 `(status, scope_kind)`；M2 在手写 SQL 断线进入 `UnknownAfterDisconnect` 时落盘 `source_kind='query_run', scope_kind='database', status='open'` |
| `format_migrations` | `schema_version` | M2 完整读写 | 记录 `applied_at`、`backup_uri`、`checksum`（SHA-256） |
| `schema_snapshots` / `change_plans` / `task_jobs` / `execution_receipts` | 带语义前缀 ULID | M2 建表就位，M3–M5 直接复用零改 `V001` | 严格按 `blueprint.md §10` 定义列与外键约束，保持 `V001__init.sql` 永久不可变 |

---

### 3.3 子方案 C：连接与环境治理、能力矩阵与 Keychain 桥接（`M2-02` + `M2-03`）

#### 3.3.1 `tableray-domain` 连接配置与能力模型

在 `engine/crates/domain/src/` 新增 `connection.rs` 与 `capability.rs`（保持 100% 纯无 I/O）：

- **`EnvironmentTag`**：`{ name: String, symbol_name: String, color_token: SemanticColorToken }`（`Blue | Teal | Orange | Red | Purple | Gray`）。内置 `Dev`（`Standard`）、`Test`（`Standard`）、`Staging`（`Protected`）、`Prod`（`Protected`）四套模板；**代码内严禁按 `name` 字符串判断安全策略**，安全行为 100% 由正交的 `SafetyProfile` 驱动。
- **`ConnectionProfile` 与 `config_revision` 分级规则（`blueprint.md §4.1`）**：
  - 身份/通道/安全字段：`dialect`、`host`、`port`、`username`、`default_database`、`timezone_policy`、`tls_policy`、`ssh_policy`、`credential_ref`、`safety_profile` → 任一变更时 `config_revision += 1`（并触发失效回调/刷新元数据快照）；
  - 展示字段：`name`、`group_name`、`environment_tag` → 变更时 **`config_revision` 保持不变**，不打断当前窗口会话与查询流。
- **`CapabilityMatrix`（五态契约）**：
  - 针对每个能力域（`browse_data`、`execute_query`、`row_edit`、`single_table_ddl`、`cross_env_compare`、`export_data`、`import_data`）分别返回 `CapabilityLevel`（`Unavailable { reason } | ReadOnly | PlanOnly | Executable | Verifiable`），附加 `server_version_raw`、`baseline_verified: bool`（仅 `MySQL 8.4.x` 与 `PostgreSQL 17.x` 为 `true`，其余显式标注 `未验证`）与 `account_context`；
  - 当 `SafetyProfile == ReadOnlyGuard` 时，由 `tableray-runtime` 强制将所有写类能力封顶于 `ReadOnly` / `PlanOnly`（即使数据库账号本身拥有写权限），并附清晰说明。
- **连通性测试五类归因（`test_connection`）**：
  - 复用 `DatabaseDriver::connect` 建立短暂探测连接并立即关闭，精准返回五类诊断分类：`Network`（不可达/超时）、`TlsVerification`（证书链或主机名不匹配，零静默降级）、`SshHostKey`（预留 M4）、`Auth`（账号/密码/认证插件失败）、`Permission`（连接成功但无默认库访问权限），附带 `server_version`、`tls_active`、`session_tz`、`account_context` 与面向用户的 `next_action`。
- **无密码清单导入导出（`export_profiles_sanitized` / `import_profiles_sanitized`）**：
  - 导出为带 `format_version: 1` 的 UTF-8 JSON，**数据结构层面不包含 `password` 与 `credential_ref` 字段**；导入时为每条配置分配新 `ConnectionId`、`config_revision = 1` 并标记 `needs_credential = true`，提醒用户按需补录 Keychain 密码。

#### 3.3.2 macOS `KeychainStore` 与连接中心 UI（`M2-03`）

- **`Services/KeychainStore.swift`**：
  - 使用 `AppEnvironment.keychainService`（`Debug` / `Beta` / `Release` 三渠道物理隔离，如 `com.tableray.app.debug` / `.beta` / 正式 ID）读写 `kSecClassGenericPassword`，账户键严格绑定 `credential_ref`（如 `cred_<connection_id>`）；
  - 严禁读取或遍历非 TableRay Service 下的系统 Keychain 条目；单元测试使用内存 `MockKeychainStore` 隔离验证，实机验收仅写入/删除临时测试连接对应的 `Debug` service 条目并在结束后清理；
  - 每次握手从 `KeychainStore` 按需取密码传入 `EngineClient`，Rust 侧立即包装为 `EphemeralCredential` 并在握手结束/报错后 `zeroize` 擦除。
- **欢迎首屏与 `ConnectionCenter/` UI（对齐 `DESIGN.md §5.1`）**：
  - 无连接首次启动呈现 `Image("TableRayArtwork")`（经 `AppAssets` 从 `Bundle.main` 读取）+ 中英文官方标语 + 四入口：「新建连接（默认焦点）」「打开本地 SQL 文件」「导入无密码连接清单」「进入合成演示数据」，100% 离线可用；
  - 连接中心左侧分组树 + 右侧表单：支持 MySQL 8.4 / PostgreSQL 17 切换（自动切换默认端口 `3306` / `5432`）、`EnvironmentTag` 模板与自定义、正交 `SafetyProfile` 三档说明、四档 TLS 策略（远程默认 `VerifyFull`，支持 `NSOpenPanel` 选择自定义 CA PEM；远程切 `Disabled` 须显式确认并在徽标常驻「明文传输」警示；`RequiredNoVerify` 常驻「证书未校验」警示）、显式时区策略与「测试连接」诊断卡片。

---

### 3.4 子方案 D：双引擎元数据延迟采集、对象树与稳定键分页浏览（`M2-04` + `M2-05`）

#### 3.4.1 `DriverSession` 元数据与稳定键浏览 SPI 扩展

在 `tableray-domain/src/spi.rs` 增量扩展结构化元数据与分页契约（保持零 `tokio` 纯契约）：

```rust
pub struct DatabaseEntry {
    pub name: String,
    pub is_system: bool,
    pub accessible: bool,
}

pub struct SchemaNamespaceEntry {
    pub name: String,
    pub is_system: bool,
    pub is_default: bool,
}

pub struct ObjectSummary {
    pub identity: ObjectIdentity,
    pub estimated_rows: Option<u64>,
    pub comment: Option<String>,
    pub is_accessible: bool,
}

pub struct TableKeyInfo {
    pub primary_key_columns: Vec<String>,
    pub columns: Vec<ColumnMeta>,
    pub is_partitioned_parent: bool,
    pub is_foreign_table: bool,
}

pub enum FilterOperator {
    Eq, NotEq, Lt, Lte, Gt, Gte, Like, ILike, IsNull, IsNotNull,
}

pub struct FilterCondition {
    pub column_name: String,
    pub operator: FilterOperator,
    pub value: Option<TypedValue>,
}

pub struct SortSpec {
    pub column_name: String,
    pub ascending: bool,
}

pub struct BrowseSpec {
    pub target: ObjectIdentity,
    pub filters: Vec<FilterCondition>,
    pub sorts: Vec<SortSpec>,
    pub page_size: u32,          // 默认 200，上限 1,000（流式按 512 切批）
    pub page_offset: u64,        // 支持快速跳页；若存在稳定主键则优先支持 keyset 游标并附稳定排序
    pub cursor_pk_values: Option<Vec<NamedTypedValue>>,
}

pub enum PaginationStability {
    StablePrimaryKey { pk_columns: Vec<String> },
    UnstableNoPrimaryKey { notice: String },
}
```

#### 3.4.2 双引擎元数据延迟采集实现（严禁启动全库遍历）

- **专用 `Metadata` 会话**：每个已连接工作窗口维护 1 条独立 `SessionPurpose::Metadata` 物理会话（与 `Browse`、`Query` 物理隔离），执行全部对象树与能力查询，绝不阻塞正在跑查询的 `Query` 会话。
- **MySQL 8.4（`tableray-mysql`）**：
  - `list_databases`：`SHOW DATABASES`（标记 `mysql` / `information_schema` / `performance_schema` / `sys` 为 `is_system = true`）；
  - `list_schemas`：返回空数组（MySQL 无独立 `Schema Namespace`）；
  - `list_objects(database, None)`：参数化查询 `information_schema.TABLES WHERE TABLE_SCHEMA = ?` 返回表与视图清单；若目标库无权限（MySQL `1044` / `1142`）返回 `EngineError(Permission)`，绝不伪装为空数组；
  - `describe_table_keys`：联合 `information_schema.COLUMNS` 与 `information_schema.KEY_COLUMN_USAGE`（`CONSTRAINT_NAME = 'PRIMARY'` 按 `ORDINAL_POSITION` 排序）精确提取主键列与列元数据；
  - `inspect_capabilities`：读取 `SELECT VERSION(), CURRENT_USER(), @@SESSION.transaction_read_only` 并解析 `8.4.` 基线标记，检查当前库/表级 `SHOW GRANTS` 能力。
- **PostgreSQL 17（`tableray-postgres`）**：
  - `list_databases`：查询 `pg_catalog.pg_database WHERE NOT datistemplate` 并附带 `has_database_privilege(datname, 'CONNECT')` 标记 `accessible`；
  - `list_schemas(database)`：在指向目标库的 `Metadata` 会话中查询 `pg_catalog.pg_namespace`，折叠 `pg_catalog` / `information_schema` / `pg_toast*` 为系统分组，读取 `current_schemas(false)` 标出默认 Schema（如 `public`）；
  - `list_objects(database, Some(schema))`：查询 `pg_catalog.pg_class c JOIN pg_catalog.pg_namespace n`（过滤 `relkind IN ('r','p','v','m','f')`），并用 `has_table_privilege(c.oid, 'SELECT')` 显式标记 `is_accessible`，权限不足时呈现专属锁定态与提示，绝不混同空表；
  - `describe_table_keys`：经 `pg_index (indisprimary)` + `pg_attribute` + `format_type()` 精确提取主键列序、识别分区父表（`relkind = 'p'`）与外部表（`relkind = 'f'`）；
  - `inspect_capabilities`：读取 `SHOW server_version`、`current_user`、`SHOW default_transaction_read_only`，校验 `17.` 首发基线。

#### 3.4.3 稳定键分页（`BrowseSpec`）与无损精确复制

- **参数化安全 SQL 构造（`tableray-runtime::grid::browse` + 驱动参数绑定）**：
  - 全部标识符先过 `validate_sql_identifier` 并按方言转义（MySQL 反引号 `` ` `` / PG 双引号 `"`）；
  - 全部筛选值均以参数化占位符绑定（MySQL `?` / PG `$1, $2...`），**绝不字符串拼接用户输入值**；
  - **稳定排序与决胜主键**：在用户指定的 `sorts` 末尾自动去重追加 `primary_key_columns` 作为最终 `ORDER BY` 决胜项；
    - 当 `sorts` 为空或与主键方向一致且提供 `cursor_pk_values` 时，生成严格元组比较 `WHERE (pk1, pk2) > ($1, $2)` 实现毫秒级深分页；
    - 若目标表无主键，返回 `PaginationStability::UnstableNoPrimaryKey`，界面在筛选条下方展示轻量提示「当前表无主键，翻页期间如有并发写入可能导致行重复或遗漏」。
  - **1 行多读探测下一页**：查询时请求 `page_size + 1` 行，若返回第 `page_size + 1` 行则裁掉并置 `has_next = true`，避免在百万行大表上自动执行昂贵的 `SELECT COUNT(*)` 拖慢翻页。
- **精确复制契约（`T01` 核心验收点）**：
  - 网格按 `⌘C` 或检查器点击「复制原值」时：若单元格为 `Unloaded { byte_len, preview }`，先经 `fetch_cell_full_value` 按 `RowIdentity` 拉取完整原始 `TypedValue`，再把无损原始文本（`UInt64` 完整十进制、`Decimal.raw` 保留尾零、`Temporal.raw` 保留微秒与原始字面、多行 UTF-8 JSON 原文、`EmptyString` 空串、`NULL` 可选配置）写入剪贴板，**绝不复制带省略号的截断预览**。

#### 3.4.4 多标签工作区与 `NSOutlineView` 对象树（`M2-05`）

- **单连接窗口 + 同窗单表唯一标签（`blueprint.md §9.1`）**：
  - 将 `WorkspaceStore` 演进为多标签模型：`tabs: [WorkspaceTab]`，包含 `TableTab(ObjectIdentity, TableTabState)` 与 `SqlTab(SqlTabId, SqlTabState)`；
  - 打开任意表时按完整 `ObjectIdentity`（含 `connection_id`、`config_revision`、`database`、`schema`、`object_name`）查重：
    - 若属于**当前窗口连接**且已存在该表标签 → 直接聚焦已有标签，100% 保留其筛选条件、排序、列宽、滚动位置与 `RowIdentity`；
    - 若属于**其他连接/环境**（如在「开发」窗按 `⌘K` 选中「测试 · sales · orders」）→ 由 `AppCoordinator` 聚焦或新建「测试」连接对应的独立工作窗口并打开该表，杜绝跨环境串窗。
  - **右侧行检查器与焦点守恒延续 M1 铁律**：切换标签或关闭检查器后焦点精准回到原表原单元格。
- **`ObjectBrowser/`（AppKit `NSOutlineView`）**：
  - 默认宽 `224 pt`（可拖动/折叠），顶部提供本地快速过滤框；
  - 节点结构：收藏（本机持久化）→ 最近对象 → 当前数据库（MySQL：`库 → 表/视图`；PG：`库 → 默认 Schema → 表/视图`，其他 Schema 折叠，其他数据库仅列库名按需展开加载）；
  - 展开其他 PG 数据库时仅在该库按需建立/切换轻量 `Metadata` 查询，绝不污染已打开 SQL 标签的当前库上下文。

---

### 3.5 子方案 E：纯 Rust 双引擎 SQL 词法切分、多结果集与四态事务追踪（`M2-06` + `M2-07`）

#### 3.5.1 确定性双引擎 SQL 词法切分器（`tableray-domain::sql_lexer`）

纯无 I/O 状态机，零外部依赖，直接放在 `tableray-domain` 中供 `runtime`、单测及后续 `ScriptRun` 复用：

- **输入**：`(dialect: Dialect, sql: &str, scope: ExecScope)`，其中 `ExecScope` 为：
  - `Selection { start_byte: usize, end_byte: usize }`
  - `CurrentStatement { cursor_byte: usize }`
  - `AllStatements`
- **双引擎词法精确规则**：
  - **共用**：单引号字符串（`''` 转义）、双引号标识符（`""` 转义）、行注释 `-- ...`（MySQL 要求 `--` 后跟空白或控制符）、普通块注释 `/* ... */`、UTF-8 多字节字符精确字节偏移与 `(line, col)` 计算（1-based）；
  - **MySQL 8.4 专有**：反引号标识符（`` `...` `` 与 `` `` `` 转义）、`#` 行注释、默认字符串反斜杠转义（`\'`、`\\`）、条件注释 `/*!50000 ... */`；检测客户端专有 `DELIMITER` 指令时明确返回 `EngineError(Protocol, "暂不支持 DELIMITER 客户端元命令，请手动框选单条语句执行")`；
  - **PostgreSQL 17 专有**：标准字符串（默认不把 `\` 当转义）与 `E'...'` / `e'...'` 扩展转义字符串、**美元引号字面量**（`$$...$$` 与 `$tag$...$tag$`，精准匹配闭合标签，内部 `;` 不拆分）、**任意层级嵌套块注释**（`/* outer /* inner */ still comment */`）；检测 `psql` 元命令（如行首 `\dt`、`\d`、`\c`、`\q`、`\i`、`\!`）时明确返回 `EngineError(Protocol, "检测到 psql 专有元命令，TableRay 仅执行标准 SQL")`；
  - **边界不可确认停拆原则（`blueprint.md §5.2`）**：遇到未闭合引号、未闭合美元引号或未闭合嵌套注释时，立即停止自动拆分并返回 `EngineError(Syntax)`，指出未闭合起始 `(line, col)` 并提示用户修复或手动选区。
- **光标当前语句判定（`CurrentStatement`）**：
  - 先将整篇文本切分为 `Vec<SqlStatementSpan { text, start_byte, end_byte, start_line, start_col, end_line, end_col }>`；
  - 若光标落在某条语句内部或紧贴其末尾分号前，唯一选中该语句；若光标位于两条语句间的纯空白/注释处，按确定性规则（优先向前紧邻非空语句；全空白则提示无可执行语句）返回，并在编辑器内支持轻微高亮当前待执行语句范围。

#### 3.5.2 多结果集、部分失败保留与服务端警告（`M2-07`）

扩展 `TypedBatch` / `RunEvent` 与 `DriverSession` 执行契约，打通 M1 单结果集到 M2 多结果集：

- **批次归属扩展**：在 `TypedBatch` 增补 `result_set_index: u32`（默认 `0`，完全向后兼容 M1 单结果集逻辑），并在 `StreamFinishSummary` 增补：
  ```rust
  pub struct ResultSetMeta {
      pub result_set_index: u32,
      pub statement_index: u32,
      pub statement_start_line: u32,
      pub statement_start_col: u32,
      pub rows_affected: Option<u64>,
      pub row_count: u64,
      pub truncated: bool,
      pub warnings: Vec<ServerWarning>,
  }
  ```
- **零行结果集**：即使查询返回 0 行（或存储过程某结果集为 0 行），驱动必发出一批携带完整 `columns`、`rows: []`、`is_last: true` 的 `TypedBatch`，保证网格呈现完整列头与 `表为空（0 行）`。
- **多结果集与部分失败保留（`blueprint.md §5.2` / `§14 M2` 验收 #2）**：
  - **MySQL 8.4**：在 `execute_streaming` 中循环消费 `while !query_result.is_empty()` 的每个结果集（支持存储过程 `CALL multi_rs_proc()` 返回多个结果集，及选区多条语句按序执行），每完成一个结果集递增 `result_set_index` 并附带 `SHOW WARNINGS`（当 `warning_count > 0` 时仅在非流中采集）；若第 `k` 个结果集或第 `k` 条语句报错，**不丢弃前 `0..k-1` 个已送达结果集**，同时在 `RunEvent(Failed)` 与 `EngineError` 中附带 `result_set_index = k` 及精确 `(line, col)` 位置；
  - **PostgreSQL 17**：选区内含多条语句时经 `sql_lexer` 拆分为单条语句，按序走 **Extended Query 协议**（`prepare` + `query_raw`）逐条执行并递增 `result_set_index`；仅对不支持 Extended Query 的管理命令白名单（如不带参数的特定维护指令）显式降级 Simple Query 并标注类型提示；若第 `k` 条语句报错，保留前 `k-1` 个已完成结果集并标明失败语句精确 `(line, col)`，同时将 `TransactionState` 精确同步为 `InTransactionAborted`（若位于显式事务中）。

#### 3.5.3 四态 `TransactionState` 精确追踪、显式提交/回滚与断线语义

1. **真实协议级事务状态追踪**：
   - **PostgreSQL 17**：在 `PostgresSession` 中，除成功/报错后追踪 `BEGIN` / `COMMIT` / `ROLLBACK` / `ROLLBACK TO SAVEPOINT` 与 `SQLSTATE 25P02` 外，通过 `tx_state` 严格区分四态：
     - `AutoCommit`：常规自动提交；
     - `InTransaction`：显式开启事务且尚未报错；
     - `InTransactionAborted`：显式事务内任一语句报错（或服务端报 `25P02`），进入此态后后续任何非 `ROLLBACK` / `ROLLBACK TO SAVEPOINT` 语句都会被 PG 拒绝；UI 顶部常驻高对比警示横幅「当前查询会话事务已中止（需先回滚才能继续执行）」+ 一键「回滚事务」按钮；
     - `Unknown`：无法确认事务态。
   - **MySQL 8.4**：在 `MySqlSession` 中，每条语句执行结束读取 `conn.status_flags().contains(StatusFlags::SERVER_STATUS_IN_TRANS)`（由 MySQL 协议 OK/EOF 包实时携带，零额外网络往返！），精准映射 `AutoCommit` / `InTransaction`（含 `BEGIN`、`START TRANSACTION`、`SET autocommit = 0` 与 DDL 隐式提交后自动回落 `AutoCommit`）。
   - **会话上下文隔离**：
     - MySQL 执行 `USE <db>` 后刷新并返回该 `Query` 会话的 `current_database`（仅更新当前 SQL 标签顶部上下文，不改变侧栏与其他标签）；
     - PostgreSQL 执行 `SET search_path` 后刷新并返回该 `Query` 会话的 `current_search_path`（仅作用于本标签）；用户在 SQL 标签下拉框切换 PG 数据库时，若处于 `InTransaction` / `InTransactionAborted` 先弹出关闭/切换事务保护窗，确认回滚后再以新 `database` 重建该标签的 `Query` 会话。
2. **显式 `commit_tx` / `rollback_tx` 契约**：
   - `CoreEngineFacade` 与 `tableray-ffi` 暴露 `commit_tx(session_id)` 与 `rollback_tx(session_id)`，在当前 `Query` 会话串行执行 `COMMIT` / `ROLLBACK` 并返回更新后的 `TransactionState`；严禁将其他表标签的图形状态混入此事务。
3. **服务端超时断线 vs 写前/执行中断线待核实（`blueprint.md §5.2`, `ADR-0002`）**：
   - **空闲超时断线**：检测到空闲会话被服务端断开时，**绝不自动重连掩盖**，置会话为 `Disconnected(TransactionLost)` 并提示「原连接已断开，未提交事务通常已被服务端回滚，请核实后手动重连」；
   - **执行中断线未知终态**：若 `QueryRun` 在发送语句后、收到服务端终态前遭遇网络断线（且语句非可确定纯只读，或处于 `InTransaction`），状态转入 `RunState::UnknownAfterDisconnect`，同时由 `tableray-runtime` 向 SQLite `verification_items` 持久化一条 `Database` 级记录（`source_kind = 'query_run'`、`scope_kind = 'database'`、`status = 'open'`），点亮窗口顶部常驻待核实横幅与菜单栏 `TableRayAttentionTemplate`（优先级最高），提供「查看 SQL 上下文并记录原因后手动消警」入口（重启应用后仍保持提醒，永不自动重放）。

---

### 3.6 子方案 F：UniFFI v1 增量契约与 macOS SQL 编辑器/工作区 UI（`M2-08`）

#### 3.6.1 `tableray-ffi` 新增接口清单（保持 `tableray_ffi_v1` 兼容）

| 领域 | 新增 UniFFI 方法 | 摘要与约束 |
|---|---|---|
| **连接配置与存储** | `list_profiles` / `save_profile` / `delete_profile` / `test_connection` / `export_profiles_sanitized` / `import_profiles_sanitized` | 全部读写走 `runtime::storage` 单写通道；凭据仅单次传入 `test_connection` / `open_session` 并 `zeroize` |
| **工作区与历史** | `load_workspace_layout` / `save_workspace_layout` / `list_query_history` | 仅存布局引用；`query_history` 受 `SafetyProfile` 门控 |
| **元数据与能力** | `inspect_capabilities` / `list_databases` / `list_schemas` / `list_objects` / `describe_table_keys` | 经独立 `Metadata` 会话执行；权限不足返回 `FfiErrorCategory::Permission` |
| **稳定键分页浏览** | `browse_table(session_id, spec)` | 返回 `FfiBrowseResult`（含 `run_handle`、`stability`、`has_next`、`pk_columns`） |
| **SQL 执行与事务** | `start_sql_query(session_id, full_sql, exec_scope, row_cap)` / `commit_tx(session_id)` / `rollback_tx(session_id)` / `session_status(session_id)` | 经 `sql_lexer` 切分；`FfiRunEvent` 增补 `tx_state`、`result_set_index`、`warnings`、`error_location` |
| **待核实项（M2 库级）** | `list_open_verifications` / `clear_verification_manually(verification_id, reason)` | 驱动窗口顶部库级待核实横幅与菜单栏 `Attention` 状态 |

- 每次变更接口后必执行 `./scripts/gen-bindings.sh` 刷新 `Packages/TableRayBridge/Sources/TableRayBridge/Generated/` 并保证 `./scripts/gen-bindings.sh --check` 零漂移。

#### 3.6.2 `SqlEditor/` 交互与关闭保护设计（对齐 `DESIGN.md §4–§6`）

- **布局与焦点**：
  - 上半区为基于 `S6` 的 TextKit 2 SQL 编辑器（SF Mono 等宽字体、独立字号偏好、行号沟槽、当前语句微弱边界高亮、中文 IME 完全兼容）；
  - 下半区为结果面板（支持多结果集切换 Tab：`结果 1` / `结果 2` / `消息与警告`），直接复用 `DataGrid/GridTableViewRepresentable` 与右侧 `RowInspectorView`（`Space` / `Esc` 焦点闭环一致）；
  - 编辑器顶部迷你条：当前标签目标环境 + 库 + Schema（PG 可切库触发事务检查）、主动作按钮「运行 (`⌘Return`)」（`Protected` 档位常驻盾牌警示、`ReadOnlyGuard` 常驻只读锁标识）、运行中切换为「停止 (`⌘.`)」、活动事务 / PG 中止态徽标与快捷「提交 / 回滚」按钮。
- **快捷键与关闭保护铁律（`DESIGN.md §6.1–§6.2`）**：
  - `⌘T`：新建独立 SQL 标签（打开独立 `Query` 会话，绝不继承其他标签事务）；
  - `⌘Return`：优先执行明确选区，否则执行光标所在唯一可识别当前语句（中文 IME 组合态拦截不执行）；
  - `⌘S`：**仅保存当前 SQL 标签到本地 `.sql` 文件**（通过 `NSSavePanel` 授权，若已绑定本地文件路径则直接原子覆写），`no_cmd_s_for_db_commit` SwiftLint 规则继续 CI 阻断；
  - 关闭 SQL 标签 / 关闭窗口 / `applicationShouldTerminate` 退出应用时：
    - 若存在 `InTransaction` 或 `InTransactionAborted` 会话 → 强制弹窗 `回滚并关闭` / `取消关闭`（**绝不提供静默提交**）；
    - 若存在未保存本地修改的 SQL 文本 → 弹出 `保存为文件` / `不保存关闭` / `取消`。

---

### 3.7 子方案 G：`fixtures/m2/` 双库夹具与无界面双库验收（`M2-09`）

新建 `fixtures/m2/`（不修改 `fixtures/m0/` 与 `fixtures/m1/`）：
- **MySQL 8.4.4**：
  - 双环境库 `sales_dev` 与 `sales_test` 均含同名 `orders` 表（含 `BIGINT UNSIGNED` 边界 `18446744073709551615`、`DECIMAL(20,6)`、`DATETIME(6)`、多行中文 JSON `> 8 KiB`、`NULL` 与空串 `''`）、无主键日志表 `audit_logs_no_pk`、空表 `empty_invoices`、受限表 `restricted_payroll`（`tableray_ro` 无权限）；
  - 多结果集存储过程 `sp_multi_ok()`（返回 2 个结果集，含 1 个零行结果集）与部分失败存储过程 `sp_multi_partial_fail()`（第 1 个结果集成功返回 3 行，第 2 个结果集触发 `SIGNAL SQLSTATE '45000'` 报错）。
- **PostgreSQL 17.2**：
  - 双 Schema 同名表：`public.orders` 与 `audit.orders`（加 `sales_dev` / `sales_test` 双库验证跨库切换与三层命名空间消歧），含 `NUMERIC(20,6)`、`TIMESTAMPTZ(6)`、`TIMESTAMP(6)`、`UUID`、`JSONB`（多行中文 `> 8 KiB`）、`BYTEA`、无主键表 `audit_logs_no_pk`、空表 `empty_invoices`、受限表 `restricted_payroll`；
  - 多语句测试样例覆盖 `$$...$$` 函数体、嵌套 `/* /* ... */ */` 注释、显式事务内报错触发 `InTransactionAborted (25P02)` 及 `ROLLBACK` 后恢复执行。

---

## 4. 分步实施计划（开发卡拆解）

按 [AGENTS.md](../AGENTS.md)「每次聚焦单张开发卡」原则，将 M2（`S6` + `T01` + `T03`）拆分为 **11 张微任务卡**，总参考工时 `96～144 h`（严格落入 `dev-landing.md §13.1` 的 `90～150 h` 预算区间）：

| 卡号 | 映射需求 | 核心交付物 | 前置依赖 | 可执行环境 | 参考工时 | 验收证据 |
|---|---|---|---|---|---:|---|
| **M2-00** | **尖刺 `S6`** | TextKit 2 `NSTextView` + 中文 IME + 后台 Tree-sitter 高亮原型与 `10,000` 行 SQL 基准测试；核验语法包许可证更新 `docs/ops/third-party-licenses.md`；产出 `docs/adr/0010-textkit2-sql-editor-and-treesitter-highlighting.md` | M1 已验收 | Apple Silicon macOS 15+ | 8～12 h | 10,000 行编辑 `P95 ≤ 16 ms`、增量高亮 `≤ 40 ms`、IME 选词与 `UndoManager` 零异常、畸形语法平滑降级、零 GPL/AGPL |
| **M2-01** | 存储地基 | 引入 `rusqlite 0.33 (bundled)`；落地 `engine/crates/runtime/migrations/V001__init.sql`（9 张表）、`runtime::storage` 单写通道（WAL、`0600` 权限、ULID、RFC 3339）、升级前自动备份与高版本拒写保护；顺带清理 `RUSTSEC-2026-0385` 豁免（若 `ctutils` 升级无阻断） | M1 已验收 | Linux / macOS | 8～12 h | `./scripts/check.sh --engine-only` 全绿（`domain` 零 `rusqlite` 违例、`cargo-deny` 通过）；单测覆盖 9 表建库、单写并发、高版本拒写、备份与 checksum 校验 |
| **M2-02** | `T01a` 连接治理引擎 | `domain::connection` / `domain::capability`、`runtime::connection`（`ConnectionProfile` CRUD、`config_revision` 分级递增、`SafetyProfile` 门控、`test_connection` 五类归因、`inspect_capabilities` 双库探测、`export/import_profiles_sanitized` 无密码清单）+ UniFFI 绑定刷新 | M2-01 | Linux / macOS + Docker | 10～14 h | Rust 单测验证展示字段不增修订号/身份字段递增修订号、无密码导出零凭据；`test-dbs.sh` 验证双库 5 类连通诊断与五态能力矩阵（含 `ReadOnlyGuard` 封顶） |
| **M2-03** | `T01b` Keychain 与连接中心 UI | `Services/KeychainStore.swift`（三渠道隔离 Service 名 + 内存 Mock 单测）、欢迎首屏（`TableRayArtwork` + 4 离线入口）、`ConnectionCenter/` 分组与连接配置表单（`EnvironmentTag`、正交 `SafetyProfile`、四档 TLS + 自定义 CA 选择器、测试连接诊断、无密码导入导出） | M2-02 | Apple Silicon macOS 15+ | 10～15 h | `swift test` 覆盖 Keychain 隔离与表单状态机；`swiftlint --strict` 0 违例；实机可创建/测试/保存/导入导出 MySQL 8.4 与 PG 17 连接配置 |
| **M2-04** | `T01c` 双引擎元数据延迟采集与稳定键分页 | 扩展 `DriverSession` 与 `tableray-mysql`/`tableray-postgres` 元数据接口（`list_databases` / `list_schemas` / `list_objects` / `describe_table_keys`）及 `runtime::grid::browse`（`BrowseSpec` 参数化筛选/多列排序/主键决胜分页/无主键提示）+ `fixtures/m2/` + UniFFI 刷新 | M2-02 | Linux / macOS + Docker | 12～18 h | `test-dbs.sh` 验证 MySQL 2 层与 PG 3 层延迟采集、权限不足与空表严格区分、稳定键深分页无漏行/重行、无主键表返回 `UnstableNoPrimaryKey` |
| **M2-05** | `T01d` 对象树、多标签工作区与分页网格 UI | `ObjectBrowser/`（AppKit `NSOutlineView` 延迟加载、收藏/最近/当前库过滤）、多窗口跨环境路由、`WorkspaceStore` 同窗单表唯一标签与上下文保留（筛选/排序/列宽/`RowIdentity`）、`DataGrid` 筛选排序条 + 分页控件 + `Unloaded` 先拉全值无损复制、布局持久化 | M2-03, M2-04 | Apple Silicon macOS 15+ + Docker | 12～18 h | 实机验证双库同名表（含 PG `public.orders` / `audit.orders`）10 次交替定位零误选；大整数/`NUMERIC`/多行中文 JSON 复制逐字一致；同窗重复开表聚焦唯一标签保留筛选 |
| **M2-06** | `T03a` 双引擎确定性 SQL 词法切分器 | `tableray-domain::sql_lexer`（纯无 I/O）：选区/光标当前语句切分、UTF-8 `(line, col)` 定位、MySQL 反引号/`#`/转义、PG `$$...$$`/`$tag$`/嵌套 `/* /* */ */`、`DELIMITER` 与 `\dt` 元命令拦截、未闭合边界停拆提示 | M1 已验收 | Linux / macOS | 8～12 h | `cargo test -p tableray-domain` 覆盖 ≥ 40 个边界用例（含中文多字节、美元引号内分号、三层嵌套注释、未闭合停拆、元命令报错） |
| **M2-07** | `T03b` 多结果集、四态事务追踪与断线库级待核实 | 扩展 `DriverSession`、`tableray-mysql`、`tableray-postgres` 与 `runtime::session`：多结果集 `result_set_index` 流式交付、部分失败保留前 `k-1` 结果与精确 `(line, col)`、服务端警告、MySQL `SERVER_STATUS_IN_TRANS` / PG `InTransactionAborted` 追踪、`commit_tx`/`rollback_tx`、`USE`/`search_path` 隔离、`TransactionLost` 与执行中断线落盘库级 `VerificationItem` + `query_history` 安全门控 + UniFFI 刷新 | M2-04, M2-06 | Linux / macOS + Docker | 12～18 h | `test-dbs.sh` 通过双库零行/多结果集/第二结果报错保留第一结果、PG 显式事务报错→`InTransactionAborted`→`rollback_tx` 恢复、`Protected` 不落盘查询历史、断线落盘库级待核实项 |
| **M2-08** | `T03c` SQL 编辑器 UI、多结果集与关闭保护 | `SqlEditor/`（落地 `S6` TextKit 2 + 后台 Tree-sitter、行号、选区/当前语句运行 `⌘Return`、取消 `⌘.`、多结果集切换与复用 `DataGrid`+行检查器、点击报错跳定位）、四态事务栏与 PG 中止态一键回滚横幅、库级待核实顶部横幅与手动消警、菜单栏 `Attention` 联动、`⌘S` 仅存本地 `.sql` 文件、活动事务与脏文件关闭/退出保护弹窗、查询历史抽屉 | M2-00, M2-05, M2-07 | Apple Silicon macOS 15+ + Docker | 12～18 h | `swift test` 覆盖命令总线/关闭保护状态机/历史门控；`swiftlint --strict` 0 违例（`no_cmd_s_for_db_commit` 全绿）；实机走通 `T03` 全链路含中文 IME 与关闭保护 |
| **M2-09** | `T01` / `T03` 双库端到端验收归档 | 在 `tableray-acceptance` 固化 `t01` / `t03` 无界面双库套件并接入 `./scripts/test-dbs.sh --all`；完成 Apple Silicon 实机双库完整验收（含三断点宽窄窗、浅/深/高对比度、VoiceOver 与 M1 补录截图）；归档 `docs/acceptance/T01.md` 与 `docs/acceptance/T03.md` | M2-08 | Linux + Docker + Apple Silicon macOS 15+ | 4～6 h | `./scripts/check.sh`、`./scripts/test-dbs.sh --all`、`./scripts/build-macos.sh --release` 与双轨 CI 全绿；三维验收证据完整归档 |
| **M2-10** | 7 天只读自用与 M3 准入复盘 | 连续 7 个开发日使用 Release/Beta 渠道（与 Debug 隔离）完成真实只读查数与分析任务，逐日记录每次切回旧工具的原因、耗时与缺陷；修复 P0/P1 阻断体验问题并归档 `docs/acceptance/M2-dogfooding.md` | M2-09 | Apple Silicon macOS 15+ | 持续 7 天（约 4～8 h 整理与收口） | 7 天退回日志完整、无数据误写/凭据泄露/主线程冻结事故；锁定 M3 启动边界（`D07` 双库故障注入优先） |

### 4.1 跨平台推进节奏建议

- **第一波（并行启动，零阻塞）**：
  - macOS 实机立即推进 **`M2-00`（尖刺 `S6`）**，尽早锁定 TextKit 2 + Tree-sitter 方案并落盘 `ADR-0010`；
  - 引擎侧同步推进 **`M2-01`（SQLite `V001`）** 与 **`M2-06`（纯 Rust 双引擎 SQL 词法切分器）**（两张卡均不依赖 macOS 桌面或 Docker 即可秒级单测验证）。
- **第二波（`T01` 端到端先闭环）**：
  - 按 `M2-02 → M2-04`（引擎）与 `M2-03 → M2-05`（macOS UI）推进，先拿到完整可自用的双引擎连接中心 + 对象树 + 稳定键分页查表版本。
- **第三波（`T03` 合流与 7 天自用）**：
  - 引擎侧落地 `M2-07`（多结果集、四态事务、断线待核实），随后在 `M2-08` 与已通过 `S6` 的 SQL 编辑器合流，完成 `M2-09` 双库验收后立即进入 `M2-10` 7 天只读自用。
- **单卡交付铁律**：每张卡独立短分支开发，交付前必跑 `./scripts/check.sh`（涉及数据库加跑 `./scripts/test-dbs.sh`），并在本文件第 7 节原位登记命令与结果；缺失环境或未测指标如实标为「未验证」。

---

## 5. M2 准出门禁（进入 M3 的 Go / No-Go 清单）

进入 M3（0.3 编辑与导出，首个硬前置卡为 `D07` 双库并发与真实 TCP 断线故障注入）前，以下条目必须全部实测通过：

1. **前置尖刺与存储地基**：
   - [ ] `S6` 实测通过并落盘 `docs/adr/0010-textkit2-sql-editor-and-treesitter-highlighting.md`，10,000 行 SQL 编辑与中文 IME 流畅无卡顿，语法包许可零 GPL/AGPL；
   - [ ] 本地 SQLite `V001__init.sql`（9 表）单写通道、升级前自动备份、高版本程序降级拒写单测全绿，`tableray-domain` 保持 100% 零 `rusqlite` / 零 I/O。
2. **蓝图 §14 M2 四项核心端到端验收**：
   - [ ] **同名表消歧与无损复制（`T01`）**：MySQL 8.4 与 PostgreSQL 17 两环境同名表（含 PG 多 Schema `public.orders` / `audit.orders`）**10 次交替定位零误选**；大整数（`UInt64`）、`DECIMAL`/`NUMERIC`（保留尾零）与超长多行中文 JSON（经 `Unloaded → fetch_cell_full_value`）复制后**逐字一致**；
   - [ ] **多结果集与 PG 事务中止态（`T03`）**：零行结果返回完整列头；多结果集中第二结果报错**保留第一结果与精确 `(line, col)` 错误位置**；PostgreSQL 显式事务内报错后精准进入 `InTransactionAborted`，界面常驻提示且可一键回滚恢复执行；
   - [ ] **三态精确区分与护栏**：无权限（`Permission`）、空表（0 行）与加载失败/断线呈现三种清晰区分的状态；`Protected` 与 `ReadOnlyGuard` 下查询历史默认不落盘；`ReadOnlyGuard` 双库均下发并校验服务端只读会话指令；
   - [ ] **连续 7 天只读自用**：完成连续 7 天双库日常只读自用并归档全部切回旧工具的原因（`docs/acceptance/M2-dogfooding.md`）。
3. **安全、交互与工程质量门禁**：
   - [ ] 关闭含 `InTransaction` / `InTransactionAborted` 的 SQL 标签或退出应用时强制阻断提示（绝不静默提交）；`⌘S` 严格仅保存本地 `.sql` 文件；无密码导出清单零凭据字段；菜单栏零敏感信息且接入库级 `VerificationItem` 最高优先级 `Attention` 提醒；
   - [ ] 双引擎词法切分器完整覆盖 MySQL 反引号/`#`/转义与 PG `$$...$$`/嵌套块注释，未闭合边界停拆提示，显式拦截 `DELIMITER` 与 `\dt` 等客户端元命令；
   - [ ] `./scripts/check.sh`、`./scripts/test-dbs.sh --all`、`./scripts/build-macos.sh --release` 与 GitHub Actions 双轨 CI（`engine-linux` + `macos-app`）全绿，`docs/acceptance/T01.md`、`T03.md`、`M2-dogfooding.md` 与 `docs/ops/third-party-licenses.md` 归档完整。

---

## 6. M2 关键风险与缓解预案

| 风险 | 触发信号 | M2 内应对预案 |
|---|---|---|
| **Tree-sitter SQL 语法包许可不合规或大文件增量解析耗时超标** | `M2-00 (S6)` 核查发现上游 SQL 语法含 GPL/无明确许可，或 10,000 行高亮主线程掉帧 | 严禁采用不明许可语法，优先选用明确 MIT/Apache-2.0 许可的 SQL 语法或自维护精简 MIT SQL 词法高亮器；大文件超阈值自动降级为仅可视区着色，写入 `ADR-0010` |
| **PostgreSQL 跨数据库切换与对象树多库展开导致会话泄漏** | `M2-04` / `M2-05` 展开多个 PG 数据库时建立大量闲置物理连接未释放 | `Metadata` 会话池按 `(connection_id, database)` 设小上限 LRU（如最多保留 3 条、空闲 `60 s` 自动关闭），且 SQL 标签切换库时先经事务保护检查再显式 `close_session` 旧会话 |
| **MySQL `mysql_async` 多结果集与 `SHOW WARNINGS` 在流式读取中途冲突** | `M2-07` 在未消费完全部结果集时查 `SHOW WARNINGS` 触发协议乱序 | 严格仅在当前 `QueryResult` 全部结果集排空后、且服务端 `warning_count > 0` 时再发 `SHOW WARNINGS`；流中报错时直接记录错误与已收结果集，不强行追加额外查询污染协议流 |
| **PostgreSQL `ReadyForQuery` 事务状态与手写复杂 SQL（如 `DO $$ BEGIN ... END $$;`）产生误判** | `M2-07` 中仅靠字符串匹配 `BEGIN` 会把 `DO $$ BEGIN ...` 误判为开启事务 | 避免粗糙字符串前缀匹配：`1)` 结合 `sql_lexer` 提取顶层首关键字（跳过前导注释与美元引号内部 `BEGIN`）；`2)` 在显式事务状态存疑时通过低开销 `txid_current_if_assigned()` 或协议级事务态校验，确保 `DO $$ BEGIN ...` 绝不误标为 `InTransaction` |
| **Keychain 读写在无界面 `swift test` 或 CI 环境下弹窗阻塞** | `M2-03` 单元测试访问系统 Keychain 导致 CI 卡死或触碰开发者个人条目 | 抽象 `KeychainStoring` 协议，单测与 `macos-app` CI 注入内存 `InMemoryKeychainStore`；真机运行仅读写通道隔离的 `TableRay-Debug` Service 命名空间，严禁读取个人 Keychain |
| **表无主键或联合主键含复杂类型导致稳定键分页退化** | `M2-04` 对无主键表或 `UUID`/`NUMERIC` 复合主键表翻页出错 | 主键类型复用已验证的 `TypedValue` 参数化绑定（PG 显式类型转换如 `::uuid` / `::numeric`）；对无主键表或不支持元组比较的键型安全回退 `LIMIT/OFFSET` 并显式返回 `PaginationStability::UnstableNoPrimaryKey` 提示 |

---

## 7. M2 执行追踪台账（每轮交付后原位更新）

> 落实 [AGENTS.md](../AGENTS.md) 要求：每完成一张开发卡，在此原位更新状态、实测命令、指标与阻断项。

### 7.1 开发卡状态表

| 卡号 | 映射需求 | 任务名称 | 状态 | 完成日期 | 关键产出 / 验收文档 | 实测命令与结果摘要 | 阻断项 / 备注 |
|---|---|---|---|---|---|---|---|
| `M2-00` | `S6` | TextKit 2 + 中文 IME + 后台 Tree-sitter 高亮尖刺 | `已完成` | `2026-12-27` | `SqlSyntaxHighlighter`、`SqlEditorTextView`、`S6SqlEditorTests`、[ADR-0010](adr/0010-textkit2-sql-editor-and-treesitter-highlighting.md) | Release 10,001 行编辑 `P95 = 1.05 ms`、高亮 `P95 = 3.99 ms`，IME/Undo 4/4 全绿，`swiftlint --strict` 0 违例 | 无 |
| `M2-01` | 存储地基 | 本地 SQLite 单写存储与 `V001__init.sql` 9 表迁移 | `已完成` | `2026-12-27` | `runtime::storage`、`V001__init.sql`、`rusqlite 0.44`、`ctutils 0.4.9` | `cargo-deny` 零豁免全绿（`advisories/bans/licenses/sources ok`）、`check-boundaries.sh` 全绿、单测覆盖 9 表/`0600`/降级拒写/修订号/历史门控/待核实 | 无 |
| `M2-02` | `T01a` | `ConnectionProfile` 修订、五态能力矩阵与无密码清单 | `已完成` | `2026-12-27` | `domain::connection`/`capability`、`runtime::connection`、`mysql`/`postgres` 能力探测 | `cargo clippy -D warnings`、`check-boundaries.sh`、无密码脱敏导入导出单测通过（双库实测于 `M2-09` 合并验证） | 无 |
| `M2-03` | `T01b` | `KeychainStore`、欢迎首屏与连接中心 UI | `已完成` | `2026-12-27` | `AppRuntime`、`TableRayAppScenes`、`KeychainStore`、`WelcomeView`、`ConnectionCenterView`、`ConnectionCenterSidebarView`、`ConnectionLauncherRow`、`ConnectionFormView`、`ConnectionCenterState`、`ConnectionFormSections`、`ConnectionTlsCard`、[connection-center-redesign.md](connection-center-redesign.md) | 升级为「单例连接中心启动器 + 多工作窗口 + Sheet 配置编辑」、统一浅灰侧栏+左下角纯图标栏、可靠单击选中与双击直连卡片、舒适尺寸右侧按钮与连接校验绿/红/橙状态点；`./scripts/check.sh` 全绿、`swiftlint --strict` 66 文件 0 违例、`29/29` Swift 单测全绿，`TableRay.app` Debug 编译通过 | 无 |
| `M2-04` | `T01c` | 双引擎元数据延迟采集与稳定键 `BrowseSpec` 分页 | `已完成` | `2026-12-27` | `domain::metadata`、`mysql`/`postgres` 元数据与稳定键分页、`fixtures/m2/`、`dev-dbs.sh` | Rust 31 项单测与 7-crate DAG 守卫全绿（双库实测于 `M2-09` 合并验证） | 无 |
| `M2-05` | `T01d` | `NSOutlineView` 对象树、多标签工作区与分页网格 UI | `已完成` | `2026-12-27` | `WorkspaceToolbarView`、`WorkspaceTabBar`、`WorkspaceSidebarView`、`WorkspaceSplitDivider`、`ObjectBrowserOutlineView`、`GridTableViewCoordinator`、`TableFilterDrawerView`、`TableBottomFooterView`、`TableStructureReadonlyView`、`RowInspectorView`、`ConnectedQuickOpenSheet`、[workspace-ui-redesign.md](workspace-ui-redesign.md) | 合并原生顶栏+三元上下文胶囊、双轨字体（`SF Pro`+`SF Mono`）、三段式当前库聚焦侧栏（去重「其他数据库」节点）、轻量系统语义浅灰层级（`tertiarySystemFill`/`quaternarySystemFill`）、可控宽度的左右分栏拖拽与右侧整行检查器全高布局已落地；`swiftlint --strict` 61 文件 0 违例、`24/24` Swift 单测全绿，`S4` 200 列滚动 `P95 = 2.47 ms` | 无 |
| `M2-06` | `T03a` | 纯 Rust 双引擎确定性 SQL 词法切分器 | `已完成` | `2026-12-27` | `tableray-domain::sql_lexer` | `cargo test -p tableray-domain` 15/15 通过（含 MySQL 转义/反引号/`#`、PG `$$`/嵌套注释、`DO $$ BEGIN`、`DELIMITER`/`\dt` 拒认、未闭合停拆、UTF-8 多字节选区） | 无 |
| `M2-07` | `T03b` | 多结果集、四态事务追踪（PG 中止态）与断线库级待核实 | `已完成` | `2026-12-27` | `runtime::session`、双驱动多结果集/事务、`tableray-ffi/m2_types.rs`、`TableRayBridge` 刷新 | `clippy -D warnings`、`./scripts/gen-bindings.sh --check` 零漂移（双库实测于 `M2-09` 验证） | 无 |
| `M2-08` | `T03c` | SQL 编辑器 UI、多结果集、事务横幅与关闭保护 | `已完成` | `2026-12-27` | `SqlLineNumberGutterView`、`SqlTabWorkspaceView`、`SqlLocalSaveButton`、`ConnectedWorkspaceView`、`TableRayAppScenes` 集成 | TextKit 2 只读行号沟槽、结果区渐进折叠（`⌘J`）、底部动作/坐标条与 `⌘W` 关闭保护已落地；`swiftlint --strict` 60 文件 0 违例、`S6` 10k 行编辑 `P95 = 1.55 ms` / 高亮 `5.46 ms`、`24/24` Swift 单测全绿 | 无 |
| `M2-09` | `T01/T03` | 双库端到端验收与三维证据归档 | `已完成` | `2026-12-27` | `m2_t01_t03.rs`、`test-dbs.sh --m2`、[T01.md](acceptance/T01.md)、[T03.md](acceptance/T03.md) | `./scripts/test-dbs.sh --all` 5 套全绿（`S3a`/`S3b`/`D02`/`D04`/`M2-T01/T03`）、`./scripts/check.sh` 与 Release 构建全绿 | 实体桌面手工视觉截图随 `M2-10` 补录 |
| `M2-10` | 7 天自用 | 连续 7 天双库日常只读自用与退回复盘 | `待人类执行` | — | `docs/acceptance/M2-dogfooding.md` | — | 需开发者连续 7 个开发日实机只读使用并填写 7.3 退回表 |

### 7.2 核心指标与验收实测汇总（执行期回填）

| 验收项 | 目标标准 | MySQL 8.4.4 实测 | PostgreSQL 17.2 实测 | macOS 实机实测 | 结论 |
|---|---|---|---|---|---|
| `S6` 10,000 行 SQL 键入 / 增量高亮延迟 | 键入 `P95 ≤ 16 ms`；高亮 `≤ 40 ms`；IME 零错乱 | — | — | Release 编辑 `1.05 ms` / 高亮 `3.99 ms`，IME/Undo 全绿 | `通过` |
| SQLite `V001` 单写、升级备份与高版本拒写 | 9 表全通；降级 100% 拒写；文件权限 `0600` | — | — | 9 表 WAL + `0600` + 高版本 `v99` 拒写单测全绿 | `通过` |
| 两环境同名表（含 PG 多 Schema）10 次交替定位 | 10/10 零误选；同窗唯一标签不重复开表 | `sales_dev`/`sales_test` 10/10 通过 | `tableray_m2`/`audit_m2` 10/10 通过 | `UniqueTabRegistry` 单测通过 | `通过` |
| 大整数 / `NUMERIC` / 超长中文 JSON 精确复制 | 逐字 100% 一致，不复制截断省略预览 | `UInt64::MAX` + `350.000100` + `>9KiB` JSON 回读通过 | `>9KiB` PG 多行 JSON 回读通过 | `LosslessClipboardFormatter` 单测通过 | `通过` |
| 多结果集第二结果报错保留第一结果 + 位置 | 保留第 1 结果集 + 精确 `(line, col)` | `sp_multi_partial_fail` 保留第 1 结果（2 行） | `$$` 多语句报错保留第 1 结果 + `line=3` | `SqlTabWorkspaceView` 报错跳转已接通 | `通过` |
| PG 显式事务报错进入 `InTransactionAborted` | 精准检测 `25P02` + 一键回滚恢复执行 | — | `25P02` → `rollback_tx` → 恢复通过 | 一键回滚横幅已落地 | `通过` |
| 三态分离（无权限 / 空表 / 加载失败） | 3 态清晰独立，不混淆、不静默重连 | `Permission` / 0 行 3 列头 / 5 类诊断通过 | `is_accessible=false` / `Permission` / 0 行通过 | `StateBannerView` + 5 类诊断卡片 | `通过` |
| 活动事务 / 脏 SQL 关闭保护与 `⌘S` 本地隔离 | 零静默提交；`⌘S` 仅存本地文件 | `USE`/事务隔离与 `rollback_tx` 通过 | `search_path` 隔离与 `rollback_tx` 通过 | `CloseProtectionGuard` 单测 + `no_cmd_s_for_db_commit` 0 违例 | `通过` |
| 左侧栏热区修复、持久化收藏查询与历史检索（`sidebar-queries-history-design.md`） | `V002` 升级备份 + `saved_queries`/`recent_sql_files` + 历史搜索/分组/内联展开 + 分段/行整块热区 | — | — | `./scripts/check.sh` 全绿：Rust 33 单测（含 V001→V002 备份升级）+ SwiftLint 0 违例 + Swift 37 单测全通 | `通过` |
| 连续 7 天双库只读自用与退回原因记录 | 完整记录 7 天日志，无 P0 数据/安全事故 | `待人类 7 天实机自用` | `待人类 7 天实机自用` | `待人类 7 天实机自用` | `待人类执行` |

### 7.3 7 天只读自用退回记录摘要（`M2-10` 填写，详见 `docs/acceptance/M2-dogfooding.md`）

| 日期 | 使用方言（MySQL / PG） | 执行只读任务摘要 | 是否切回旧工具 | 切回原因分类（缺功能 / 交互摩擦 / Bug） | 后续处置（M2 立即修 / 排入 M3+） |
|---|---|---|---|---|---|
| `Day 1` | — | — | — | — | — |
| `Day 2` | — | — | — | — | — |
| `Day 3` | — | — | — | — | — |
| `Day 4` | — | — | — | — | — |
| `Day 5` | — | — | — | — | — |
| `Day 6` | — | — | — | — | — |
| `Day 7` | — | — | — | — | — |

### 7.4 M3 交接预留项（`M2-10` 复盘时锁定）

- **M3 首个硬前置开发卡（`D07`）**：进入 M3（0.3 编辑与导出）后，必须**先跑通 `tableray-acceptance` 内嵌本地真实 TCP 协议帧故障注入代理（`127.0.0.1:0` → Docker MySQL 8.4 / PG 17）与双库整行锁定复核（`ADR-0001`）+ `VerificationItem` 分级门控（`ADR-0002`）无界面验收**，再接桌面端编辑与导出 UI。
- **M1 遗留核对**：确保 `docs/acceptance/D01.md` / `D06.md` 中的实体桌面 `R1` 三断点截图在 M2 验收前完成补录。
