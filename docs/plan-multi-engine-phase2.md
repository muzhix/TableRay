# TableRay 多引擎演进阶段二详细技术方案与实施计划（plan-multi-engine-phase2.md）

> **阶段二（`ME2`）· 多态连接端点 + 两步式引擎选择新连接体验 + 高 ROI 原生引擎扩展（2A 嵌入式 / 2B 同协议衍生 / 2C 独立协议）**：在阶段一完成 `EngineKind` 解耦、6-SPI 注册表、`V006` 迁移与双库多版本分层降级底座之上，阶段二依次完成：① 引入强类型多态 `ConnectionEndpoint`（`Tcp` / `LocalFile` / `CloudHttp`）与 SQLite `V007` 不可变迁移；② 重构 macOS「新建连接」交互为**「先选数据库引擎 → 再进引擎专属连接配置弹窗」**两步流（吸收业界原生轻量客户端的网格检索与驱动状态透明范式，同时严守 TableRay 安全护栏与四层高程明暗规范）；③ 按投入产出比（ROI）分三个可独立发布子阶段接入 **2A 本地嵌入式（SQLite / DuckDB / LibSQL）**、**2B 同协议衍生库（MariaDB / CockroachDB / Amazon Redshift）** 与 **2C 独立协议/分析库（ClickHouse / Microsoft SQL Server）**。

| 元信息 | 内容 |
|---|---|
| **阶段编号** | `ME2`（多引擎演进阶段二 · 两步连接体验与高 ROI 原生引擎扩展） |
| **文档版本** | `Plan ME2 V1.0`（规划方案定稿，编码前须先执行 `ME2-00` 同步上游权威文档与 `ADR-0015`） |
| **编制日期** | `2027-01-02` |
| **权威层级** | `blueprint.md > DESIGN.md > dev-landing.md > plan-*.md > code` |
| **上游路线图** | [multi-engine-evolution-roadmap.md](multi-engine-evolution-roadmap.md)（§4、§6、§7、§8） |
| **前置已完成阶段** | [plan-multi-engine-phase1.md](plan-multi-engine-phase1.md)（`ME1-00..ME1-06` 已全部签收，见 [docs/acceptance/ME1.md](acceptance/ME1.md)） |
| **依据权威文档** | [blueprint.md](../blueprint.md) · [DESIGN.md](../DESIGN.md) · [dev-landing.md](../dev-landing.md) · [GLOSSARY.md](../GLOSSARY.md) · [AGENTS.md](../AGENTS.md) |
| **参考交互基线** | [connection-center-redesign.md](connection-center-redesign.md) · [appearance-and-settings-design.md](appearance-and-settings-design.md) |
| **协作指南** | [rust-engine.md](agents/rust-engine.md) · [macos-app.md](agents/macos-app.md) · [verification.md](agents/verification.md) |
| **关联 ADR** | [ADR-0001](adr/0001-row-level-loaded-column-conflict-verification.md) · [ADR-0002](adr/0002-verification-items-and-object-write-gating.md) · [ADR-0003](adr/0003-uniffi-pull-event-stream-and-opaque-batch-payload.md) · [ADR-0011](adr/0011-openssh-tunnel-and-askpass.md) · [ADR-0012](adr/0012-schema-compare-spi-and-plan-only-boundary.md) · [ADR-0013](adr/0013-dialect-sql-dump-and-export-codecs.md) · [ADR-0014](adr/0014-engine-kind-version-decoupling-and-tiered-degradation.md) · `ADR-0015`（`ME2-00` 立项） |
| **参考工时** | `140～220 h`（拆分为 `2-Base` + `2A` + `2B` + `2C` 四个可独立发布里程碑） |
| **阶段状态** | `2-Base（ME2-00..ME2-02）已完成；正在推进 2A（ME2-03 tableray-sqlite）` |

> 本文档受 [AGENTS.md](../AGENTS.md) 约束，既是阶段二的详细工程与交互方案，也是本阶段的动态执行台账。注：遵循 [DESIGN.md §1](../DESIGN.md)，本文中对 TablePlus、DBDelve 等工具的范式对标仅用于内部设计评审，产品对外文案与代码中严禁出现任何竞品名称。

---

## 1. 阶段定位、阶段一底座复盘与现存结构阻断审计

### 1.1 阶段一已就绪底座

阶段一（`ME1-00..ME1-06`，提交 `7fe432c`）已为多引擎扩展打通了 5 项关键基础：

1. **领域解耦**：`EngineKind` 与 `ServerVersion` / `ServerFlavor` / `SupportTier` / `EngineFeatureFlags` 正交拆分，并提供确定性 `CapabilityMatrix::derive_from_probe` 与防提权 `cap_at`。
2. **6-SPI 统一装配**：`EngineRegistration` 一次性收口 `DatabaseDriver`、`DialectSyntax`、`DialectDdlPlanner`、`DialectNormalizer`、`DialectSqlEmitter`、`DialectSqlDumpEmitter`。
3. **`tableray-runtime` 零方言分支**：`scripts/check-boundaries.sh` 第 4 项守卫已静态锁死 `runtime/src/` 非测试代码零具体引擎分支。
4. **本地 SQLite `V006` 开放枚举约束**：`connection_profiles`、`schema_snapshots`、`saved_queries` 均已将列规范为 `engine_kind` 并改用非空 `CHECK`，新增引擎无需再为枚举值重建表。
5. **macOS 壳层去重**：Swift 侧行变更预览 SQL 拼接已下沉至 Rust `RowChangePlan.readable_preview_sql`，表单与工作区均通过 `AppDriverDescriptor` 和 `CapabilityMatrix` 驱动行为。

### 1.2 阶段二必须消解的 6 处现存结构阻断

基于当前仓库源码实盘盘点，在接入阶段二新引擎前存在以下 6 处必须改造的耦合点：

| # | 层次与实盘位置 | 现状耦合问题 | 阶段二解耦落点 |
|---|---|---|---|
| **1** | [domain/src/connection.rs](../engine/crates/domain/src/connection.rs#L76-L154) & [V006__multi_engine_dialect.sql](../engine/crates/runtime/migrations/V006__multi_engine_dialect.sql#L11-L29) | `ConnectionProfile`、`ProfileDraft`、`SessionConnectRequest`、`SanitizedProfileExport` 及 SQLite 表均把 `host`、`port`、`username`、`tls_policy`、`ssh_policy` 设为必填顶层 TCP 字段，无法自然表达本地文件库与云端 HTTP/Token 库 | 引入多态 `ConnectionEndpoint { Tcp, LocalFile, CloudHttp }` + SQLite `V007` 不可变迁移 + `schema_v = 3` 无密码清单（向后兼容 `schema_v ∈ {1, 2, 3}`） |
| **2** | [ConnectionCenterView.swift](../apps/macos/Packages/TableRayApp/Sources/TableRayApp/ConnectionCenter/ConnectionCenterView.swift#L121-L152) & [ConnectionFormView.swift](../apps/macos/Packages/TableRayApp/Sources/TableRayApp/ConnectionCenter/ConnectionFormView.swift#L125-L140) | 点击「新建连接」直接弹出 `ConnectionFormView`，并以横向 `Segmented Picker` 展示 `MySQL \| PostgreSQL`；当引擎扩至 5–10 种且端点形态分化为 TCP / 文件 / HTTP 时，分段控件彻底崩溃且表单堆满无关字段 | 重构为**两步式新建连接流**：先展示数据库引擎选择页（检索 + 分类网格 + URI 快捷识别），选定后再进入对应端点形态的专属配置弹窗；编辑已有连接直接进表单并锁定引擎身份徽章 |
| **3** | [ConnectionLauncherRow.swift](../apps/macos/Packages/TableRayApp/Sources/TableRayApp/ConnectionCenter/ConnectionLauncherRow.swift#L20-L24) & [ConnectionCenterState.swift](../apps/macos/Packages/TableRayApp/Sources/TableRayApp/ConnectionCenter/ConnectionCenterState.swift#L84-L86) | 列表卡片、删除确认弹窗与搜索过滤均假设连接地址为 `host:port`，缺少本地文件路径缩短展示（如 `~/.../app.sqlite · 只读`）与 HTTP URL 展示 | 升级为 `ConnectionEndpointSummary` 多态摘要渲染与搜索匹配（覆盖文件路径、主机、端点 URL、引擎家族及别名） |
| **4** | [domain/src/identity.rs](../engine/crates/domain/src/identity.rs#L27-L44) & [EngineDriverDescriptor.swift](../apps/macos/Packages/TableRayApp/Sources/TableRayApp/Services/EngineDriverDescriptor.swift#L1-L50) | `EngineKind` 仅含 `MySql` / `Postgres`；`DriverDescriptor` 缺少端点类型、引擎分类、可用状态、默认端口（文件库为 `None`）、URI scheme 列表等元数据 | 扩展 `EngineKind`、`EndpointKind`、`EngineCategory`、`DriverAvailability` 与丰富版 `DriverDescriptor`，驱动 UI 引擎选择页全自动渲染（零硬编码） |
| **5** | [mysql/src/schema.rs](../engine/crates/mysql/src/schema.rs) & [postgres/src/schema.rs](../engine/crates/postgres/src/schema.rs) | 阶段一对 MariaDB、CockroachDB、Amazon Redshift 统一按 `Tier3ReadOnlyFallback` 保底，尚未实现专属目录适配器与语义映射 | 在双驱动内引入 `pub(crate) trait CatalogAdapter`（或按体量拆出共享 core crate），零复制协议代码下沉专属元数据、类型与降级策略 |
| **6** | [scripts/check-boundaries.sh](../scripts/check-boundaries.sh#L28-L36), [L142](../scripts/check-boundaries.sh#L142) & [engine/Cargo.toml](../engine/Cargo.toml) | `allowed_internal_deps` 与 `forbidden_engine_re` 仅覆盖现有 7 crate 与 2 个引擎枚举值，且无 Cargo feature 分层构建与包体监控 | 扩展边界脚本白名单与通用 `EngineKind::[A-Z]` 零分支正则；建立默认编译集（MySQL + PG + SQLite）与可选 feature 集（DuckDB / LibSQL / ClickHouse / MSSQL） |

### 1.3 严格范围边界（Do vs Don't）

| 阶段二必交付（Do） | 阶段二明确不做（Don't，留待阶段三或单独立项） |
|---|---|
| `ConnectionEndpoint`（`Tcp` / `LocalFile` / `CloudHttp`）全链路领域模型、`V007` 不可变迁移、`schema_v=3` 清单兼容与 `ADR-0015` | 引入 Apache Arrow ADBC / ODBC 动态库加载与 `tableray-bridge-worker` 外部子进程隔离框架（属阶段三 `ME3`） |
| macOS 新建连接两步流（引擎选择页 → 引擎专属连接配置弹窗）+ 引擎矢量图标资产 + URI 快捷导入 + 四外观实时切换验收 | 静默联网下载未签名第三方驱动二进制（所有阶段二引擎均为静态编译 + Cargo feature 显式装配，未编译引擎在选择器内清晰标示状态） |
| **2A 嵌入式**：`tableray-sqlite`（默认启用，Tier 1）、`tableray-duckdb`（可选 feature，Tier 2）、`tableray-libsql`（可选 feature，支持本地文件与 Turso HTTP，Tier 2） | 接入 Redis / MongoDB / Elasticsearch 等非关系型数据库（路线图 §5.3 已明确不污染关系型 SPI，若未来立项须另立正交契约） |
| **2B 同协议衍生**：MariaDB 10.6/10.11/11.4（Tier 1/2）、CockroachDB 23.x/24.x（Tier 2）、Amazon Redshift（Tier 2 分析只读优先） | 跨异构引擎结构比较（如 MySQL ↔ MariaDB 或 PG ↔ CockroachDB，阶段二继续严格要求同 `EngineKind` + 同 `ServerFlavor` + 同主次版本） |
| **2C 独立协议/分析**：`tableray-clickhouse`（HTTP 流式，OLAP 只读优先，Tier 2）、`tableray-mssql`（TDS + `rustls` + OpenSSH + 三层命名空间 + 行级锁定复核，Tier 1/2） | SQLite 自动在线执行 12 步毁坏式重建表 DDL（阶段二涉及表重建的 SQLite 结构修改固定为 `PlanOnly` 预览 SQL + 风险告警，仅原位安全操作如 `ADD COLUMN` / `RENAME` / `INDEX` 可在线直执） |

### 1.4 不可突破的全局红线复核

1. **原始 `TypedValue` 保真**：SQLite 动态类型存储类、DuckDB `HUGEINT`/`DECIMAL`/`TIMESTAMP_NS`/`LIST`/`STRUCT`、ClickHouse `Int128`/`UInt64`/`Decimal256`/`DateTime64(9)`、SQL Server `MONEY`/`DATETIMEOFFSET`/`UNIQUEIDENTIFIER` 均按原始精度编码，严禁由格式化显示文本反推写入语句。
2. **完整 `ObjectIdentity` 绑定**：`LocalFile` 绑定规范路径哈希上下文与库名（`main` / 附着库），`CloudHttp` 绑定账号/Token 标识与端点主机，SQL Server 原生复用 `database.schema.table`（默认 `schema = Some("dbo")`）；任何端点路径、URL、权限或护栏变更必须递增 `config_revision`。
3. **写前落盘与待核实门控（ADR-0002）**：所有可写引擎（SQLite、MariaDB、CockroachDB、SQL Server）的变更执行均沿用持久化 `VerificationItem` 机制，绝不自动重放。
4. **安全降级优于盲目写入**：对 OLAP 引擎（DuckDB、ClickHouse、Redshift）不伪装行级锁定与原地更新，通过 `CapabilityMatrix` 固定将 `row_edit` 降级为 `ReadOnly`、`single_table_ddl` 降级为 `PlanOnly` 或 `Unavailable`。
5. **本地文件访问与测试隔离红线**：macOS 仅通过 `NSOpenPanel` / `NSSavePanel` 接收用户显式选择的数据库文件，严禁 Rust 静默扫描用户目录；开发与验收仅使用 `fixtures/` 合成数据库文件与本机 Docker 临时容器。
6. **许可证与明暗外观红线**：全部新增 crate 严格限于 MIT / Apache-2.0 / BSD（`cargo-deny` 零 GPL/AGPL，零 `openssl-sys`/`native-tls`）；所有新增 SwiftUI/AppKit 视图必须原生支持「跟随系统 / 浅色 / 深色 / 提高对比度」实时切换。

---

## 2. 总体架构与四步递进发布拓扑

### 2.1 子阶段演进与可独立发布切分

为避免“一次性引入 7 个新引擎导致周期失控”，阶段二划分为 **1 个通用底座（`2-Base`）+ 3 个可独立发版子阶段（`2A` / `2B` / `2C`）**：

```mermaid
flowchart LR
    B["2-Base · 底座与两步流\nME2-00 文档与 ADR-0015\nME2-01 多态端点与 V007\nME2-02 引擎选择页 + 动态配置弹窗"]
    A["2A · 本地嵌入式（最高 ROI）\nME2-03 SQLite (Tier 1 默认)\nME2-04 DuckDB (Tier 2 feature)\nME2-05 LibSQL / Turso (Tier 2)"]
    D["2B · 同协议衍生库\nME2-06 MariaDB (Tier 1/2)\nME2-07 CockroachDB & Redshift (Tier 2)"]
    C["2C · 独立协议与分析库\nME2-08 ClickHouse (HTTP Tier 2)\nME2-09 SQL Server (TDS Tier 1/2)"]
    V["收口验收\nME2-10 多引擎矩阵\n包体/冷启动守卫与签收"]

    B --> A
    B --> D
    B --> C
    A --> V
    D --> V
    C --> V
```

| 子阶段 | 可独立发版价值 | 涉及新 Crate | 默认编译状态 |
|---|---|---|---|
| **`2-Base`** | 立刻上线「先选引擎 → 再配连接」新连接体验 + URI 导入 + 多态端点存储，零破坏升级既有 MySQL/PG 用户 | 无（扩展 `domain` / `runtime` / `ffi` / `TableRayApp`） | 默认启用 |
| **`2A`** | 零容器零网络即可管理本地 SQLite / DuckDB / LibSQL 数据库，覆盖最高频个人研发与离线分析场景 | `tableray-sqlite`、`tableray-duckdb`、`tableray-libsql` | `engine-sqlite` 默认启用；`duckdb` / `libsql` 为可选 feature |
| **`2B`** | 零复制复用现有 MySQL / PG 线协议，将 MariaDB、CockroachDB、Redshift 从阶段一的 `Tier3` 升级为正式专属适配 | 无（复用 `tableray-mysql` / `tableray-postgres` 内部 `CatalogAdapter`，超 1,500 行再物理拆 core） | 随 `engine-mysql` / `engine-postgres` 默认启用 |
| **`2C`** | 补齐实时分析数仓（ClickHouse）与企业核心关系库（SQL Server）两大高频独立协议阵地 | `tableray-clickhouse`、`tableray-mssql` | 可选 feature（`engine-clickhouse` / `engine-mssql`），Release 全量版开启 |

### 2.2 目标 Crate 依赖 DAG（受 `scripts/check-boundaries.sh` 强制守卫）

```mermaid
flowchart TB
    DOM["tableray-domain (OPEN · 零 I/O)\nEngineKind / ConnectionEndpoint / DriverDescriptor\nCapabilityMatrix / 6-SPI / EngineRegistration"]
    TR["tableray-transport (CLOSED)\nrustls 四档校验 / OpenSSH 隧道 / HTTP rustls Client 工厂"]
    RT["tableray-runtime (CLOSED · 零 EngineKind 分支)\n会话 / 计划 / 比较 / 导出导入 / V007 存储"]

    subgraph Drivers["驱动层（全部 CLOSED · 互不依赖）"]
        MY["tableray-mysql\n(MySQL + MariaDB Adapter)"]
        PG["tableray-postgres\n(PG + Cockroach + Redshift Adapter)"]
        SL["tableray-sqlite\n(default · rusqlite bundled)"]
        DK["tableray-duckdb\n(feature: engine-duckdb)"]
        LS["tableray-libsql\n(feature: engine-libsql)"]
        CH["tableray-clickhouse\n(feature: engine-clickhouse)"]
        MS["tableray-mssql\n(feature: engine-mssql)"]
    end

    FFI["tableray-ffi\n按 Cargo feature 组装 EngineRegistration 列表"]
    ACC["tableray-acceptance\n多引擎无界面回归套件"]

    TR --> DOM
    RT --> DOM
    MY --> DOM
    MY --> TR
    PG --> DOM
    PG --> TR
    SL --> DOM
    DK --> DOM
    LS --> DOM
    LS --> TR
    CH --> DOM
    CH --> TR
    MS --> DOM
    MS --> TR

    FFI --> RT
    FFI --> Drivers
    ACC --> RT
    ACC --> Drivers
```

> **架构铁律**：`tableray-libsql` 如需复用 SQLite 语法/元数据纯函数，可仅通过 `tableray-domain` 或抽离轻量 `tableray-sqlite-syntax`（无 I/O）；任何两个驱动 crate 之间默认禁止交叉依赖，由 `scripts/check-boundaries.sh` 严格校验。

---

## 3. 专项交互设计：新建连接两步流与数据库引擎选择页

> 本章专门响应「点击新建连接后，先选择数据库引擎，然后才进连接配置弹窗」的交互升级需求，统筹覆盖 `2-Base` 到阶段三的全部引擎展示与配置体验。

### 3.1 竞品范式对标与 TableRay 取舍（内部设计评审口径）

综合 TablePlus 与 DBDelve 在多数据库新建连接流程上的成熟实践，结合 TableRay 原生 macOS 体验与安全红线，确立以下吸收与取舍：

| 设计维度 | TablePlus 优秀范式 | DBDelve 优秀范式 | TableRay 落地设计取舍 |
|---|---|---|---|
| **两步流程形态** | 点击 `+` 先弹窗选驱动（品牌图标 + 列表/网格），双击或点 `Create` 进入配置窗 | 独立引擎选择面板，选中后平滑进入对应引擎的配置表单，底栏固定不随滚动消失 | **单一模态 Sheet 内两步无缝切换（`Step 1: 选择引擎` → `Step 2: 配置连接`）**，避免 macOS 弹窗套弹窗；Step 2 左上角提供 `← 更换引擎` 返航按钮，底栏固定吸底 |
| **引擎检索与键盘流** | 顶部显眼实时搜索框，键入即滤除不匹配引擎，支持双击直进 | 键盘优先，自适应窗口宽度的响应网格，打开即可输入筛选、方向键游走、`↵` 确认 | 打开 Step 1 **自动聚焦搜索框**，支持中英文名称与常用缩写别名（如 `pg`、`my`、`maria`、`lite`、`duck`、`ch`、`ms`、`sqlserver`、`crdb`、`turso`）；`↑↓←→` 网格导航 + `↵` 直进 + `Esc` 退出；严格保护中文 IME 组合态回车不误跳 |
| **驱动可用性透明** | 展示所有支持驱动 | 内联展示驱动装配状态（已就绪 / 需安装 / 通用桥接），降低不可用困惑 | 阶段二不联网静默下载外部二进制，卡片右上角仅在**非默认就绪项**展示轻量胶囊（如 `分析只读`、`当前构建未启用`、`阶段三规划`），默认就绪主力引擎保持界面零视觉噪声 |
| **URI 快捷导入** | 提供 `Import from URL` 粘贴连接串自动拆分填表 | 支持直接粘贴连接字符串自动解析参数并自动路由密码至系统 Keychain | Step 1 底栏左侧提供 **`从连接 URI 导入…`** 轻量入口（支持 `mysql://`、`postgres://`、`mariadb://`、`sqlite://`、`duckdb://`、`clickhouse://`、`mssql://`、`libsql://`），解析后自动选定对应引擎并直跳 Step 2 预填表单；密码仅进内存 `passwordInput`、绝不写日志或持久草稿 |
| **多形态表单与安全前置** | 选 SQLite 自动换为文件选择器，不再显示主机/端口 | 建连时即显式设定访问级别（只读/读写）与环境视觉隔离色 | Step 2 依据 `EndpointKind` 动态渲染 **TCP / 本地文件 / 云端 HTTP** 三套精简表单；公共区保留 TableRay 独有的正交 `EnvironmentTag`（三元符号+色+文）与 `SafetyProfile`（`常规 / 受保护 / 只读护栏`） |
| **引擎范围边界** | 混排关系型、Redis、MongoDB、Cassandra 等 | 混排关系型与 MongoDB/Redis | **仅展示关系型与分析型表格引擎**，保持产品聚焦与网格心智纯粹（遵循路线图 §5.3） |

### 3.2 完整交互状态机与入口规则

```mermaid
stateDiagram-v2
    [*] --> HubIdle: 连接中心（欢迎页 / 连接启动器）

    HubIdle --> Step1SelectEngine: 点击「＋ 新建连接 (⌘N)」 / 欢迎页主按钮 / 菜单新建
    HubIdle --> Step2ConfigureEdit: 右键「编辑配置 (⌘E)」 / 卡片铅笔图标
    HubIdle --> Step2ConfigureDuplicate: 右键「复制配置 (⌘D)」

    state "单一模态 Sheet (ConnectionCreationSheet)" as Modal {
        Step1SelectEngine: Step 1 · 选择数据库引擎\n(680×560 · 自动聚焦搜索 · 网格导航 · URI 导入)
        UriImportPopover: 粘贴连接 URI 弹层\n(自动识别 scheme + 预填字段)
        Step2ConfigureNew: Step 2 · 配置新连接\n(680×620 · 顶部含「← 更换引擎」与引擎身份徽章)

        Step1SelectEngine --> UriImportPopover: 点击「从连接 URI 导入…」
        UriImportPopover --> Step1SelectEngine: 取消 / Esc
        UriImportPopover --> Step2ConfigureNew: 解析成功（自动带入引擎与参数）

        Step1SelectEngine --> Step2ConfigureNew: 双击卡片 / 选中后按 ↵ / 点击「下一步」
        Step2ConfigureNew --> Step1SelectEngine: 点击「← 更换引擎」\n(同端点保留参数 / 跨端点保留名称分组护栏)
    }

    Step1SelectEngine --> HubIdle: 取消 / Esc
    Step2ConfigureNew --> HubIdle: 取消(脏态确认) / 保存 / 保存并连接
    Step2ConfigureEdit --> HubIdle: 取消(脏态确认) / 保存 / 保存并连接 / 删除
    Step2ConfigureDuplicate --> HubIdle: 取消(脏态确认) / 保存 / 保存并连接
```

**三项关键防错规则**：
1. **编辑已有连接不退回 Step 1，且引擎不可变**：编辑持久化配置时直接进入 `Step 2` 表单，顶部引擎身份徽章锁定只读（提示「如需更换引擎请新建连接」），避免变更底层引擎破坏已绑定的 `ObjectIdentity`、历史 `SchemaSnapshot` 与 `SavedQuery`。
2. **「← 更换引擎」的智能字段保留策略**：
   - 用户从 Step 2 返回 Step 1 重新选引擎时，保留通用身份字段（`name`、`groupName`、`environmentTag`、`safetyProfile`）；
   - 若新旧引擎同属 `Tcp`（如 `MySQL` → `MariaDB` 或 `PostgreSQL` → `CockroachDB`），保留 `host`、`username`、`tlsPolicy`、`sshPolicy`，仅在当前端口仍为旧引擎默认端口时自动切换为新引擎默认端口；
   - 若跨端点类型切换（如 `MySQL (Tcp)` → `SQLite (LocalFile)`），安全清空旧端点专属字段并初始化新端点默认值，同时清空 `testResult`。
3. **脏态保护精准分层**：在 Step 1 点击 `取消` 或按 `Esc` 立即关闭 Sheet，零弹窗打扰；在 Step 2 若用户已修改任何配置字段，按 `Esc` / 点击 `取消` 触发原生「放弃未保存的更改？」确认 Alert。

### 3.3 Step 1：数据库引擎选择页（`EnginePickerView`）布局线框与视觉规范

推荐 Sheet 基准尺寸 **`680 × 560 pt`**（支持平滑高度过渡到 Step 2 的 `680 × 620 pt`，开启系统「减少动态效果」时自动退化为瞬时无位移动画）。

```text
+----------------------------------------------------------------------------+
|  新建连接 · 选择数据库引擎                           [🔍 搜索数据库引擎…]    |
|  选择目标数据库类型后进入对应连接配置与安全护栏设置                           |
|  [ 全部 (10) ]  [ 关系型 (5) ]  [ 本地嵌入式 (3) ]  [ 分析与云原生 (2) ]    |
+----------------------------------------------------------------------------+
|                                                                            |
|  常用（基于本机已保存连接动态浮现，0 连接时隐藏）                             |
|  +----------------------+  +----------------------+  +------------------+  |
|  | [PG]  PostgreSQL  ✓  |  | [MY]  MySQL          |  | [SL]  SQLite     |  |
|  |       TCP · 5432     |  |       TCP · 3306     |  |       本地文件    |  |
|  +----------------------+  +----------------------+  +------------------+  |
|                                                                            |
|  关系型数据库                                                               |
|  +----------------------+  +----------------------+  +------------------+  |
|  | [MY]  MySQL          |  | [PG]  PostgreSQL     |  | [MA]  MariaDB    |  |
|  |       5.7–9.x · TCP  |  |       12–18 · TCP    |  |       10.6+ ·TCP |  |
|  +----------------------+  +----------------------+  +------------------+  |
|  +----------------------+  +----------------------+                        |
|  | [MS]  SQL Server     |  | [CR]  CockroachDB    |                        |
|  |       TDS · 1433     |  |       PG 协议 · 26257|                        |
|  +----------------------+  +----------------------+                        |
|                                                                            |
|  本地嵌入式                                                                 |
|  +----------------------+  +----------------------+  +------------------+  |
|  | [SL]  SQLite         |  | [DK]  DuckDB  [分析] |  | [LS]  LibSQL     |  |
|  |       本地文件 · 零部署|  |       本地文件 · OLAP|  |       文件 / HTTP|  |
|  +----------------------+  +----------------------+  +------------------+  |
|                                                                            |
|  分析型与数仓                                                               |
|  +----------------------+  +----------------------+                        |
|  | [CH]  ClickHouse[分析]|  | [RS]  Redshift[分析] |                        |
|  |       HTTP · 8443    |  |       PG 协议 · 5439 |                        |
|  +----------------------+  +----------------------+                        |
|                                                                            |
+----------------------------------------------------------------------------+
| [🔗 从连接 URI 导入…]   PostgreSQL · TCP 网络连接 · 支持行编辑与结构比较     |
|                                               [ 取消 Esc ]  [ 下一步 ↵ ]   |
+----------------------------------------------------------------------------+
```

#### 视觉、高程与明暗外观规范（严格遵守 `DESIGN.md §2.2 & §3.1`）

| 界面元素 | 令牌与度量规格 | 浅色 / 深色 / 提高对比度适配要求 |
|---|---|---|
| **顶栏 & 底栏** | `SemanticTokens.windowBackground` + `1 pt` `SemanticTokens.separator`；固定吸底不随网格滚动 | 深色下与滚动区底布保持清晰边界，高对比度加深 `1 pt` 分隔线 |
| **分类筛选胶囊** | 激活态使用 `SemanticTokens.interactiveAccent`（**严禁借用 `environmentDev`**）+ `SemanticTokens.onAccentForeground`；非激活态使用 `SemanticTokens.neutralChipSurface` | 保证前景对比度 $\ge 4.5:1$（WCAG AA） |
| **引擎卡片（3 列等宽网格，间距 `10 pt`，圆角 `10 pt`，最小高度 `74 pt`）** | 默认态 `L2` `SemanticTokens.elevatedCardSurface` + `borderSubtle`；悬停态 `elevatedCardHoverSurface` + `borderDefault`；选中态 `SemanticTokens.selectionTintFill` + `1.5 pt` `SemanticTokens.interactiveAccent` 描边 + 右上角紧凑勾选图标 | 深色模式下卡片使用抬升灰 + `white 12%` 描边防凹陷；高对比度描边提至 `black 24%` / `white 28%` |
| **引擎图标容器（`34 × 34 pt`，圆角 `8 pt`）** | 收口于 `icon/TableRayUI.xcassets` 或 `DesignSystem/EngineIconBadge.swift` 的轻量单色/双色矢量图标（SVG/PDF template 或 SF Symbol + 几何徽章），背景使用分级动态语义淡底 | 浅色与深色自动反转/调亮，严禁低对比暗色 logo 直接贴在深色卡片上消失 |
| **状态胶囊（克制出现）** | 主力已就绪读写引擎不显示多余标签；分析只读引擎显示轻量 `分析只读` 徽标（`neutralChipSurface`）；若当前编译未启用某可选 feature，卡片降至 `0.55` 不透明度并展示 `未启用` 胶囊，选中时底栏说明编译开启方式且禁用「下一步」 | 所有状态均遵循「符号/图标 + 中文文字 + 语义色」三元表达，VoiceOver 可完整朗读名称、传输类型与可用状态 |

#### 键盘与输入法交互矩阵（Step 1）

| 按键 | 焦点在搜索框时 | 焦点在引擎网格时 | 约束 |
|---|---|---|---|
| **字母 / 数字键** | 正常输入实时过滤（`100 ms` 内零卡顿） | 自动转发至搜索框并过滤 | 中文 IME 组合态绝不截获任何按键 |
| `↑` / `↓` / `←` / `→` | `↓` 将选中光标移入可见引擎列表并在网格内移动 | 在 3 列网格内按行列游走并自动滚动至可见 | 跳过分组标题；跨分组平滑衔接 |
| `Return (↵)` | **若非 IME 组合态**且当前有唯一/已选可用引擎，直接进入 Step 2 | 立即进入选中引擎的 Step 2 | 若当前选中项为「未启用」引擎则轻提示不跳转 |
| `Tab` | 在搜索框 → 分类胶囊 → 网格 → 底栏按钮间循环 | 遵守系统焦点环 | 完整支持 macOS Full Keyboard Access |
| `⌘V`（搜索框为空且焦点在网格时） | 正常粘贴搜索词 | 若剪贴板以已知数据库 URI scheme 开头（如 `postgres://`、`mysql://`、`sqlite://`），可提供轻量条提示「检测到连接 URI，按 ⌘⇧I 导入」 | 绝不未经用户显式触发静默读取系统剪贴板（保护隐私，仅在用户主动按 `⌘⇧I` 或点击「从连接 URI 导入」后粘贴） |
| `Esc` | 若搜索框非空则先清空搜索词；已空则关闭 Sheet | 直接关闭 Sheet | 遵循 `DESIGN.md §6.1` 逐层退出 |

### 3.4 Step 2：引擎专属连接配置弹窗（`ConnectionFormView` 升级）

选定引擎进入 Step 2 后，顶部与表单区按引擎元数据自动适配：

```text
+----------------------------------------------------------------------------+
|  [← 更换引擎]   新建连接配置   [ [SL图标] SQLite · 本地文件 ]   [新连接草稿]  |
|                 [● 开发]  [只读护栏]（按需显示通道警示胶囊）                  |
+----------------------------------------------------------------------------+
|  ┌ 身份与安全护栏 ─────────────────────────────────────────────────────┐   |
|  │ 连接名称 * [本地业务样本库                ]  所属分组 [本地实验     ] │   |
|  │ 环境标签   [● 开发 ▾]                       安全护栏 [常规|受保护|只读]│   |
|  └─────────────────────────────────────────────────────────────────────┘   |
|  ┌ 本地数据库文件（按 EndpointKind 动态切换为 TCP / 文件 / CloudHttp）──┐   |
|  │ 文件路径 * [/Users/.../fixtures/sample.sqlite   ] [选择文件…] [新建…] │   |
|  │ 打开选项   [✓] 启用外键约束 (PRAGMA foreign_keys)                     │   |
|  │            [ ] 以只读模式打开（只读护栏下自动锁定勾选）                 │   |
|  │ 锁超时     [5000] ms（并发读取忙等待上限）                             │   |
|  └─────────────────────────────────────────────────────────────────────┘   |
|  (按需出现：测试连接结果诊断横幅，展示真实版本、变体、支持等级与降级原因)      |
+----------------------------------------------------------------------------+
| [测试连接]                                 [取消 Esc] [保存] [保存并连接]   |
+----------------------------------------------------------------------------+
```

#### 三种端点形态的 Step 2 表单差异对照

| 端点形态 (`EndpointKind`) | 适用引擎 | 专属表单控件 | 隐藏无关控件 |
|---|---|---|---|
| **`Tcp`** | MySQL、PostgreSQL、MariaDB、CockroachDB、Amazon Redshift、SQL Server | 主机地址、端口（按 `descriptor.defaultPort` 自动填）、用户名、密码（Keychain）、默认数据库、会话时区（仅支持引擎显示）、四档 TLS + OpenSSH 隧道 | 本地文件路径、HTTP Token |
| **`LocalFile`** | SQLite、DuckDB、LibSQL（本地文件模式） | 规范路径只读展示 + `选择文件…`（`NSOpenPanel`）+ `新建文件…`（`NSSavePanel`，`ReadOnlyGuard` 下禁用）+ 只读打开开关 + 引擎专属安全选项（SQLite 外键/忙超时；DuckDB 内存上限/线程数只读提示） | 主机、端口、用户名、密码、TLS、SSH |
| **`CloudHttp`** | ClickHouse（HTTP/HTTPS）、LibSQL / Turso（远端模式） | 端点 URL（`https://...` / `libsql://...`，非本机 `http://` 强制风险确认）+ 认证模式（用户名+密码 或 Auth Token，均独占 Keychain）+ 默认数据库 + 四档 TLS 策略 | SSH 隧道（首版不叠加）、本地文件路径 |

> **LibSQL 双模式处理**：在 Step 2 的 LibSQL 专属区顶部提供紧凑分段切换「`本地文件` | `Turso / Hrana 远端`」，在表单内部无缝切换 `LocalFile` 与 `CloudHttp` 端点参数，无需在 Step 1 拆成两张令人困惑的卡片。

---

## 4. 详细工程技术方案

### 4.1 底座升级：多态 `ConnectionEndpoint`、`DriverDescriptor` 与 `V007` 迁移（`ME2-00` ～ `ME2-01`）

#### 4.1.1 扩展 `EngineKind`、`EndpointKind` 与 `ConnectionEndpoint`（`tableray-domain`）

```rust
/// 稳定的数据库引擎家族标识（永不嵌入版本号，`ADR-0014` / `ADR-0015`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum EngineKind {
    #[serde(rename = "mysql", alias = "MySql", alias = "my_sql", alias = "MySql84", alias = "mysql84")]
    MySql,
    #[serde(rename = "postgres", alias = "Postgres", alias = "Postgres17", alias = "postgres17", alias = "postgresql")]
    Postgres,
    #[serde(rename = "mariadb", alias = "MariaDb")]
    MariaDb,
    #[serde(rename = "sqlite", alias = "Sqlite", alias = "sqlite3")]
    Sqlite,
    #[serde(rename = "duckdb", alias = "DuckDb")]
    DuckDb,
    #[serde(rename = "libsql", alias = "LibSql", alias = "turso")]
    LibSql,
    #[serde(rename = "cockroachdb", alias = "CockroachDb")]
    CockroachDb,
    #[serde(rename = "redshift", alias = "Redshift", alias = "amazon_redshift")]
    Redshift,
    #[serde(rename = "clickhouse", alias = "ClickHouse")]
    ClickHouse,
    #[serde(rename = "mssql", alias = "Mssql", alias = "sqlserver")]
    Mssql,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EndpointKind {
    Tcp,
    LocalFile,
    CloudHttp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineCategory {
    Relational,
    Embedded,
    Analytical,
}

/// 强类型多态连接端点（`ADR-0015`）。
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
        /// 规范化绝对路径（禁止隐式相对路径；严禁静默扫描）
        file_path: String,
        open_read_only: bool,
        create_if_missing: bool,
        /// SQLite `PRAGMA foreign_keys` 等开关
        enable_foreign_keys: bool,
        busy_timeout_ms: u32,
    },
    CloudHttp {
        endpoint_url: String,
        username: Option<String>,
        tls_policy: TlsPolicy,
        credential_ref: Option<String>,
        /// 附加非敏感参数（严禁存放密码或 Token）
        #[serde(default)]
        extra_params: BTreeMap<String, String>,
    },
}
```

**强身份与修订号不变量**：
- `ConnectionProfile::identity_or_security_changed(&self, draft: &ProfileDraft)` 改为直接比较 `self.engine_kind != draft.engine_kind || self.endpoint != draft.endpoint || self.default_database != draft.default_database || self.timezone_policy != draft.timezone_policy || self.safety_profile != draft.safety_profile`。
- `ConnectionProfile::account_context()` 确定性计算：
  - `Tcp`：`format!("{username}@{host}:{port}")`（与 1.0 100% 字节一致，零破坏既有快照与草稿）；
  - `LocalFile`：`format!("local_file:{}", short_sha256_hex(&canonical_file_path, 12))`（既唯一标识物理文件、又避免在日志/比较摘要中直接拼接过长绝对路径）；
  - `CloudHttp`：`format!("{}@{}", username.as_deref().unwrap_or("token"), parsed_host_port)`。
- **脱敏导出（`SanitizedProfileExport`，`schema_v = 3`）**：
  - `ConnectionEndpoint::sanitized()` 自动剥离 `Tcp.credential_ref`、`Tcp.ssh_policy.credential_ref` 与 `CloudHttp.credential_ref`；
  - `LocalFile` 导出保留 `file_path`（仅保存用户显式配置的文件路径，并在导入预览提示「包含本地文件路径，跨机器导入后请核对路径」）；
  - 导入器向后兼容 `schema_v ∈ {1, 2, 3}`：读取 `schema_v = 1 / 2` 时自动将旧扁平 `host/port/username/tls_policy/ssh_policy` 构造为 `ConnectionEndpoint::Tcp { ... }`。

#### 4.1.2 引擎目录元数据驱动 UI 选择页（`DriverDescriptor` 扩展）

为消除 Swift 侧硬编码每个引擎的端口、图标、分类和别名，由 `tableray-domain` 提供完整静态目录 `EngineCatalogEntry`（合并进 `DriverDescriptor` 与未编译引擎声明）：

```rust
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineCatalogEntry {
    pub engine_kind: EngineKind,
    pub display_name: String,           // 如 "SQLite"、"SQL Server"
    pub short_label: String,            // 如 "SQLite"、"MSSQL"
    pub category: EngineCategory,       // Relational / Embedded / Analytical
    pub supported_endpoints: Vec<EndpointKind>,
    pub default_endpoint: EndpointKind,
    pub default_port: Option<u16>,      // SQLite/DuckDB 为 None
    pub uses_schema_namespace: bool,
    pub default_schema_name: Option<String>,
    pub requires_reconnect_on_database_switch: bool,
    pub supports_timezone_policy: bool,
    pub is_analytical_read_only_first: bool,
    pub target_server_baseline: String,
    pub search_aliases: Vec<String>,    // 如 ["pg", "postgresql"] / ["mssql", "sqlserver", "tds"]
    pub uri_schemes: Vec<String>,       // 如 ["postgres", "postgresql"]
    pub is_compiled_enabled: bool,      // 反映当前二进制是否编译启用了对应 Cargo feature
    pub unavailable_hint: Option<String>,
}
```

> **核心收益**：macOS `EnginePickerView` 与 `ConnectionFormView` 完全由 Rust 返回的 `list_engine_catalog() -> Vec<EngineCatalogEntry>` 驱动渲染。每完成 `2A/2B/2C` 的一个引擎 crate 并开启 feature，选择页自动点亮为可用状态，零 UI 返工。

#### 4.1.3 本地 SQLite `V007` 不可变迁移（`V007__polymorphic_connection_endpoint.sql`）

严格遵守 `docs/agents/rust-engine.md` 的不可变迁移、自动备份（`*.v6.bak`，权限 `0600`）与 `PRAGMA foreign_keys = OFF -> 重建 -> PRAGMA foreign_key_check -> ON` 规范：

1. **绝不修改 `V001..V006`**；
2. `V007` 在 `connection_profiles` 新增：
   - `endpoint_kind TEXT NOT NULL CHECK (endpoint_kind IN ('tcp', 'local_file', 'cloud_http'))`
   - `endpoint_json TEXT NOT NULL`（完整序列化 `ConnectionEndpoint` JSON）
   - 既有 TCP 存量记录在迁移 SQL 中原地回填 `endpoint_kind = 'tcp'`，并由 `json_object(...)` 或 Rust 侧预迁回填生成标准 `endpoint_json`（推荐采用纯 SQL `json_object` 或在迁移后由 Rust 验证器校验每条记录均可成功反序列化为 `ConnectionEndpoint`，同时将原 `host`/`port`/`username` 列保留为可空冗余展示索引或统一由 `endpoint_json` 承载——为避免双源漂移，**建议 `V007` 采用 12 步表重建将连接端点唯一收口到 `endpoint_kind` + `endpoint_json` + `endpoint_summary` 三列**，彻底杜绝 `host` 列与 `endpoint_json` 不一致！）。
3. 补齐 `fixtures/sqlite/seed_v6.sql`，新增自动化测试覆盖 `v1 -> v7`、`v5 -> v7`、`v6 -> v7` 全路径升级、3 张外键子表零流失及 `v99` 零字节拒写。

---

### 4.2 子阶段 2A：本地嵌入式引擎（SQLite / DuckDB / LibSQL）

#### 4.2.1 `tableray-sqlite`（`ME2-03` · 默认启用 · Tier 1）

| 设计维度 | 精确技术实现 |
|---|---|
| **底层 Crate 与线程模型** | 复用 workspace 已有的 `rusqlite = { version = "0.44", features = ["bundled"] }`（MIT）。每个 `SqliteSession` 启动独立专用 `std::thread` 阻塞执行器，通过 bounded channel 与 Tokio async 世界通信，**绝不阻塞 Tokio async worker 线程**。 |
| **五类会话隔离** | `Browse` / `Query` / `Metadata` / `Apply` 各自打开独立 `rusqlite::Connection`（WAL 模式下支持多读一写并发不互相阻塞）；自动检测并报告 journal mode，不私自强制修改用户文件的 journal mode（防止在只读卷或特殊共享目录报错）。 |
| **原生原语级取消** | `SqliteCancelHandle` 封装 `rusqlite::InterruptHandle`（直接调用 C 层 `sqlite3_interrupt`），支持毫秒级中断长查询与大扫描，并绑定 `SessionGeneration` 防止误中断重连后的新会话。 |
| **原始 `TypedValue` 映射** | 严格按 SQLite 动态存储类解码：`ValueRef::Null -> Null`、`ValueRef::Integer(i) -> Int64(i)`、`ValueRef::Real(f) -> Decimal { raw: format_exact_f64(f), scale }`（或保留 IEEE 754 精确十进制串，防往返精度丢失）、`ValueRef::Text(b) -> from_text_with_threshold`（无效 UTF-8 走 `Unknown { raw_bytes, dialect_type: "TEXT(non-utf8)" }`）、`ValueRef::Blob(b) -> Blob / Unloaded`。 |
| **行级并发复核（ADR-0001）** | ① 仅对含**显式主键**的表开放图形行编辑（无显式主键表与 `WITHOUT ROWID` 无 PK 场景保持 `ReadOnly`，与蓝图 §6.1 一致）；② 独立 `Apply` 连接执行 `BEGIN IMMEDIATE`（立即获取 SQLite RESERVED 写锁，在单文件引擎中等价于 `SELECT ... FOR UPDATE` 写序列化）；③ 按主键回读所有已加载非生成列，在 Rust 引擎侧逐格精确比对 `TypedValue`；④ 全部命中后执行参数化 `UPDATE` / `DELETE` / `INSERT` 并 `COMMIT`；任何冲突立即 `ROLLBACK` 并返回三值冲突详情。 |
| **结构快照与单表 DDL 边界** | 通过 `sqlite_master` + `PRAGMA table_xinfo(tbl)`（精确识别 `hidden = 2` 虚拟生成列与 `hidden = 3` 存储生成列并设为只读）+ `PRAGMA index_list` / `index_xinfo` + `PRAGMA foreign_key_list` 采集完整 `TableSchemaSnapshot`；SQLite 原生支持的安全操作（`CREATE TABLE`、`ADD COLUMN`、`RENAME TABLE`、`RENAME COLUMN`、`DROP COLUMN` 3.35+、`CREATE/DROP INDEX`）允许原位执行，涉及列类型修改或约束变更需 12 步重建表的操作统一标记 `HighRisk` 并在阶段二首版封顶为 `PlanOnly`（生成完整 12 步预览 SQL 供审阅复制）。 |
| **`ReadOnlyGuard` 纵深防御** | 以 `OpenFlags::SQLITE_OPEN_READ_ONLY` 打开文件 + 执行 `PRAGMA query_only = ON` 双重锁定；若文件不存在且处于 `ReadOnlyGuard` 则直接报错，绝不隐式创建空文件。 |
| **对象命名空间与 `ATTACH`** | `uses_schema_namespace = false`；`list_databases()` 返回 `PRAGMA database_list`（默认 `main`，兼容已附着库）。 |

#### 4.2.2 `tableray-duckdb`（`ME2-04` · 可选 feature `engine-duckdb` · Tier 2）

| 设计维度 | 精确技术实现 |
|---|---|
| **底层 Crate 与包体治理** | `duckdb = { version = "1.x", features = ["bundled"] }`（MIT）。因 DuckDB C++ 静态库体积约 20–30 MiB，通过独立 Cargo feature `engine-duckdb` 隔离，默认开发构建关闭以保快速增量编译，Release / 全量 CI 开启并纳入包体监控。 |
| **单进程连接锁模型** | 遵守 DuckDB 单进程读写互斥语义：同一 `file_path` 在 `DuckDbDriver` 内部以规范化路径为键维护弱引用 `DuckDbDatabasePool`，共享同一底层 `duckdb::Connection` 实例经 `try_clone()` 派生 `Browse`/`Query`/`Metadata` 会话，避免重复打开同一文件触发文件锁冲突；当用户以 `open_read_only = true` 或 `ReadOnlyGuard` 打开时，使用 `Config::default().access_mode(AccessMode::ReadOnly)`。 |
| **取消与流式批次** | 独立阻塞线程执行查询，通过 `Connection::interrupt_handle()` 实现原生查询取消；按 512 行 / 1 MiB 切分 `TypedBatch`，防止 OLAP 千万行查询撑爆内存。 |
| **复杂列存类型保真** | `HUGEINT` / `UHUGEINT` / `DECIMAL(38, s)` 转精确 `Decimal` 或文本保真表示；`TIMESTAMP_NS` / `TIMESTAMPTZ` 映射 `TypedValue::Temporal` 保留纳秒精度；`LIST` / `STRUCT` / `MAP` / `UNION` 序列化为规范只读表示并标注原始 `dialect_type`，避免截断或强转。 |
| **元数据与能力降级** | 查询 `duckdb_databases()`、`duckdb_schemas()`（`uses_schema_namespace = true`，默认 `main`）、`duckdb_tables()`、`duckdb_views()`、`duckdb_columns()`、`duckdb_constraints()`、`duckdb_indexes()`；因 OLAP 列存更新代价高且无行锁，能力矩阵默认：`browse_data = ReadOnly`、`execute_query = Executable`、`export_data = Executable`、`row_edit = ReadOnly`、`single_table_ddl = PlanOnly`、`cross_env_compare = Unavailable`。 |

#### 4.2.3 `tableray-libsql`（`ME2-05` · 可选 feature `engine-libsql` · Tier 2）

- **双端点统一接入**：
  - `ConnectionEndpoint::LocalFile`：复用 SQLite 兼容本地文件执行通道；
  - `ConnectionEndpoint::CloudHttp`：通过轻量自研或官方 MIT Hrana v2/v3 HTTP over `rustls`（复用 `tableray-transport` 四档证书校验器，携带 Bearer `Authorization` Token）访问 Turso / 自建 `sqld`。
- **语法与元数据复用**：完全共享 SQLite 方言词法、引号、类型亲和性与 `sqlite_master` / `PRAGMA` 目录语义（通过轻量无 I/O 共享模块 `tableray-sqlite-syntax` 或 domain 共享 helper 复用，避免重复维护）。
- **降级契约**：本地文件模式能力对齐 SQLite（Tier 2 标注）；远端 Hrana HTTP 模式在不支持交互式锁事务或无法保证 `BEGIN IMMEDIATE` 跨请求原子性时，自动将 `row_edit` 降级为 `ReadOnly`、`single_table_ddl` 降级为 `PlanOnly`，手写 SQL 仍由 `SafetyProfile` 正交管控。

---

### 4.3 子阶段 2B：同协议衍生库（MariaDB / CockroachDB / Amazon Redshift）

> **核心工程原则**：严禁复制粘贴 `tableray-mysql` / `tableray-postgres` 整套网络与解码代码。采用 **「协议层共享 + `CatalogAdapter` 策略分发」** 模式：同一物理驱动内按 `EngineKind` + 握手探测到的 `ServerFlavor` 路由目录内省、DDL 编译、类型映射与能力分级；若任一衍生适配器代码体量超过约 1,500 行，再按路线图 §4.3 物理拆出 `tableray-mysql-core` / `tableray-pg-core`。

#### 4.3.1 MariaDB 专属适配（`ME2-06` · 目标 Tier 1 / Tier 2）

- **双入口无缝体验**：
  - 在引擎选择页提供独立 `MariaDB` 卡片（`EngineKind::MariaDb`，默认端口 `3306`），同时当用户经 `MySQL` 入口连上 MariaDB 服务器时，握手识别 `ServerFlavor::MariaDb` 后**自动激活 MariaDB `CatalogAdapter`**（在测试横幅与状态栏提示「检测到 MariaDB 11.4，已启用 MariaDB 适配」）。
- **版本分层**：
  - `Tier1Verified`：MariaDB `10.11`（LTS）、`11.4`（LTS）（纳入 Nightly/发版 Docker 矩阵 + 代表性 `TCP RST` 故障注入）；
  - `Tier2CompatibleDegraded`：MariaDB `10.6`、`11.x` 非 LTS 版本。
- **核心兼容与特性适配清单**：
  1. **实例身份与取消**：继续使用阶段一已验证的 `@@GLOBAL.server_id` + `@@GLOBAL.gtid_domain_id` 组合替代 `@@GLOBAL.server_uuid`，确保 `KILL QUERY` 同实例校验严谨无误；
  2. **目录与索引差异**：`STATISTICS` 始终走无 `EXPRESSION`/`IS_VISIBLE` 的安全 SQL；`CHECK_CONSTRAINTS` 在 MariaDB `>= 10.2` 启用，并精准过滤掉由 `JSON` 别名自动生成的 `json_valid(...)` 隐式约束，避免在结构比较与单表设计器中重复噪音；
  3. **MariaDB 专属类型与对象**：原生识别 `UUID`（10.7+）、`INET4`/`INET6`（10.10+）并在 `TypedValue` 中保留原始字符串；将 `SEQUENCE`、`SYSTEM VERSIONED`（时态表）显式记入 `UncoveredSchemaList`，防止误判或漏迁移。

#### 4.3.2 CockroachDB & Amazon Redshift 专属适配（`ME2-07` · 目标 Tier 2）

| 衍生库 | 协议与入口 | 核心适配细节 | `CapabilityMatrix` 契约 |
|---|---|---|---|
| **CockroachDB (`23.x` / `24.x`)** | PG v3 线协议；独立入口 `EngineKind::CockroachDb`（默认端口 `26257`），经 PG 入口连入亦自动路由 | ① 识别 `version()` 中 `CockroachDB CCL v23/v24...`，解析真实版本号而非伪装的 PG 13 协议号；② 目录内省避开缺失/高开销 `pg_catalog` 字段，按需结合 `crdb_internal` 与精简 `pg_catalog` 查询；③ 精确识别分布式序列化重试错误 **`SQLSTATE 40001` (`restart transaction`)**，映射为明确中文诊断与「可安全重新核验后再提交」（**绝不自动重放**，严守 `ADR-0002`）；④ `ReadOnlyGuard` 使用 `SET default_transaction_read_only = on`。 | `browse_data = ReadOnly`<br>`execute_query = Executable`<br>`row_edit = Executable`（仅单表主键 + `FOR UPDATE` 锁定复核）<br>`single_table_ddl = PlanOnly`<br>`cross_env_compare = PlanOnly`（仅同大版本 CRDB，附非基线告警）<br>`export_data / import_data = Executable` |
| **Amazon Redshift** | PG v3 线协议；独立入口 `EngineKind::Redshift`（默认端口 `5439`），经 PG 入口连入亦自动路由 | ① 识别 `version()` 中 `Redshift`；② 彻底绕开 Redshift 缺失的 PG 10+ 系统列（`attgenerated`/`attidentity`/`indnkeyatts`/`relrowsecurity`），改用 `SVV_TABLES`、`SVV_COLUMNS`、`PG_NAMESPACE`、`SVV_ALL_SCHEMAS` 采集库、Schema 与列元数据（兼容外部表/Spectrum 表标注只读）；③ 取消控制通过独立控制连接执行 `CANCEL <pid>`；④ 跳过 Extended Query 不兼容的类型 OID 特性，退回安全文本/已知 OID 解码。 | **分析型只读优先**：<br>`browse_data = ReadOnly`<br>`execute_query = Executable`<br>`export_data = Executable`<br>`row_edit = ReadOnly`<br>`single_table_ddl = PlanOnly`（或 `Unavailable`）<br>`cross_env_compare / import_data = Unavailable` |

---

### 4.4 子阶段 2C：高价值独立协议与分析库（ClickHouse / SQL Server）

#### 4.4.1 `tableray-clickhouse`（`ME2-08` · 可选 feature `engine-clickhouse` · Tier 2）

| 设计维度 | 精确技术实现 |
|---|---|
| **协议与传输安全** | 基于 ClickHouse 官方 HTTP/HTTPS 接口（`ConnectionEndpoint::CloudHttp`，默认端口 `8443` HTTPS / `8123` 本机 HTTP），封装在 `reqwest`（`default-features = false, features = ["rustls-tls", "stream"]`）上，**复用 `tableray-transport` 的四档 `ServerCertVerifier`**（零 `native-tls`/`openssl-sys`）。凭据通过 HTTP Header（`X-ClickHouse-User` / `X-ClickHouse-Key`）发送，严禁拼入 URL QueryString 防止落入代理日志。 |
| **恒定内存流式解码** | 查询默认附加 `FORMAT JSONCompactEachRowWithNamesAndTypes`（首期稳定、人类可诊断且支持流式逐行解析）并预留 `RowBinaryWithNamesAndTypes` 二进制解析扩展点；通过流式行读取器按 **512 行 / 1 MiB** 背压切分为 `TypedBatch`，防止千万行结果 OOM。 |
| **确定性取消机制** | 每次查询注入唯一 `query_id = format!("tr_{}_{}", session_gen.0, run_id)`；`ClickHouseCancelHandle` 向独立 HTTP 请求发送 `KILL QUERY WHERE query_id = '...' SYNC`（并在只读护栏下同样允许发送取消控制指令）。 |
| **类型精度保真** | 完整保留 `Int64`/`UInt64`/`Int128`/`Int256`/`UInt256`/`Decimal(P,S)`/`DateTime64(9, tz)`/`UUID`/`IPv4`/`IPv6`/`LowCardinality(T)`/`Nullable(T)`/`Array`/`Map`/`Tuple` 原始值；超大整数与高精度小数映射至 `TypedValue::Decimal` 或原样 `Text`/`Unknown` 零截断。 |
| **元数据与只读护栏** | 查询 `system.databases`、`system.tables`（展示引擎如 `MergeTree` / `ReplacingMergeTree` / `View` / `MaterializedView`）、`system.columns`、`SHOW CREATE TABLE`；`ReadOnlyGuard` 下每次请求注入 `readonly=1` 参数（ClickHouse 服务端原生强制只读）；因无 OLTP 行锁语义，**`row_edit` 固定 `ReadOnly`**（严禁后台伪造 `ALTER TABLE ... UPDATE` mutation），`single_table_ddl = PlanOnly`，`browse_data / execute_query / export_data` 完整可用。 |

#### 4.4.2 `tableray-mssql`（`ME2-09` · 可选 feature `engine-mssql` · 目标 Tier 1 / Tier 2）

| 设计维度 | 精确技术实现 |
|---|---|
| **底层驱动与通道安全** | 采用 `tiberius`（MIT/Apache-2.0，纯 Rust TDS 7.3+ / 7.4 协议，`default-features = false, features = ["rustls", "chrono", "rust_decimal", "tds73"]`）+ `tokio-util`；复用 `tableray-transport` 的四档 `rustls` TLS 校验器与 OpenSSH 隧道（`ADR-0011`），显式阻断不安全旧版 TLS 静默降级。 |
| **三层命名空间零改造复用** | 天然匹配 TableRay 既有三层 `ObjectIdentity`（`database.schema.table`，`uses_schema_namespace = true`，`default_schema_name = Some("dbo")`），直接复用 PostgreSQL 侧栏对象树、快速搜索与结构快照展示逻辑！ |
| **目录内省（SQL Server 2017 / 2019 / 2022）** | 握手探测 `@@VERSION`、`SERVERPROPERTY('ProductVersion')`、`SERVERPROPERTY('EngineEdition')`（区分 SQL Server / Azure SQL）、`@@SPID`、`@@SERVERNAME`、`DB_NAME()`；元数据直查 `sys.databases`、`sys.schemas`、`sys.tables`、`sys.views`、`sys.columns`、`sys.types`、`sys.indexes`、`sys.index_columns`、`sys.foreign_keys`、`sys.check_constraints`、`sys.computed_columns`（精确识别计算列并标为只读）。 |
| **行级并发复核（ADR-0001 等价实现）** | 独立 `Apply` 会话执行 `SET TRANSACTION ISOLATION LEVEL READ COMMITTED; BEGIN TRAN;` → `SELECT <cols> FROM [schema].[table] WITH (UPDLOCK, ROWLOCK) WHERE <pk>` 锁定并回读全部已加载非计算列 → 精确比对 `TypedValue` → `UPDATE`/`DELETE`/`INSERT` → `COMMIT TRAN`（断线即按 `ADR-0002` 生成对象级 `VerificationItem`）。 |
| **取消与类型映射** | `MssqlCancelHandle` 优先通过独立控制连接核验 `@@SERVERNAME` 一致后执行 `KILL <spid>`（兼容 TDS Attention Packet）；精确解码 `BIGINT`/`DECIMAL`/`NUMERIC`/`MONEY`/`SMALLMONEY`/`DATETIME2(7)`/`DATETIMEOFFSET`/`UNIQUEIDENTIFIER`/`VARBINARY`/`NVARCHAR`/`XML`，标识符使用 `[ident]`（内部 `]` 转义为 `]]`），参数占位符 `@P1, @P2, ...`。 |
| **`ReadOnlyGuard` 与支持等级** | 客户端禁用全部写入口 + `Apply` 会话零往返硬门控 + TDS 登录设置 `ApplicationIntent=ReadOnly`（对 AlwaysOn 只读副本亦天然生效）；SQL Server 2019 / 2022 经容器矩阵验证后评定 `Tier1Verified`（DDL 首版可先 `PlanOnly` 或白名单渐进开放），2017 及 Azure SQL 评定 `Tier2CompatibleDegraded`。 |

---

## 5. UniFFI 边界、Cargo Feature 装配与工程守卫

### 5.1 UniFFI `tableray_ffi_v1` 增量契约

严格遵守 [ADR-0003](adr/0003-uniffi-pull-event-stream-and-opaque-batch-payload.md) 零逐格跨 FFI 原则，增量扩展以下记录与方法（变更后统一运行 `./scripts/gen-bindings.sh`）：

1. **`FfiEngineKind`**：扩充为 10 个稳定引擎家族枚举（`MySql`、`Postgres`、`MariaDb`、`Sqlite`、`DuckDb`、`LibSql`、`CockroachDb`、`Redshift`、`ClickHouse`、`Mssql`）。
2. **`FfiConnectionEndpoint`**（Enum with associated data）：`Tcp { ... }`、`LocalFile { ... }`、`CloudHttp { ... }`，替换 `FfiConnectionProfile` / `FfiProfileDraft` / `FfiSessionConnectRequest` 中扁平 TCP 字段。
3. **`FfiEngineCatalogEntry`** & `list_engine_catalog() -> Vec<FfiEngineCatalogEntry>`：向 Swift 壳层暴露完整引擎选择页元数据（分类、端点类型、默认端口、别名、URI schemes、是否编译启用、分析只读标记）。
4. **`parse_connection_uri(uri: String) -> Result<FfiParsedConnectionUri, FfiEngineError>`**：将连接 URI 解析逻辑收口在 Rust `tableray-domain` 纯函数中，保证所有平台解析一致、密码不落盘、非法 scheme 返回清晰中文提示。

### 5.2 Cargo Features、编译体积与性能预算

| Feature 组合 | 包含驱动 | 适用场景 | 性能与包体红线 |
|---|---|---|---|
| `default` | `engine-mysql` + `engine-postgres` + `engine-sqlite`（含 MariaDB / CockroachDB / Redshift 适配器） | 日常开发、PR 快轨、轻量默认包 | 冷启动 $\le 1.5\text{ s}$；空闲内存 $\le 180\text{ MiB}$；相对 1.0 `.app` 增量 $\le 5\text{ MiB}$ |
| `engines-analytical` | `default` + `engine-duckdb` + `engine-clickhouse` | 数据分析与本地 DuckDB 场景 | CI 持续采集并上报二进制体积与冷启动耗时，禁止静默退化 |
| `engines-all` | 全部阶段二引擎（含 `engine-libsql` + `engine-mssql`） | Nightly 矩阵与正式多引擎 Release 包 | 全部通过 `cargo-deny`（零 GPL/AGPL）与 `check-boundaries.sh` |

### 5.3 `scripts/check-boundaries.sh` 升级清单

1. **允许依赖白名单扩展**：注册 `tableray-sqlite`、`tableray-duckdb`、`tableray-libsql`、`tableray-clickhouse`、`tableray-mssql` 为 `CLOSED` 驱动 crate（仅允许依赖 `tableray-domain` 及按需 `tableray-transport`，严禁驱动间交叉依赖，严禁 `tableray-runtime` 依赖任何驱动）。
2. **`tableray-runtime` 零引擎分支守卫通用化**：将现有正则 `\bEngineKind::(MySql|Postgres)\b` 升级为 **`\bEngineKind::[A-Z][A-Za-z0-9_]*\b`**，永久阻断任何未来新增引擎在 `runtime/src/` 非测试代码中出现硬编码分支。
3. **无 I/O 与无 OpenSSL 守卫升级**：`domain_forbidden` 增补 `duckdb`、`libsql`、`reqwest`、`tiberius`；`workspace_forbidden` 持续锁死 `openssl-sys`、`native-tls`、`libmysqlclient`、`mysqlclient-sys`。

---

## 6. 开发卡拆解与逐卡验收标准（`ME2-00` ～ `ME2-10`）

每轮实现严格聚焦**单张开发卡**，完成后立即运行对应门禁并回写第 8 节动态执行台账：

```mermaid
flowchart LR
    M0["ME2-00\n上游文档同步\n与 ADR-0015"] --> M1["ME2-01\nConnectionEndpoint\nV007 与 URI 解析"]
    M1 --> M2["ME2-02\n两步式引擎选择页\n与多态配置弹窗"]

    M2 --> M3["ME2-03\ntableray-sqlite\n(Tier 1 默认)"]
    M2 --> M6["ME2-06\nMariaDB 专属适配\n(Tier 1/2)"]
    M2 --> M7["ME2-07\nCockroachDB &\nRedshift 适配"]
    M2 --> M8["ME2-08\ntableray-clickhouse\n(HTTP 流式)"]
    M2 --> M9["ME2-09\ntableray-mssql\n(TDS 驱动)"]

    M3 --> M4["ME2-04\ntableray-duckdb\n(feature)"]
    M3 --> M5["ME2-05\ntableray-libsql\n(文件/Turso)"]

    M4 --> M10["ME2-10\n阶段二多引擎矩阵\n包体守卫与签收"]
    M5 --> M10
    M6 --> M10
    M7 --> M10
    M8 --> M10
    M9 --> M10
```

### `ME2-00` 上游权威文档同步与 `ADR-0015` 立项
- **前置依赖**：无（阶段二绝对前置门禁）。
- **涉及文件**：`docs/adr/0015-polymorphic-connection-endpoint-and-two-step-engine-picker.md`、`GLOSSARY.md`、`blueprint.md`、`DESIGN.md`、`dev-landing.md`。
- **核心交付**：
  1. 撰写 `ADR-0015`：固化多态 `ConnectionEndpoint`（`Tcp` / `LocalFile` / `CloudHttp`）、本地文件 `ObjectIdentity` 规则、嵌入式库 `BEGIN IMMEDIATE` 等价并发复核语义、OLAP 只读降级铁律与 SQLite `V007` 端点收口策略；
  2. 同步 `GLOSSARY.md`（新增「连接端点」「嵌入式引擎」「连接 URI 导入」术语）；
  3. 同步 `blueprint.md`（扩展阶段二引擎范围、能力矩阵边界与 `V007` 存储契约）；
  4. 同步 `DESIGN.md`（新增 §5.1「新建连接两步流与引擎选择页规范」、引擎图标资产与明暗高对比度规则）；
  5. 同步 `dev-landing.md`（更新 Crate DAG、Cargo features 与多引擎测试矩阵）。
- **验收标准**：五份文档交叉引用一致、对外文案零竞品名称、符合 `AGENTS.md` 权威层级。

### `ME2-01` 多态 `ConnectionEndpoint`、引擎目录、URI 解析与 `V007` 迁移
- **前置依赖**：`ME2-00`。
- **涉及文件**：`engine/crates/domain/src/{identity,connection,spi,uri,lib}.rs`、`engine/crates/runtime/migrations/V007__polymorphic_connection_endpoint.sql`、`engine/crates/runtime/src/{storage/mod,connection/mod,session/mod,lib}.rs`、`fixtures/sqlite/seed_v6.sql`、`scripts/check-boundaries.sh`。
- **核心交付**：
  1. 落地 `EngineKind`（10 引擎枚举）、`EndpointKind`、`EngineCategory`、`ConnectionEndpoint`、`EngineCatalogEntry` 及纯函数 `parse_connection_uri`（覆盖全 10 种 scheme 与恶意/畸形 URI 边界单测）；
  2. 落地不可变迁移 `V007__polymorphic_connection_endpoint.sql` 与 `seed_v6.sql` 升级测试（验证 `v1/v5/v6 -> v7` 零数据丢失、`0600` 备份、外键子表行数守恒与 `v99` 拒写）；
  3. 升级 `SanitizedProfileBundle` 至 `schema_v = 3` 并兼容读取 `schema_v ∈ {1, 2, 3}`；
  4. 升级 `scripts/check-boundaries.sh` 通用 `EngineKind::[A-Z]` 零分支守卫。
- **验收标准**：`./scripts/check.sh --engine-only` 与 `./scripts/test-dbs.sh --all` 全绿。

### `ME2-02` macOS 新建连接两步流（引擎选择页 + 动态配置弹窗 + 图标资产）
- **前置依赖**：`ME2-01`。
- **涉及文件**：`engine/crates/ffi/src/*.rs`、`icon/TableRayUI.xcassets/`、`apps/macos/Packages/TableRayApp/Sources/TableRayApp/ConnectionCenter/{EnginePickerView,EnginePickerCard,ConnectionUriImportPopover,ConnectionEndpointFormSections,ConnectionFormView,ConnectionFormSections,ConnectionCenterView,ConnectionCenterState,ConnectionCenterView+Actions,ConnectionLauncherRow}.swift`、`DesignSystem/EngineIconBadge.swift`、`Services/EngineDriverDescriptor.swift`、`Tests/**`。
- **核心交付**：
  1. 刷新 UniFFI 契约暴露 `FfiConnectionEndpoint`、`list_engine_catalog` 与 `parse_connection_uri`；
  2. 落地 `EnginePickerView`（自动聚焦搜索 + 别名过滤 + 分类胶囊 + 3 列 L2 自适应网格 + 常用快捷行 + URI 导入入口 + `↑↓←→`/`↵`/`Esc` 键盘流 + 中文 IME 保护）；
  3. 升级 `ConnectionFormView` 为两步流 Step 2：顶部固定引擎身份徽章 + 新建态 `← 更换引擎` 智能返航 + `Tcp` / `LocalFile`（`NSOpenPanel`/`NSSavePanel`） / `CloudHttp` 三套动态端点表单区块；
  4. 升级 `ConnectionLauncherRow`、搜索过滤与删除确认提示支持多态端点展示；
  5. 为全部 10 种引擎配置适配浅色/深色/高对比度的原生矢量图标组件，并补齐 Swift 单元测试（状态机流转、返回字段保留策略、URI 导入、端点表单校验、搜索别名匹配）。
- **验收标准**：`./scripts/check.sh`（`swiftformat`、`swiftlint --strict`、`swift test`、`gen-bindings.sh --check`）全绿；在三窗口断点 × 四种外观下核验两步流视觉与键盘交互。

### `ME2-03` `tableray-sqlite` 驱动与本地文件端到端闭环（2A · Tier 1）
- **前置依赖**：`ME2-02`。
- **涉及文件**：`engine/crates/sqlite/**`、`engine/Cargo.toml`、`engine/crates/ffi/src/lib.rs`、`fixtures/sqlite/`、`scripts/check-boundaries.sh`。
- **核心交付**：
  1. 新建 `tableray-sqlite`（默认启用，`rusqlite` bundled MIT），实现专用阻塞线程会话、`InterruptHandle` 取消、6-SPI 完整适配器；
  2. 实现 `BEGIN IMMEDIATE` + 主键回读 `TypedValue` 并发复核（`ADR-0001`）、`PRAGMA table_xinfo` 生成列识别、`SQLITE_OPEN_READ_ONLY` + `PRAGMA query_only = ON` 只读护栏；
  3. 实现 SQLite 单表 DDL（安全原位变更可执行、表重建项 `PlanOnly` 预览）与同版本结构比较；
  4. 在 PR 快轨无容器毫秒级验收中覆盖 SQLite 浏览、查询、取消、行编辑、并发冲突拦截、只读护栏、导出导入与结构快照。
- **验收标准**：`./scripts/check.sh` 全绿，`cargo test -p tableray-sqlite` 与 `tableray-acceptance --suite sqlite` 全绿。

### `ME2-04` `tableray-duckdb` 嵌入式分析驱动（2A · Feature · Tier 2）
- **前置依赖**：`ME2-03`。
- **涉及文件**：`engine/crates/duckdb/**`、`engine/Cargo.toml`、`engine/crates/ffi/src/lib.rs`、`fixtures/duckdb/`。
- **核心交付**：
  1. 在 `engine-duckdb` Cargo feature 后新建 `tableray-duckdb`；
  2. 实现同文件 `Connection::try_clone()` 单进程连接复用、`AccessMode::ReadOnly` 只读保护、`interrupt()` 取消与 512 行/1 MiB 流式批次；
  3. 实现 `HUGEINT` / `DECIMAL` / `TIMESTAMP_NS` / `LIST` / `STRUCT` / `MAP` 无损只读解码与 `duckdb_*()` 目录内省；
  4. 锁定 OLAP 降级策略（`row_edit = ReadOnly`、`single_table_ddl = PlanOnly`）。
- **验收标准**：`cargo test --features engine-duckdb -p tableray-duckdb` 与合成 `.duckdb` 文件回归全绿，记录并报告二进制体积增量。

### `ME2-05` `tableray-libsql` 驱动（2A · Feature · 本地文件 & Turso HTTP）
- **前置依赖**：`ME2-03`。
- **涉及文件**：`engine/crates/libsql/**`、`engine/Cargo.toml`、`engine/crates/ffi/src/lib.rs`。
- **核心交付**：
  1. 在 `engine-libsql` feature 后实现本地文件与远端 Hrana HTTP（`rustls` 四档校验 + Keychain Auth Token）双端点接入；
  2. 复用 SQLite 方言语法与目录内省，远端无交互式锁事务场景自动降级 `row_edit = ReadOnly`。
- **验收标准**：本地文件模式全绿；本地 Docker `sqld` 容器集成验收全绿（缺失容器如实标注未验证）。

### `ME2-06` MariaDB 专属适配（2B · MySQL 协议复用 · Tier 1/2）
- **前置依赖**：`ME2-02`。
- **涉及文件**：`engine/crates/mysql/src/{adapter,session,metadata,schema,ddl_planner,dump,lib}.rs`。
- **核心交付**：
  1. 在 `tableray-mysql` 内抽象 `CatalogAdapter` 并注册 `EngineKind::MariaDb` 独立入口（同时兼容从 `MySQL` 入口连入自动切换）；
  2. 适配 MariaDB 10.6 / 10.11 / 11.4 的 `server_id + gtid_domain_id` 取消校验、`JSON`/`CHECK(json_valid)` 去重、`UUID`/`INET4`/`INET6` 解码及 `SEQUENCE`/系统版本表 `UncoveredSchemaList`；
  3. 针对 `mariadb:10.11` 与 `mariadb:11.4` 补齐读写、并发冲突、`TCP RST` 故障注入与结构快照容器验收。
- **验收标准**：`mariadb:10.11` / `11.4` 容器矩阵全绿，既有 MySQL 5.7/8.0/8.4/9.1 零回归。

### `ME2-07` CockroachDB & Amazon Redshift 专属适配（2B · PG 协议复用 · Tier 2）
- **前置依赖**：`ME2-02`。
- **涉及文件**：`engine/crates/postgres/src/{adapter,session,metadata,schema,lib}.rs`。
- **核心交付**：
  1. 在 `tableray-postgres` 内抽象 `CatalogAdapter` 并注册 `EngineKind::CockroachDb` 与 `EngineKind::Redshift` 独立入口；
  2. CockroachDB：实现 `crdb_internal` 兼容目录查询、`SQLSTATE 40001` 分类提示（绝不自动重放）与 `cockroachdb/cockroach:v24.x` 容器验收；
  3. Amazon Redshift：实现 `SVV_TABLES`/`SVV_COLUMNS` 目录查询、`CANCEL <pid>` 与分析只读降级，并附离线模拟协议/SQL 路由全覆盖单测（无 AWS 实机集群时如实标注「云端实机未验证」）。
- **验收标准**：PG 12–18 零回归；CockroachDB 容器验收全绿；Redshift 离线路由与降级单测全绿。

### `ME2-08` `tableray-clickhouse` HTTP 流式分析驱动（2C · Feature · Tier 2）
- **前置依赖**：`ME2-02`。
- **涉及文件**：`engine/crates/clickhouse/**`、`engine/Cargo.toml`、`engine/crates/ffi/src/lib.rs`。
- **核心交付**：
  1. 在 `engine-clickhouse` feature 后落地基于 `reqwest`（`rustls-tls` 共享四档校验器）的流式客户端与 Header 认证；
  2. 实现恒定内存 512 行/1 MiB 流式解码、确定性 `query_id` + `KILL QUERY ... SYNC` 取消、`system.*` 目录采集、`readonly=1` 只读护栏与 OLAP `row_edit = ReadOnly` 降级；
  3. 补齐 `clickhouse/clickhouse-server:24.8` 容器验收（含复杂类型保真、大结果截断、取消与导出）。
- **验收标准**：`clickhouse/clickhouse-server:24.8` 集成验收全绿，零 `native-tls`/`openssl-sys`。

### `ME2-09` `tableray-mssql` TDS 驱动（2C · Feature · Tier 1/2）
- **前置依赖**：`ME2-02`。
- **涉及文件**：`engine/crates/mssql/**`、`engine/Cargo.toml`、`engine/crates/ffi/src/lib.rs`。
- **核心交付**：
  1. 在 `engine-mssql` feature 后落地 `tiberius` + `rustls` + OpenSSH 隧道连接；
  2. 实现三层命名空间 `database.schema.table`（默认 `dbo`）、`sys.*` 目录与计算列只读识别；
  3. 实现 `WITH (UPDLOCK, ROWLOCK)` 等价 `ADR-0001` 行级并发复核、`KILL <@@SPID>` 取消与 `ApplicationIntent=ReadOnly` 护栏；
  4. 补齐 `mcr.microsoft.com/mssql/server:2022-latest` 容器验收（若 Apple Silicon 环境需仿真或不可用，按实测情况记录并在 CI x86_64 节点验证）。
- **验收标准**：`cargo test --features engine-mssql -p tableray-mssql` 与 SQL Server 容器验收全绿。

### `ME2-10` 阶段二全量多引擎验收矩阵、包体冷启动门禁与签收
- **前置依赖**：`ME2-03` ～ `ME2-09`。
- **涉及文件**：`scripts/test-dbs-phase2.sh`、`.github/workflows/multi-engine-phase2-matrix.yml`、`engine/crates/acceptance/src/me2_matrix.rs`、`docs/acceptance/ME2.md`。
- **核心交付**：
  1. 将 SQLite 无容器回归纳入 PR 快轨 `./scripts/check.sh`；
  2. 落地阶段二全引擎 Nightly/发版矩阵脚本与工作流（SQLite + DuckDB + LibSQL + MariaDB 10.11/11.4 + CockroachDB + ClickHouse + SQL Server）；
  3. 实测并记录 `default` 与 `engines-all` 两种构建的二进制体积、冷启动耗时与空闲内存；
  4. 产出三维验收报告 `docs/acceptance/ME2.md`（专业能力 + 原生两步连接交互 + Rust 核心与包体证据）并完成本计划第 8 节签收。
- **验收标准**：`./scripts/check.sh`、`./scripts/test-dbs.sh --all` 与阶段二矩阵全绿，缺失云端实机项（如 Amazon Redshift）如实标注「未验证」。

---

## 7. 风险台账与缓解措施

| 风险项 | 严重度 | 触发场景 | 预防与缓解措施 |
|---|---|---|---|
| **SQLite `V007` 端点迁移破坏旧 TCP 配置或外键子表** | 极高 | `V006` 存量库升级到 `V007` 时字段遗漏或触发 `ON DELETE CASCADE` | 沿用 `V006` 事务外关 FK + `PRAGMA foreign_key_check` 模板；迁移前自动创建 `0600` 备份；`seed_v6.sql` 覆盖全量断言 |
| **新建连接两步流增加熟手操作步数导致效率回退** | 中 | 每天重复创建 MySQL/PG 连接的用户多点一次 | 打开 Step 1 自动聚焦搜索框，输入 2 字母 + `↵` 或直接双击「常用引擎」卡片即可在 1 秒内进入 Step 2；同时提供 `从连接 URI 导入…` 一键直填 |
| **DuckDB 静态库与多驱动导致 `.app` 包体与冷启动超标** | 高 | 默认启用全部可选 C++/网络驱动 | 默认包仅编译 `mysql + postgres + sqlite`；`duckdb` / `libsql` / `clickhouse` / `mssql` 独立 feature 隔离并在 `ME2-10` 设体积/冷启动红线门禁 |
| **DuckDB 单进程多会话打开同一文件报锁冲突** | 高 | `Browse`、`Query`、`Metadata` 各自 `Connection::open(path)` | 在 `DuckDbDriver` 内部按规范路径复用底层句柄并调用 `try_clone()`，只读模式统一 `AccessMode::ReadOnly` |
| **SQLite 阻塞 I/O 拖死 Tokio 运行时导致界面假死** | 高 | 大表查询或长时间扫描直接在 async task 上调用 `rusqlite` | 每个嵌入式会话绑定独立 `std::thread` 执行器与 `InterruptHandle` 原语取消 |
| **OLAP 引擎（ClickHouse / DuckDB / Redshift）误开放行编辑引发灾难性重写** | 极高 | 未做引擎能力封顶导致点击单元格改值触发 mutation | `CapabilityMatrix` 强制将 OLAP 引擎 `row_edit = ReadOnly` + `tableray-runtime` 写入口零往返硬拦截 |
| **连接 URI 导入或本地文件路径泄露敏感信息到日志** | 高 | 日志打印含密码的 URI 或用户私有目录路径 | `parse_connection_uri` 产出后立即以 `EphemeralCredential` 隔离密码，`Debug` 输出强制脱敏；本地文件 `account_context` 采用路径摘要哈希 |
| **SQL Server / Redshift 本机 ARM64 实测环境受限** | 中 | ARM64 Mac 上无原生 Redshift 集群或 MSSQL 镜像需仿真 | 严守 `AGENTS.md` 诚实交付红线：CI x86_64 跑 MSSQL 实机容器，Redshift 离线单测覆盖并在 `docs/acceptance/ME2.md` 如实标注云端实机「未验证」 |

---

## 8. 动态执行台账

> 每完成一张开发卡，按 `AGENTS.md` 要求原位更新完成状态、实测证据、验收文档链接与阻断项。

| 开发卡 | 所属批次 | 标题 | 状态 | 验证证据与验收文档 | 阻断项 / 备注 |
|---|---|---|---|---|---|
| `ME2-00` | `2-Base` | 上游权威文档同步与 `ADR-0015` 立项 | `已完成` | [ADR-0015](adr/0015-polymorphic-connection-endpoint-and-two-step-engine-picker.md) · [GLOSSARY.md](../GLOSSARY.md) · [blueprint.md](../blueprint.md) · [DESIGN.md](../DESIGN.md) · [dev-landing.md](../dev-landing.md) 全部同步 | 编码前置门禁已清空 |
| `ME2-01` | `2-Base` | 多态 `ConnectionEndpoint`、引擎目录、URI 解析与 `V007` 迁移 | `已完成` | `cargo clippy --workspace --all-targets -- -D warnings` · `./scripts/check-boundaries.sh`（通用 `EngineKind::[A-Z]` 零分支守卫）· `cargo test --workspace`（`domain` 32/32、`runtime` 42/42 含 `v1/v4/v5/v6 -> v7` 与 `v99` 拒写、`schema_v=1/2/3` 互操作）全绿 | FFI 与 Swift 绑定留在 `ME2-02` 同步升级 |
| `ME2-02` | `2-Base` | macOS 新建连接两步流（引擎选择页 + 动态配置弹窗 + 图标资产） | `已完成` | `./scripts/gen-bindings.sh` 零漂移 · `swiftformat --lint`（0/229）· `swiftlint lint --strict`（0 违规/228）· `swift test`（34 XCTest 含 `MultiEnginePhase2Tests` 5/5 + 91 Swift Testing 全绿） | 桌面三断点 × 四外观真机截图目视审查待人工 GUI 核验 |
| `ME2-03` | `2A` | `tableray-sqlite` 驱动与本地文件端到端闭环（Tier 1 默认） | `已完成` | `tableray-sqlite`（`rusqlite 0.44` 独立线程 actor + `sqlite3_interrupt` 原语取消 + `BEGIN IMMEDIATE` 行级并发复核 + `ReadOnlyGuard` 双重只读锁 + 完整 6-SPI）· `Dialect*Meta::Generic` 扩展 · `cargo clippy --workspace --all-targets -- -D warnings` · `./scripts/check-boundaries.sh` · `cargo test --workspace`（`tableray-sqlite` 4/4 全绿）· Swift FFI 端到端闭环全绿 | 无阻断项；默认启用 `engine-sqlite` feature |
| `ME2-04` | `2A` | `tableray-duckdb` 嵌入式分析驱动（Feature · Tier 2） | `阻断` | `EngineKind::DuckDb` 目录项、URI 解析（`duckdb://`）、引擎选择页卡片与 `Unavailable` 提示已完整接入 | 离线环境 Cargo 缓存无 `duckdb` crate（需联网拉取 `crates.io` 依赖后落地） |
| `ME2-05` | `2A` | `tableray-libsql` 驱动（Feature · 本地文件 & Turso HTTP） | `已完成` | `tableray-libsql`（可选 feature `engine-libsql`，零新增外部依赖，支持 `LocalFile` + 纯 Rust Hrana v2 `/v2/pipeline` + `tableray-transport` 四档 `rustls` 校验 + Bearer Token + 远端 `row_edit = ReadOnly`）· `cargo clippy --workspace --all-targets --all-features -- -D warnings` · `cargo test --workspace --all-features` 全绿 | 本地 `sqld` 实机 Docker 容器验收待 `ME2-10` 矩阵验证（离线双模式与 Mock Hrana 闭环已全绿） |
| `ME2-06` | `2B` | MariaDB 专属适配（MySQL 协议复用 · Tier 1/2） | `已完成` | `tableray-mysql::adapter`（零重复协议复用 + `mariadb_registration()` 6-SPI 一致性 + `json_valid(...)` 隐式约束过滤 + `WITH SYSTEM VERSIONING`/`SEQUENCE` 显式未覆盖 + `UUID`/`INET4`/`INET6` 文本保真）· `cargo clippy --workspace --all-targets -- -D warnings` · `./scripts/check-boundaries.sh` · `cargo test --workspace` 全绿 | `mariadb:10.11`/`11.4` 实机 Docker 容器验证并入 `ME2-10` 矩阵检验 |
| `ME2-07` | `2B` | CockroachDB & Amazon Redshift 专属适配（PG 协议复用 · Tier 2） | `已完成` | `tableray-postgres::adapter`（`cockroach_registration()` + `redshift_registration()` 零重复复用、`SQLSTATE 40001` 非自动重放冲突归类、Redshift `SVV_TABLES`/`SVV_COLUMNS` 与 `CANCEL <pid>` 路由及分析只读降级）· `cargo clippy --workspace --all-targets -- -D warnings` · `./scripts/check-boundaries.sh` · `cargo test --workspace` 全绿 | CockroachDB 容器验收并入 `ME2-10`；Amazon Redshift 云端实机集群按计划标注「云端实机未验证」 |
| `ME2-08` | `2C` | `tableray-clickhouse` HTTP 流式分析驱动（Feature · Tier 2） | `已完成` | `tableray-clickhouse`（可选 feature `engine-clickhouse`，复用 `tableray-transport::http` 纯 Rust HTTP/1.1 + 四档 `rustls` 流式分块客户端，零 `openssl-sys`/`native-tls`，Header-only 认证、`readonly=1`、`query_id` + `KILL QUERY ... SYNC`、`JSONCompactEachRowWithNamesAndTypes` 512行/1MiB 恒定内存流式解码、OLAP `row_edit = ReadOnly`）· `cargo clippy --workspace --all-targets --all-features -- -D warnings` · `cargo test --workspace --all-features` 全绿 | `clickhouse/clickhouse-server:24.8` 实机容器验收并入 `ME2-10` 矩阵检验 |
| `ME2-09` | `2C` | `tableray-mssql` TDS 驱动（Feature · Tier 1/2） | `阻断` | `EngineKind::Mssql` 目录项、URI 解析（`mssql://` / `sqlserver://`）、引擎选择页卡片与 `Unavailable` 提示已完整接入 | 离线环境 Cargo 缓存无 `tiberius` crate（需联网拉取 `crates.io` 依赖后落地） |
| `ME2-10` | `收口` | 阶段二全量多引擎验收矩阵、包体冷启动门禁与三维签收 | `已完成（部分实机/离线项未验证）` | [ME2.md](acceptance/ME2.md) · `scripts/test-dbs-phase2.sh` · `.github/workflows/multi-engine-phase2-matrix.yml` · `tableray-acceptance --suite me2-sqlite`（`cold_start_ms=11`, `total_ms=19`）· Release 体积实测（`default` dylib 17M / staticlib 70M；`engines-all` dylib 17M / staticlib 72M）· `cargo-deny` / `clippy` / `check-boundaries.sh` / `gen-bindings.sh --check` / `cargo test --all-features` / `swiftformat` / `swiftlint --strict` / `swift test` 全绿 | 本地 Docker 守护进程未启动（容器矩阵未在本机实跑）；Amazon Redshift 云端实机、桌面三断点×四外观 GUI 截图、`ME2-04`/`ME2-09` 外部 crate 如实标为未验证/阻断 |
