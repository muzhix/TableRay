# TableRay 产品与架构蓝图

> macOS 原生数据库客户端与无界面核心引擎：连接与环境治理 · 会话与查询执行 · 数据浏览与受控编辑 · 结构快照与跨环境比较 · 数据交换与任务中心 · 工作区与原生交互

| 元信息 | 内容 |
|---|---|
| **文档版本** | `Blueprint V1.2` |
| **编制日期** | `2026-12-26`（将 **PostgreSQL 17** 纳入 1.0 首发双引擎基线，补齐三层命名空间 `database.schema.object`、`InTransactionAborted` 事务中止态、同方言跨环境比较及 PG 规范化/取消/只读会话语义） |
| **前序与配套文档** | [需求.md](file:///Users/hanbd/Code/project-tableray/TableRay/需求.md)（原始构想 v3） · [GLOSSARY.md](file:///Users/hanbd/Code/project-tableray/TableRay/GLOSSARY.md) · [ADR-0001](file:///Users/hanbd/Code/project-tableray/TableRay/docs/adr/0001-row-level-loaded-column-conflict-verification.md) · [ADR-0002](file:///Users/hanbd/Code/project-tableray/TableRay/docs/adr/0002-verification-items-and-object-write-gating.md) |
| **文档状态** | `已定型` |

---

## 0. 一句话

**TableRay 面向同时维护多套环境的后端与全栈开发者，以「连接与环境治理」确立全链路唯一目标身份，由独立无界面核心引擎统一承接「会话与查询执行」「数据浏览与受控编辑」「结构快照与跨环境比较」「数据交换与任务中心」四大领域能力，并经由键盘优先的 macOS 原生交互壳层呈现渐进式工作区，让开发者在同一上下文内完成毫秒级查数、安全暂存改数、并发冲突核验与发布前跨环境迁移脚本交付，同时天然支持离线使用、无界面测试及未来 CLI/自动化复用。**

---

## 1. 设计思路

### 1.1 核心职责拆分

TableRay 围绕两条根本架构张力划分系统边界：

1. **交互展示与数据语义分离**：原生桌面壳层只负责窗口管理、焦点流转、快捷键路由、可视渲染与可访问性；所有连接真实状态、原始强类型值、事务与取消代次、差异计划及执行回执全部收敛于无界面核心引擎。引擎脱离界面即可独立运行完整验收，避免业务逻辑散落于视图层。
2. **高频只读提速与受控变更护栏分离**：高频查表、筛选、行详情预览与手写只读查询追求最短键盘路径与即时反馈；凡涉及数据修改、结构演进与跨环境差异交付，一律进入“本地暂存 → 目标绑定审查 → 前置复核 → 分步回执”的受控路径，绝不以牺牲写入安全换取点击步数。

| 维度 | 原生交互壳层（Desktop Shell） | 无界面核心引擎（Core Engine） |
|---|---|---|
| **核心职责** | 窗口与标签组织、键盘焦点、视图复用渲染、系统凭据与文件选择器桥接、可访问性 | 连接生命周期、物理会话隔离、原始值解码、查询调度与取消、快照差异、不可变变更计划、流式读写与审计回执 |
| **状态归属** | 视图滚动位置、选区、面板展开态、输入框草稿 | 会话真实状态、服务端事务状态、结果批次缓冲、提交计划与待核实任务状态 |
| **明确禁止** | 根据格式化显示文本反推写入语句；自行推断服务端事务或取消结果；持久记录明文凭据 | 依赖窗口/UI 生命周期存在；在未收到确认时自动重放写入；以模糊日志掩盖未知终态 |

### 1.2 设计原则

1. **身份绑定高于便捷猜测**：所有展示、草稿、比较和计划均强制绑定完整目标身份 `(连接, 配置修订, 账号上下文, 库, Schema 命名空间, 对象, 快照版本)`。切换环境、修改配置、反转比较方向或发生元数据漂移后，旧计划立即失效，禁止沿用“上次活动连接”作为写入目标。
2. **概念最小化与机制复用**：表结构设计（T04）与跨环境结构比较（T05）共享同一套强类型 `SchemaSnapshot` 骨架与方言 SQL 发射原语，并分别服务于受控原位 `SingleTableDdlPlan` 与跨环境确定性 `SchemaDiff → MigrationPlan`；菜单、快捷键、工具栏与全局检索共用同一份命令定义与可用性判定。
3. **强类型原始值契约**：严格区分 `NULL`、空字符串、未加载值、数据库默认值与截断预览；大整数、高精度小数、时间精度、二进制与未知类型保留原始语义，杜绝显示层截断或格式化污染回写。
4. **预览不持锁，未知不重放**：图形编辑暂存与差异审查均不持有数据库写锁；真正提交在独立短事务内锁定复核；遇到断线或回执缺失一律转入「待核实」态，严禁自动重试或误判失败。
5. **离线单机优先，资产可带走**：核心功能完全离线可用，不依赖云端账号或常驻本地守护进程；普通 SQL 文件、无密码连接清单与迁移脚本均可脱离客户端独立使用与版本化管理。
6. **有界资源与显式完整性**：大结果读取与导入导出采用固定上限的分块背压与流式落盘；任何已截断、部分加载或过期的上次结果都必须明确标注，绝不将预览伪装为全量。

---

## 2. 核心概念与模块

```mermaid
flowchart LR
    Conn["ConnectionProfile, EnvironmentTag & SafetyProfile"] -->|建立并绑定身份| Sess["SessionHandle & Generation"]
    Conn -->|发现能力| Cap["CapabilityMatrix"]
    Sess -->|串行执行| Run["QueryRun & ResultHandle"]
    Run -->|按需浏览/取全值| Grid["BrowseSpec & EditDraft"]
    Sess -->|采集元数据| Snap["SchemaSnapshot"]
    Snap -->|单表草稿或双端对比| Diff["SchemaDiff & MigrationPlan"]
    Grid -->|生成不可变提交计划| RowPlan["RowChangePlan"]
    RowPlan -->|受控执行| Task["TaskJob & ExecutionReceipt"]
    Diff -->|导出或受控执行| Task
    Run -->|流式导入导出| Task
    Task -->|应答前断线| Verif["VerificationItem (Object / Database 门控)"]
    Run -->|未决断线| Verif
    WS["WorkspaceState & CommandDescriptor"] -.->|驱动交互与呈现| Conn
    WS -.->|驱动交互与呈现| Grid
    WS -.->|驱动交互与呈现| Diff
    WS -.->|状态指示与门控| Verif
```

| 模块 | 负责什么 | 关键对象 |
|---|---|---|
| **1. 连接与环境治理** | 连接配置与修订号管理、环境视觉标识与正交安全护栏档位、TLS/SSH 通道校验、系统凭据引用、数据库分项能力矩阵 | `ConnectionProfile`、`EnvironmentTag`、`SafetyProfile`、`CredentialRef`、`CapabilityMatrix`、`ObjectIdentity` |
| **2. 会话与查询执行** | 按用途隔离的物理会话与代次追踪、SQL 语句边界切分、流式多结果集背压传输、事务与时区状态追踪、防竞态取消 | `SessionHandle`、`SessionGeneration`、`QueryRun`、`ResultHandle`、`TypedValue`、`TransactionState` |
| **3. 数据浏览与受控编辑** | 稳定键分页浏览、超长值按需拉取、表内增删改本地暂存、主键校验、短事务整行已加载列锁定复核与三值并发冲突处理 | `BrowseSpec`、`RowIdentity`、`EditDraft`、`RowChangePlan`、`ConflictRecord` |
| **4. 结构快照与跨环境比较** | 元数据采集与版本化快照、单表受限结构设计草稿、同构双端库级/表级结构差异计算、风险分级与确定性迁移脚本/预检清单生成 | `SchemaSnapshot`、`SchemaDraft`、`SchemaDiff`、`RenameCandidate`、`MigrationPlan`、`PrecheckItem` |
| **5. 数据交换与任务中心** | 流式 CSV/JSON 导出、全文件预检与分批参数化 CSV 导入、多语句脚本顺序执行、统一后台进度/取消/回执与待核实项管理 | `TaskJob`、`ScriptRun`、`ExportSpec`、`ImportMapping`、`ExecutionReceipt`、`VerificationItem` |
| **6. 工作区与原生交互** | 单连接工作窗口、同窗单表唯一标签与专用比较文档、全局快速打开、行检查器、统一命令注册表、草稿关闭保护与最小化菜单栏入口 | `WorkspaceState`、`DocumentTab`、`CommandDescriptor`、`MenuBarIndicator` |

**复用既有概念、不引入新实体的约定**：

- **表结构设计（T04）与跨环境比较（T05）共享快照与方言原语**：两者共用强类型 `SchemaSnapshot` 骨架、标识符/默认值/列定义方言原语与风险分级口径，但 1.0 分别产出受控原位执行的 `SingleTableDdlPlan` 与跨环境 `PlanOnly` 导出的 `SchemaDiff → MigrationPlan`（详见 [ADR-0012](docs/adr/0012-schema-compare-spi-and-plan-only-boundary.md)）。
- **1.0 跨库数据交换不引入独立传输实体**：显式组合「导出 → 映射导入」完成文件交换，避免首版引入半成品跨库直连复制模型。
- **多入口操作共用同一命令对象**：应用菜单、工具栏、键盘快捷键与全局命令检索共享同一 `CommandDescriptor`（同一启用条件、禁用原因与动作）。
- **保存快捷键不承载数据库写入**：`⌘S` 严格复用“保存本地文件或草稿”语义，数据库写入仅由带目标环境名的显式提交命令触发。
- **无界面验证与后续 CLI/MCP 不另建业务路径**：与桌面端共享同一核心引擎服务契约、身份绑定和审计回执规则。

---

## 3. 总体架构

```mermaid
flowchart TB
    subgraph Consumers["入口与交互层"]
        UI["macOS 原生工作区 (窗口 / 网格 / 编辑器 / 比较视图)"]
        MenuBar["最小化菜单栏状态入口"]
        Headless["无界面验收入口 (及后续 CLI / 受控 MCP)"]
    end

    subgraph Boundary["应用协调与进程内契约边界"]
        CmdBus["统一命令总线与焦点/视图状态协调"]
        SysBridge["系统桥接 (凭据库 / 文件授权 / 窗口生命周期)"]
        Contract["版本化核心引擎服务契约 (句柄 / 批次 / 结构化事件)"]
    end

    subgraph Engine["无界面核心引擎 (独立于 UI)"]
        ConnMgr["连接与环境管理"]
        SessExec["会话调度 / 查询执行 / 取消控制"]
        EditPlan["数据浏览 / 草稿计划 / 短事务复核"]
        SchemaCmp["结构快照 / 方言规范化 / 差异与迁移计划"]
        Transfer["流式导入导出 / 任务状态机 / 回执持久化"]
    end

    subgraph Adapters["数据库方言与驱动适配层"]
        DialectAPI["统一驱动与方言契约 (能力矩阵 / 类型 / 错误归一化)"]
        MySQL["MySQL 8.4 首发适配"]
        PG["PostgreSQL 17 首发适配"]
        FutureDB["后续数据库扩展槽 (SQLite / Redis / 时序库等)"]
    end

    subgraph Infra["外部系统与本地设施"]
        TargetDB["目标数据库实例 (TLS 直连 / SSH 隧道)"]
        Keychain["操作系统凭据库"]
        LocalStore["本地状态库 (配置 / 计划 / 回执) 与本地文件系统"]
    end

    UI --> CmdBus
    MenuBar --> CmdBus
    CmdBus --> SysBridge
    CmdBus --> Contract
    Headless --> Contract

    Contract --> ConnMgr
    Contract --> SessExec
    Contract --> EditPlan
    Contract --> SchemaCmp
    Contract --> Transfer

    ConnMgr --> DialectAPI
    SessExec --> DialectAPI
    EditPlan --> DialectAPI
    SchemaCmp --> DialectAPI
    Transfer --> DialectAPI

    DialectAPI --> MySQL
    DialectAPI --> PG
    DialectAPI --> FutureDB

    MySQL --> TargetDB
    PG --> TargetDB
    FutureDB --> TargetDB
    SysBridge --> Keychain
    SysBridge --> LocalStore
    Transfer --> LocalStore
    ConnMgr --> LocalStore
```

### 主链路示意

```text
[路径 A · 高频只读查询与长值浏览]
用户(⌘K 选表 / 运行 SQL)
  -> 命令总线校验当前窗口目标身份(ObjectIdentity)
  -> 核心引擎在对应用途 SessionHandle 上按序创建 QueryRun
  -> 驱动流式解码为 TypedValue 批次(≤ 512 行或 1 MiB，背压限流)
  -> 交互层按可视区拉取渲染，标注完整性(已读 / 已截断 / 已完成)
  -> 用户空格打开检查器或复制超长字段 -> 按 RowIdentity + 列序号按需拉取完整值

[路径 B · 受控变更与发布前结构审查]
用户(网格编辑暂存 / 结构设计草稿 / 选定双端结构比较)
  -> 核心引擎结合当前 SchemaSnapshot 与目标身份生成不可变 ChangePlan / MigrationPlan
  -> 界面呈现字段差异、风险分级、未覆盖项与可展开 SQL(此时不持数据库写锁)
  -> [若为 1.0 跨环境比较] -> 导出迁移 SQL 与预检查询清单(不提供直接执行按钮)
  -> [若为允许写入的单库目标] -> 显式触发“提交到〈环境〉”
       -> 引擎校验目标身份与快照/原值前置条件 -> 专用短事务执行并逐阶段落盘状态
       -> 成功回读并生成 ExecutionReceipt | 冲突返回三值对比中止整批 | 断线无应答转入 PendingVerification
```

### 部署单元

| 单元 | 说明 |
|---|---|
| **桌面应用单进程** | macOS 原生客户端，进程内直接集成无界面核心引擎；支持离线启动与本地工作区，不启动本地 HTTP 服务或后台常驻守护进程 |
| **本地状态与安全设施** | 操作系统凭据库（独占保存密钥/口令）+ 核心引擎独占写入的本地结构化状态库 + 用户授权的普通文件与限量临时缓存目录 |
| **目标数据库与隧道** | 用户维护的 **MySQL 8.4** 与 **PostgreSQL 17** 实例（1.0 首发双引擎基线），经 TLS 直连或经校验的 SSH 隧道访问 |
| **无界面验收 / 后续 CLI** | 与桌面端链接同一核心引擎的独立无界面运行入口，用于在无窗口环境下执行契约回归、差异一致性检验及后续命令行自动化 |

---

## 4. 连接与环境治理

### 4.1 领域模型与生命周期

- **`ConnectionProfile`**：描述单个数据库连接目标，包含唯一 `connection_id`、单调递增的 `config_revision`、持久化选定的**引擎家族**（`EngineKind`，不含具体版本号，阶段二起扩展支持 MySQL、PostgreSQL、MariaDB、SQLite、DuckDB、LibSQL、CockroachDB、Amazon Redshift、ClickHouse 与 SQL Server）、分组、多态**连接端点**（`ConnectionEndpoint`：`Tcp` / `LocalFile` / `CloudHttp`，见 [ADR-0015](docs/adr/0015-polymorphic-connection-endpoint-and-two-step-engine-picker.md)）、默认库、显式时区策略、`EnvironmentTag`、`SafetyProfile` 与凭据引用。字段显式分为两类：
  - **身份/通道/安全字段**（`engine_kind`、`endpoint` 全部字段含主机/端口/文件路径/HTTP URL/TLS/SSH/凭据引用、`default_database`、`safety_profile`、`timezone_policy`）：任一变更必递增 `config_revision`，并自动作废关联的未执行计划；
  - **展示字段**（`name`、`group_name`、`environment_tag` 外观名称）：变更不递增 `config_revision`，不打断当前工作流。
- **`EnvironmentTag`**：纯语义与视觉标识（名称 + 图标符号 + 系统语义色），用户可自定义，系统内置 `Dev / Test / Staging / Prod` 模板，**绝不硬编码字符串匹配来决定安全行为**。
- **`SafetyProfile`（安全护栏档位）**：与 `EnvironmentTag` 正交解耦，内置三档（新建连接时由环境模板带入默认档位，允许用户显式调整）：

| 档位 | 默认对应模板 | 客户端与会话护栏行为 |
|---|---|---|
| `Standard` | `Dev` / `Test` | 允许全部已支持的图形编辑、受限 DDL 与导入；常规审查提交；本地保存查询历史 |
| `Protected` | `Staging` / `Prod` | 查询历史与结果缓存**默认不落盘**；图形写、受限 DDL 与导入提交须**二次目标核对**（如显式输入库名或连接名确认）；手写 SQL 可执行但执行按钮常驻受保护标识（不靠脆弱 SQL 正则假装拦截） |
| `ReadOnlyGuard` | 高危只读场景（可选） | 禁用全部图形写/DDL/导入入口（能力矩阵封顶于 `ReadOnly` / `PlanOnly`）；历史与结果不落盘；打开 `Browse` / `Query` 会话时下发服务端只读会话指令（MySQL `SET SESSION transaction_read_only = ON`；PostgreSQL `SET SESSION CHARACTERISTICS AS TRANSACTION READ ONLY`）作为纵深防御（不替代数据库只读账号） |

- **`CredentialRef`**：指向操作系统凭据库的不透明引用键；引擎接收单次运行所需的临时凭据且绝不回传、不落本地库。
- **`ObjectIdentity`**：全系统统一的对象定位元组 `(connection_id, config_revision, account_context, database, schema, object_type, object_name)`。其中 `schema` 为可选命名空间（MySQL 为空；PostgreSQL 为具体 schema 如 `public`）。同名库表在搜索、标签标题、编辑审查与跨环境比较中必须携带环境、库与 schema 上下文消歧。
- **`CapabilityMatrix`**：结合握手动态探测得到的真实版本号（`ServerVersion`）、**服务端变体**（`ServerFlavor`）、细粒度特性位（`EngineFeatureFlags`）、三档**支持等级**（`SupportTier`）、账号上下文与客户端 `SafetyProfile`，以五态粒度描述当前连接对每项能力的真实支持度；核心引擎在所有受控写入入口复用握手缓存的能力矩阵执行硬门控，绝不依赖 UI 单点隐藏按钮（[ADR-0014](docs/adr/0014-engine-kind-version-decoupling-and-tiered-degradation.md)）：

| 能力级别 | 含义 |
|---|---|
| `Unavailable` | 当前方言、版本或账号权限不支持，界面显式禁用并说明原因 |
| `ReadOnly` | 仅可查看对象与数据，不可生成或应用变更 |
| `PlanOnly` | 可生成差异、风险与迁移脚本供导出审查，不开放直接执行 |
| `Executable` | 允许在目标库受控执行并记录回执 |
| `Verifiable` | 执行后可重新采集并自动化核验结果符合预期 |

**生命周期**：`草稿配置 → 连通性与身份校验（TLS/主机名/SSH 主机密钥）→ 启用（生成 config_revision）→ 配置修订（身份/安全字段变更递增修订号并作废旧计划）→ 无密码清单导出 / 删除`。

### 4.2 通道安全与失败语义

- **TLS 四档显式策略（严禁静默降级）**：
  1. `VerifyFull`（**远程连接默认**）：校验 CA 证书链与主机名，支持自定义 CA；
  2. `VerifyCA`：校验 CA 证书链，跳过主机名匹配（适用于 IP 直连或内网固定 CA）；
  3. `RequiredNoVerify`：强制 TLS 加密但不校验身份，仅限显式切换且连接徽标常驻“证书未校验”警示；
  4. `Disabled`：仅限 `localhost` / `127.0.0.1` 默认可选；远程连接须显式勾选确认并常驻“明文传输”警示（经 SSH 隧道访问本机端口时注明“SSH 隧道加密，隧道内明文”）。任何证书或主机名校验失败必须阻断，绝不自动降级。
- **连接失败归因**：明确区分网络不可达、TLS 证书或主机名校验失败、SSH 主机密钥变更阻断、认证凭据错误、账号权限不足五类错误，分别给出下一步操作。
- **权限缺口与对象缺失分离**：当前账号无权读取元数据或定义时，必须呈现“权限不足/不可见”，严禁等价于“对象不存在”或触发删除差异。
- **只读护栏定位**：`SafetyProfile` 属于防误操作护栏，不能替代数据库服务端账号权限；SQL 文本解析不作为权限控制手段。
- **多版本引擎基线与三档支持等级（[ADR-0014](docs/adr/0014-engine-kind-version-decoupling-and-tiered-degradation.md)）**：`ConnectionProfile` 仅绑定无版本号的**引擎家族**（`MySQL` / `PostgreSQL`），握手后由驱动动态探测真实版本与**服务端变体**并按三档**支持等级**执行安全降级：
  1. **已验证基线（`Tier1Verified`）**：**MySQL `8.0 / 8.4`** 与 **PostgreSQL `14–17`**（PR 快轨运行固定补丁容器 `mysql:8.4.4` + `postgres:17.2`，Nightly 与发版前运行全量 Tier 1 矩阵含代表性 `TCP RST` 故障注入）；全链路读写、单表 DDL 与跨环境 `PlanOnly` 比较可用；
  2. **兼容降级（`Tier2CompatibleDegraded`）**：**MySQL `5.7 / 9.x`** 与 **PostgreSQL `12 / 13 / 18`**；查询、浏览、导出、具备 `ADR-0001` 锁定复核闭环的行编辑与参数化导入可用，**单表 DDL 统一封顶为 `PlanOnly`**（可设计可预览不可直执；PG 18 虚拟生成列显式标为只读不可覆盖）；
  3. **只读兜底（`Tier3ReadOnlyFallback`）**：极旧版本（MySQL `< 5.7`、PG `< 12`）及未专属适配的同协议衍生变体（如 MariaDB / TiDB / CockroachDB / Amazon Redshift）；允许建连但强制禁用全部客户端自动生成写入入口（`row_edit = ReadOnly`，`single_table_ddl / cross_env_compare / import_data = Unavailable`），手写 SQL 编辑器仍由 `SafetyProfile` 正交管控并在顶栏显式提示风险。

### 4.3 扩展点

新数据库方言按统一支持矩阵声明接入（明确记录数据库及补丁版本、对象类型、权限前提、连接方式、读写范围、已知限制与测试证据；未测试组合显式标为 `未验证`），不以单一布尔值概括整库能力。

---

## 5. 会话与查询执行

### 5.1 领域模型与契约

- **`SessionHandle` & `SessionGeneration`**：会话按用途显式隔离为五类——`Browse`（表浏览）、`Query`（SQL 标签）、`Metadata`（对象树与快照）、`Apply`（变更执行）、`Control`（取消控制）。每个物理连接绑定单调递增的 `SessionGeneration`，重连必产生新代次，防止跨重连误复用事务或误发送取消指令。上下文切换按方言遵循最小作用域原则：
  - **MySQL**：SQL 标签内执行 `USE db;` 仅作用于该标签自身的 `Query` 会话，不改变窗口侧栏与其他文档标签的默认库；
  - **PostgreSQL**：SQL 标签内执行 `SET search_path` 仅作用于该标签自身的 `Query` 会话；切换目标 `database` 须在该标签绑定/重建指向目标库的物理会话（切换前若有未提交事务先触发活动事务关闭保护），不污染窗口内其他标签。
- **`QueryRun`**：单会话内严格串行执行，每次提交生成单调递增的 `run_id`，防止旧查询的迟到事件覆盖新结果。`QueryRun` 与 `TaskJob` 保持领域分离（不把高频只读手写查询塞进任务中心），但未收到终态应答即断线时，共享同一持久化的 `VerificationItem` 机制（见 [ADR-0002](file:///Users/hanbd/Code/project-tableray/TableRay/docs/adr/0002-verification-items-and-object-write-gating.md)）。
- **时区与时间精度契约**：会话默认遵循连接配置指定的显式时区（未指定时采用服务端默认并读取回显），状态栏常驻显示当前会话时区；无时区时间类型（MySQL `DATETIME` / PostgreSQL `TIMESTAMP WITHOUT TIME ZONE`）严格按字面原值与微秒精度读写，不做本地时区换算；带时区时间类型（MySQL `TIMESTAMP` / PostgreSQL `TIMESTAMPTZ`）明确标注其对应的会话时区。
- **`TypedValue` 契约**：所有查询结果与表数据均以强类型原始值流转，禁止降级为无类型字符串：

```text
TypedValue =
  | Null
  | EmptyString
  | Unloaded { byte_len: u64, preview: Option<String> }   // 超长字段按需拉取
  | DbDefault                                             // 仅用于新增行显式采用库默认值
  | Int64(i64) | UInt64(u64)                              // 大整数保真，禁止浮点近似
  | Decimal { raw: String, scale: u8 }                    // 金额与高精度小数保真
  | Text(String)
  | Temporal { raw: String, precision: u8, tz_context: String }
  | Blob { bytes: Vec<u8>, total_len: u64 }
  | Unknown { raw_bytes: Vec<u8>, dialect_type: String }  // 未知类型或错误编码保原样
```

列身份始终按**列序号**索引，天然兼容查询结果中的重复列名。

### 5.2 执行生命周期与状态转换

`Queued → Running → Streaming → Completed | Truncated | Failed | CancelRequested → Cancelled | UnknownAfterDisconnect`

- **执行范围清晰区分**：严格区分「明确选区」「光标所在当前语句」「整份脚本」。边界解析须按方言正确处理引号、注释、转义符（含 PostgreSQL 美元引号 `$$...$$` 与嵌套块注释）、SQL 模式与多字节字符偏移；无法可靠判定语句边界时停止自动拆分并提示用户手动选区；未支持的客户端专有指令（如 `psql` 元命令 `\dt`、`mysql` `DELIMITER` 外的专有指令）必须显式报错，不得静默忽略。
- **多结果集、脚本执行与部分失败**：支持零行结果（仍返回完整列头）、多结果集顺序交付与服务端警告；若第 `k` 个结果集执行报错，保留前 `k-1` 个已完成结果集并标明精确失败位置。多语句整份脚本（`ScriptRun`）按序逐条在当前会话执行、默认遇错停止，**客户端永不私自包裹隐式事务**（避免与 MySQL DDL 隐式提交冲突或与 PostgreSQL 非事务命令冲突而制造虚假原子承诺），并如实三段报告：`已执行（可能已生效）`、`失败语句与精确位置`、`未执行语句`。
- **活动事务、中止态与断线契约**：手写 SQL 直接进入执行器，不承诺可撤销；引擎真实追踪四态事务状态（`AutoCommit / InTransaction / InTransactionAborted / Unknown`）并常驻提示：
  - **PostgreSQL 事务中止态（`InTransactionAborted`）**：在显式事务内任一语句报错后，会话进入已中止态，界面明确提示“当前事务已中止，后续语句将被拒绝，请先回滚（或回滚至保存点）”并提供快捷回滚入口；
  - **关闭与退出保护**：当标签处于 `InTransaction` 或 `InTransactionAborted` 时，关闭标签或退出应用必须阻断并弹出显式选择（`回滚并关闭` / `取消关闭`），**绝不提供关闭时静默提交**；
  - **服务端超时断线**：若服务端因超时等原因断开空闲连接，**绝不自动重连掩盖**，而是置为 `Disconnected(TransactionLost)`，显式告知原连接已断开、服务端通常已回滚未提交事务，由用户核实后手动重连。

### 5.3 防竞态取消语义

1. **请求与终态分离**：用户触发取消仅先进入 `CancelRequested`，绝不将“请求已发出”显示为“语句已终止”。
2. **冻结与核验**：收到取消请求后立即冻结该会话的下一条派发；按方言经安全通道下发取消指令——MySQL 经独立 `Control` 会话核对同一实例、连接 ID 及 `SessionGeneration` 后发送 `KILL QUERY`；PostgreSQL 经协议层取消令牌（`(backend_pid, secret_key)`）或独立 `Control` 会话核对 `pg_backend_pid()` 与 `SessionGeneration` 后调用 `pg_cancel_backend`。
3. **协议清理后复用**：仅当原语句返回终态且底层协议流彻底清理完毕后，才允许该会话承接下一条查询；在无法验证真实连接身份的代理环境中，停止发送控制取消命令以避免误杀无关会话。

### 5.4 扩展点

通过方言执行适配接口持续扩展后续数据库的锁语义（如 SQLite 文件锁）、原生取消协议、语句切分规则与会话变量上下文。

---

## 6. 数据浏览与受控编辑

### 6.1 领域模型与编辑边界

- **`BrowseSpec`**：定义筛选条件（全参数化、标识符严格校验）、多列排序与分页游标。稳定分页自动将主键追加为最终决胜排序项；缺失可靠排序键时明确提示翻页一致性限制。
- **`RowIdentity`**：绑定目标表 `ObjectIdentity` 与该行读取时的完整主键原始 `TypedValue` 序列。
- **`EditDraft`**：仅驻留本地客户端内存的增、删、改暂存集合，按行与列序号记录 `original_value`、`intended_value` 与变更类型，支持单项撤销与本地 `⌘Z` 撤销。
- **`RowChangePlan`**：由 `EditDraft` 与当前元数据版本冻结生成的不可变提交计划，包含目标身份、按主键排序的变更条目、受影响行列统计与脱敏后的参数化 SQL 模板。
- **`ConflictRecord`**：并发校验失败时返回的行级三值记录 `{ row_identity, column, original_value, current_value, intended_value }`。

**首版可编辑性边界**：1.0 仅允许具备完整主键的单表进行原位图形编辑（MySQL InnoDB 表与 PostgreSQL 普通表，不含外部表/分区父表）；生成列、主键列修改、联表查询结果以及来源不可证明的计算列一律只读。对于二进制、几何、复杂自定义类型或非法编码字节（MySQL `BLOB / BINARY / VARBINARY / GEOMETRY`，PostgreSQL `BYTEA / GEOMETRY / 未知自定义类型` 及 `Unknown`），1.0 网格不可原位文本编辑（支持摘要预览、十六进制查看与完整导出；若列可空，仅允许显式设为 `NULL`）。PostgreSQL `NUMERIC`、`UUID`、`JSON/JSONB` 与基础数组保留精确原始表示。

### 6.2 生命周期与并发提交语义

详见 [ADR-0001](file:///Users/hanbd/Code/project-tableray/TableRay/docs/adr/0001-row-level-loaded-column-conflict-verification.md)：修改行与删除行均采用“事务内主键 `SELECT ... FOR UPDATE` 回读 + 引擎侧 `TypedValue` 全已加载非生成列比对 + 仅更新改动列”契约。

```text
本地暂存 EditDraft (不持锁、可随时撤销/切标签保留)
  -> 随时可开关底部非模态「SQL 预览与变更抽屉」(展示目标身份、高亮参数化 SQL 与字段前后值，零写锁)
  -> 用户显式触发底栏“提交到〈环境〉”(⌘↵)：
       ├─ Standard 档位且无未决门控 -> 前置校验必填列通过后直接冻结不可变 RowChangePlan 并提交
       └─ Protected 档位 或 存在未决 VerificationItem 门控 -> 弹出/展开确认面板完成二次目标核对或知情确认
  -> 在独立短事务(Apply 会话)内按主键升序执行：
       SELECT <已加载非生成列> FROM tbl WHERE <pk> FOR UPDATE
       -> 引擎按 TypedValue 逐列比对整行所有已加载非生成列(仅跳过未修改的 Unloaded 超长列)
       ├─ 全部一致 -> 仅对修改行执行 UPDATE <changed_cols>、对删除行执行 DELETE -> 提交并回读 -> Completed
       ├─ 任一列不匹配 或 目标行已不存在(RowAlreadyDeleted)
       │            -> 回滚整批 -> Conflict (直接用回读值构造三值 ConflictRecord，保留本地草稿)
       ├─ 确认成功但回读失败 -> CommittedReadbackFailed (仅允许重试读取，禁止重提原计划)
       └─ 发送提交后断线无应答 -> PendingVerification (生成 Object 级 VerificationItem，禁自动重放)
```

- **批量与越界保护**：单批图形提交默认上限 200 行；超过上限时明确告知分批独立提交语义。批量粘贴越界先展示映射预览，不自动新增行或静默覆盖越界单元格。
- **并发冲突默认出口**：冲突审查界面默认聚焦「返回修改」，绝不预选“强制覆盖”。
- **截断值与长值保护**：复制或编辑截断展示的超长值前，必须按 `RowIdentity` 向引擎拉取完整原始值，禁止以省略号预览文本覆盖真实数据。

### 6.3 扩展点

后续可在同一 `EditDraft → RowChangePlan` 契约下扩展可靠唯一键编辑、来源可证明的视图/结果集编辑，以及 **T07 跨库数据比较与受控同步**（双端分别建立可说明一致读范围、按稳定键分块归并比较、删除同步独立开关、断点检查点绑定计划版本与边界）。

---

## 7. 结构快照与跨环境比较

### 7.1 统一领域模型

单表结构设计（T04）与跨环境结构比较（T05）共享同一套强类型 `SchemaSnapshot` 骨架与方言 SQL 原语（前者编排原位受控 `SingleTableDdlPlan`，后者编排跨环境确定性 `SchemaDiff → MigrationPlan`，见 [ADR-0012](docs/adr/0012-schema-compare-spi-and-plan-only-boundary.md)）：

- **`SchemaSnapshot`**：在特定时间点采集的完整表级、列级与索引元数据及原始 DDL 定义，绑定 `ObjectIdentity` 与 `snapshot_revision`：
  - **列定义**：精确方言 DDL 类型（MySQL `COLUMN_TYPE` 如 `bigint unsigned` / `varchar(64)` / `decimal(20,6)` / `datetime(6)`；PostgreSQL `format_type()`）、字符集与排序规则、可空、默认值（区分字面量与表达式）、附加属性（`AUTO_INCREMENT` / `IDENTITY` / 生成列表达式）、外键引用、列注释与列顺序；
  - **索引定义**：索引名、类型与唯一性（`PRIMARY` / `UNIQUE` / `INDEX` / `FULLTEXT` / `SPATIAL`）、算法/方法（`BTREE` / `HASH` / `GIN` / `GiST` / `BRIN`）、有序键列（含 `ASC/DESC`、MySQL 前缀长度、PG `NULLS FIRST/LAST`、`INCLUDE` 覆盖列与表达式）、状态/条件（MySQL `VISIBLE/INVISIBLE`、PG 部分索引 `WHERE` 谓词与 `VALID/INVALID`）及索引注释；
  - **表级扩展与原始 DDL**：存储引擎/表空间、表默认字符集与排序规则、表注释、外键与 `CHECK` 约束、触发器/分区/RLS 只读摘要及完整原始 DDL。
- **`SchemaDraft`**：用户在表“结构”视图中编辑的期望表定义，可与原定义实时切换对比。
- **`SchemaDiff`**：将「期望快照」与「目标快照」经方言规范化后计算出的确定性差异集合，分类输出：
  - `Additions`（新增表/列/索引，可逆性相对清晰）
  - `Modifications`（类型/属性修改，按是否缩窄、重建表标注风险等级）
  - `Deletions`（删除对象/列/索引，高风险）
  - `RenameCandidates`（候选改名，必须由人工判定，禁止自动等价为“删旧建新”）
  - `UnsupportedOrUncovered`（表达式、分区、外键、权限不可见对象等未覆盖清单）
- **`MigrationPlan`**：由用户勾选的差异项生成的不可变交付物，包含确定性排序的执行步骤、依赖顺序、风险说明、前置校验查询（`PrecheckItem`）、迁移 SQL 与明确未处理项清单。

### 7.2 比较粒度、规范化与安全护栏

1. **同引擎同变体同主次版本对象粒度（[ADR-0014](docs/adr/0014-engine-kind-version-decoupling-and-tiered-degradation.md) 修订 [ADR-0012](docs/adr/0012-schema-compare-spi-and-plan-only-boundary.md) §3）**：跨环境结构比较严格限定为**同引擎家族、同服务端变体、同主次版本比较**（MySQL 同 `(major, minor)` 如 `8.0.x ↔ 8.0.x`、`8.4.x ↔ 8.4.x`、`5.7.x ↔ 5.7.x`；PostgreSQL 同 `major` 如 `14.x ↔ 14.x`、`17.x ↔ 17.x`；跨异构引擎、跨变体与跨主次版本均在引擎入口直接拒绝）。`Tier1Verified` 正常提供 `PlanOnly` 比较；`Tier2CompatibleDegraded` 同主次版本允许 `PlanOnly` 但强制在比较顶栏与导出脚本头附带非基线告警，且缺失目录对象全部入列 `UnsupportedOrUncovered`；`Tier3ReadOnlyFallback` 固定为 `Unavailable`。原生支持**库级 / Schema 级全表与索引比较**（MySQL 为目标库全表，PostgreSQL 为选定 Schema 或整库非系统 Schema 的全部普通表与索引），同时支持从任意表右键快捷进入（首次优先采集单表实现秒级直达，并在顶部支持一键按需展开采集整库/Schema 范围差异）。
2. **双引擎方言规范化基线**：
   - **默认忽略运行态噪声与列物理顺序**：MySQL 忽略表级当前 `AUTO_INCREMENT` 计数与物理统计行数；PostgreSQL 忽略序列当前值（`last_value`）与物理统计；双引擎均忽略仅列物理顺序（`ordinal`）差异；
   - **等价默认折叠**：MySQL 折叠与所属表默认一致的显式 `CHARACTER SET / COLLATE` 及已废弃整数显示宽度；PostgreSQL 折叠等价类型别名（如 `int4`/`integer`、`bool`/`boolean`、`varchar`/`character varying`）与 `search_path` 隐式限定；
   - **元数据差异显式分层**：表/列 `COMMENT` 与非默认字符集/排序规则变更纳入差异树，标注为低风险元数据差异并支持一键过滤（隐藏时同步取消勾选避免误导出）；
   - **未覆盖项显式单列**：已有表的 `PRIMARY KEY` 结构变更、`CHECK` 约束、生成列（`GENERATED ALWAYS AS`）、`FULLTEXT` / `SPATIAL` 索引、MySQL 的表达式索引/分区/外键/触发器与 PostgreSQL 的外键/触发器/RLS 策略/分区/部分或表达式索引/自定义扩展/函数，以及权限缺口对象均单列于 `UnsupportedOrUncovered`（新建表仍正常生成 `PRIMARY KEY`）；
   - **候选改名强制人工裁决**：同表同时出现“删列 A + 增列 B”且类型兼容时归入 `RenameCandidates` 且**默认不勾选**，必须由用户显式裁决为「改名（`RENAME COLUMN`）」或「独立删+增」后方可纳入迁移脚本。
3. **方向与勾选重置**：跨环境比较固定显示「期望结构（源端）→ 准备修改（目标端）」。一旦反转方向，立即清空全部已勾选差异与旧预览。默认仅勾选可逆性清晰的新增项，危险项默认不选。
4. **交付分流**：
   - **1.0 跨环境比较**：`PlanOnly` 级别，仅提供「导出迁移 SQL 与核验清单」，页面无跨环境直接执行按钮。导出产物附带未处理项清单，禁止声称两端执行后已完全一致。
   - **1.0 单表设计执行（分层风险门控原位直执）**：所有单表图形结构与表属性变更均在原表上下文内经受控 `Apply` 会话直接执行（不提供「发送到 SQL 标签」跨标签分流，仅保留只读 `复制 DDL` 供外部留档），按风险分三档门控：
     - **低风险（`DirectLowRisk`）**：建简单表、增可空/有默认值常规列、增常规 B-Tree 索引、仅改列注释、仅改列默认值（MySQL 优先无锁 `ALTER COLUMN ... SET/DROP DEFAULT`）、改表注释、MySQL 仅改表默认字符集与排序规则（不转换已有列）、修改 `AUTO_INCREMENT` 起始值——`Standard` 环境可一键直执，`Protected` 环境须完成目标库名二次确认；
     - **中/高风险（`ConfirmRequired`）**：新增 `NOT NULL` 无默认值列、新增 `UNIQUE`/非常规索引（含 PG 事务外执行的 `CONCURRENTLY`）、修改列可空性/字符集/类型/改名、删列、删索引、重命名表、换存储引擎、MySQL `CONVERT TO CHARACTER SET`、修改行格式——须经 `DDL 预览` Popover 或表属性弹窗显式核对 SQL 并勾选风险确认（`Protected` 同时输入目标库名）后由引擎硬校验 `risk_confirmed` 方可原位执行；
     - **`ReadOnlyGuard` 或非基线降级（`BlockedByPolicy`）**：`SafetyProfile::ReadOnlyGuard` 或目标实例处于 `Tier2CompatibleDegraded` / `Tier3ReadOnlyFallback` 时，禁止任何单表结构在线直执（Tier 2 与 `ReadOnlyGuard` 保留 `PlanOnly` 只读预览与复制 DDL，Tier 3 为 `Unavailable`），由核心引擎在 `Apply` 入口做硬校验。
5. **执行前复检与方言 DDL 事务告知**：执行单表 DDL 前，在专用 `Apply` 会话重验前置状态与 `snapshot_revision`（若期间发生结构漂移，旧计划失效并刷新差异）；当数据视图对同一表存在未提交的 `EditDraft` 时，阻止静默执行结构变更；界面按方言显式提示 DDL 事务语义（MySQL 提示 DDL 隐式提交不可回滚；PostgreSQL 提示常规 DDL 在短事务内执行且可回滚，`CONCURRENTLY` 在事务外独立执行且失败可能遗留 `INVALID` 索引）。执行完成后按最新表身份（含重命名表后的新表名）重新采集快照核验结果并清空本地草稿。
6. **离线一致性契约**：同一组序列化 `SchemaSnapshot`（覆盖 MySQL 与 PostgreSQL 两套样本）输入桌面端与无界面验收入口时，产出的规范化差异、风险、步骤依赖顺序与 SQL（剔除可变时间戳后）必须字节级一致。

### 7.3 扩展点

后续通过升级能力级别平滑扩展：跨环境受控执行（执行前复检 → 逐步应用 → 重新比较 → 部分失败恢复）、外键/视图/例程比较、数据字典（Markdown/HTML）导出与 ER 模型正逆向工程。

---

## 8. 数据交换与任务中心

### 8.1 领域模型与契约

- **`TaskJob`**：后台长耗时操作与受控变更的统一追踪对象，包含 `task_id`、`kind`（`Export / Import / ScriptRun / RowApply / DdlApply`）、绑定目标身份、范围声明、可合并进度指标、取消标记与终态。
- **`ExportSpec`**：显式声明互斥范围——`Selection(选区多行，含 Unloaded 全值回读)`、`LoadedBuffer(当前已读结果)`、`FullTableBrowse(单表全量流式读取)`、`FullConfirmedQuery(用户显式发起的受支持全量 SQL 读取)` 与 `MultiTable(多表/库级一致性只读快照流式导出)`；支持按列投影（`selected_columns`）；格式支持 `CSV/定界文本`（默认 RFC 4180 无损模式，支持自定义分隔符、`UTF-8 BOM`、`CRLF/LF`、二进制 `Hex/Base64` 与可选「电子表格安全转义模式」）、`JSON/NDJSON`（支持 Pretty Print 与大整数/高精度小数字符串保真）与 `SQL 脚本`（通过 `DialectSqlDumpEmitter` SPI 精确覆盖 MySQL 8.4 与 PostgreSQL 17 的仅结构 / 仅数据 / 结构与数据、单行与批量 Extended `INSERT`、一致性只读快照、外键/序列同步及未覆盖对象诚实清单，见 [ADR-0013](docs/adr/0013-dialect-sql-dump-and-export-codecs.md)）；网格右键 `Copy As` 复用同一引擎原始值与方言编码契约（支持 SQL `INSERT` / `UPDATE`、TSV、CSV、JSON、Markdown）。导出与导入均提供显式 `NULL` 哨兵配置（默认空串写作 `""`、`NULL` 写作未加引号空字段或指定哨兵如 `\N`），并在预览界面明确展示 `NULL` 与空串对照。
- **`ImportMapping`**：CSV 字段到目标列的显式映射、类型校验规则、1.0 冲突策略（仅支持默认 `InsertOnly` 与 `InsertIgnore`；`Upsert` 留待 1.x）与批量提交大小。
- **`ExecutionReceipt` & `VerificationItem`**：记录每步执行阶段、已确认影响、失败位置、错误分类及核验建议；当任何 `TaskJob` 或可能改变状态的 `QueryRun` 处于未确认断线时，持久化独立的一等实体 `VerificationItem`（详见 [ADR-0002](file:///Users/hanbd/Code/project-tableray/TableRay/docs/adr/0002-verification-items-and-object-write-gating.md)）。

### 8.2 执行生命周期与失败语义

`Created → Running → Succeeded | Failed | Cancelled | PendingVerification`

- **导出诚实性原则**：范围选项使用清晰自然语言（如“当前选中 12 行”）；若当前结果已截断，禁止将其标注或导出为“全量结果”。**禁止为满足导出而在后台暗中重跑任意手写 SQL**；需要全量导出时须展示原文与目标，由用户显式发起受支持读取任务。
- **原子写入保护**：导出过程流式直写目标目录内的临时文件，仅在全部行核对写完后原子更名为目标文件名；中途取消或磁盘满时清理临时文件，绝不覆盖或损毁已有同名文件。
- **CSV 导入全量预检与分批遇错即停**：写库前先执行全文件客户端预检（列数对齐、非空约束、类型格式并汇总预览问题行）；执行阶段按参数化批次独立提交（`InsertIgnore` 在 MySQL 映射为 `INSERT IGNORE`，在 PostgreSQL 映射为 `INSERT ... ON CONFLICT DO NOTHING`），并默认禁用服务端读客户端/宿主机本地文件（如 MySQL `LOAD DATA LOCAL` 与 PostgreSQL 服务端 `COPY ... FROM` 文件路径）；任一批次遭遇服务端错误时回滚该批并**立即停止后续批次（Fail-Fast）**，清晰报告已提交批次/行数、失败批次与具体错误行号原因，并支持一键导出「失败与未导入剩余行 CSV」。
- **待核实闭环与分级写入门控**：
  - **消警出口**：优先提供「一键只读核验比对（回读目标状态与预期对比）」，同时支持在无法连库或外部确认后「记录原因后手动消警」兜底；
  - **分级门控**：结构化变更（行编辑、单表 DDL、导入）产生的 `Object` 级 `VerificationItem` **硬阻断同一目标表的后续图形写与 DDL**；手写 SQL 断线产生的 `Database` 级 `VerificationItem` **在同连接同库窗口顶部常驻横幅，且该库内新发起图形写/DDL 提交前须二次知情确认**（始终保留只读查询）；
  - **重启恢复**：所有未决 `VerificationItem` 持久化并在异常崩溃重启后保持提醒，永不自动重放。

### 8.3 扩展点

编解码器插件槽位支持后续按需接入 XLSX（恒定内存流式）、列式格式（Parquet）与导出配置预设；任务中心契约可平滑承接任务模板、原生备份还原封装与定时/CI 门禁执行。

---

## 9. 工作区与原生交互

### 9.1 窗口组织与渐进展示

- **单连接中心 + 多工作窗口**：一个连接中心管理所有配置与环境；每个普通工作窗口默认绑定单一连接，打开其他环境时聚焦或新建对应窗口。跨环境比较采用独立专用文档，始终锁定展示两端身份与方向。
- **单对象聚合与同窗唯一标签**：同一工作窗口内，每个 `ObjectIdentity`（同一张表）唯一对应一个表文档标签；通过侧栏或 `⌘K` 再次打开该表时直接聚焦已有标签并保留其筛选、滚动与 `EditDraft`，不重复打开互相冲突的多份表标签；表文档内聚合切换「数据 / 结构 / 索引」统一原生网格子视图，并可从底栏按需弹出只读「DDL」轻量气泡（点击外部或按 `Esc` 即关）。
- **关闭未提交内容保护**：关闭含未提交 `EditDraft` 或未执行 `SchemaDraft` 的标签/窗口时，强制提示「放弃本地暂存并关闭 / 返回审查 / 取消」（绝不静默丢弃或静默提交）；关闭含未保存修改的 SQL 标签时提示「保存为文件 / 不保存关闭 / 取消」。
- **渐进展示原则**：默认将主空间留给数据网格，右侧检查器收起，每视图仅保留一个主动作；用户开始修改单元格才呈现待提交数量与审查入口；进入比较才呈现方向、风险与导出脚本按钮；低频专业工具通过对象菜单、应用菜单和全局命令检索触达。

### 9.2 键盘优先、焦点守恒与输入法兼容

| 典型交互 | 契约行为 |
|---|---|
| **全局快速打开（`⌘K`）** | 优先展示本地匹配（排序：当前连接 → 最近使用 → 其他已授权环境），同名对象始终带环境与库标签；后台元数据刷新不得改变用户当前键盘选中的项；输入法候选期间回车仅确认候选词，不误打开对象 |
| **整行检查器（`Space`）** | 网格非编辑态按空格唤出/收起右侧行详情检查器，检查器内字段搜索仅过滤检查器本身；单元格输入态空格仍输入空格；关闭检查器后焦点精准回到原单元格 |
| **层级退出（`Esc`）** | 严格按最内层交互逐层退出（取消当前输入 → 关闭弹出层 → 收起检查器），禁止跨层丢弃已暂存修改 |
| **保存与提交分离（`⌘S`）** | 仅保存本地 SQL 文件或允许持久化的本地草稿；图形写入须使用带目标环境名的显式提交动作 |
| **上下文恢复** | 表文档内保留筛选、排序、列宽与 `RowIdentity`，切换「数据 / 结构 / 索引」或关闭「DDL」气泡后回到原行原列（原行已删时提示并选中邻近行，不沿用旧行号写入）；重启应用仅恢复允许持久化的布局与文件引用，**不自动重连、不恢复事务、不重放 SQL** |

### 9.3 最小化菜单栏入口与可访问性

- **菜单栏状态契约**：遵循系统最小化与 Dock 行为，提供「仅有工作窗口最小化时（默认）」「始终显示」「从不显示」三档偏好；多工作窗口最小化仅呈现唯一应用级状态入口，区分三态（`待核实 > 处理中 > 普通`），仅提供恢复窗口、打开任务中心、设置与退出等低风险动作。
- **零泄露约束**：菜单栏标题、菜单项与辅助说明文本中**禁止出现服务器地址、数据库名、SQL 片段、结果行或任何凭据信息**；恢复窗口不触发自动重连、重跑或写入。
- **可访问性与窄窗适配**：新增、修改、删除、冲突与环境标识均采用「符号 + 文字 + 系统语义色」共同表达；完整支持深浅色、提高对比度、减少动态效果、读屏（VoiceOver）、中文输入法与多显示器缩放；窄窗口下依次收起检查器与侧栏，比较视图降级为列表/详情切换，始终保留目标环境、待提交数与停止按钮，不通过缩小全局字号硬塞内容。
- **诚实加载态**：全界面覆盖加载中、空对象、无权限、断开、部分结果、未保存与错误状态；刷新保留旧结果时必须明确标注「上次结果」。

---

## 10. 数据模型

核心引擎是本地持久化状态库的唯一写入方；本地存储格式自带版本号，升级前先自动备份，旧版本程序拒绝写入新格式数据。

| 表 | 关键字段 |
|---|---|
| `connection_profiles` | `connection_id` (PK), `name`, `group_name`, `environment_tag_json`, `safety_profile` (`standard` \| `protected` \| `read_only_guard`), `engine_kind`（`V006` 规范为开放非空 slug）, `endpoint_kind`（`V007` 新增：`tcp` \| `local_file` \| `cloud_http`）, `endpoint_json`（`V007` 收口多态端点契约）, `endpoint_summary`, `default_database`, `timezone_policy`, `config_revision`, `updated_at` |
| `workspace_layouts` | `workspace_id` (PK), `connection_id`, `open_documents_json`, `table_view_prefs_json`, `panel_geometry_json`, `updated_at` |
| `schema_snapshots` | `snapshot_id` (PK), `connection_id`, `config_revision`, `account_context`, `database_name`, `schema_name` (nullable), `engine_kind`（`V006` 更名）, `dialect_version`, `snapshot_revision`, `schema_digest`, `payload_json`, `captured_at` |
| `change_plans` | `plan_id` (PK), `plan_kind` (`row_edit` \| `ddl` \| `migration`), `target_identity_json`, `base_snapshot_revision`, `plan_status`, `risk_summary_json`, `steps_json`, `created_at` |
| `task_jobs` | `task_id` (PK), `task_kind` (`row_apply` \| `ddl_apply` \| `export` \| `import` \| `script_run`), `connection_id`, `plan_id` (nullable), `scope_summary`, `status` (`running` \| `succeeded` \| `failed` \| `cancelled` \| `pending_verification`), `progress_json`, `started_at`, `finished_at` |
| `execution_receipts` | `receipt_id` (PK), `task_id` (FK), `step_index`, `phase`, `affected_summary`, `error_category`, `server_code`, `sqlstate`, `safe_to_retry`, `verification_guide`, `recorded_at` |
| `verification_items` | `verification_id` (PK), `source_kind` (`task_job` \| `query_run`), `source_ref_id`, `scope_kind` (`object` \| `database`), `scope_target_json`, `expected_summary_json`, `status` (`open` \| `verified_by_readback` \| `manually_cleared`), `resolution_note`, `created_at`, `resolved_at` |
| `query_history` | `history_id` (PK), `connection_id`, `database_name`, `schema_name` (nullable), `sql_text`, `execution_status`, `duration_ms`, `row_count` (nullable), `error_summary` (nullable), `verification_id` (nullable), `executed_at`（受 `SafetyProfile` 门控：`Protected` 与 `ReadOnlyGuard` 默认不落盘） |
| `saved_queries` | `saved_query_id` (PK), `connection_id` (nullable，空表示同引擎通用收藏), `engine_kind`（`V006` 由 `dialect` 更名，保留 `'any'` 表示跨引擎通用）, `title`, `database_name` (nullable), `schema_name` (nullable), `sql_text`, `folder_name`, `is_pinned`, `created_at`, `updated_at`, `last_opened_at`（用户显式保存的可复用 SQL 资产，打开不自动执行） |
| `recent_sql_files` | `recent_file_id` (PK), `connection_id`, `file_path`, `display_name`, `last_opened_at`（仅存本地 `.sql` 路径引用与元数据，不存正文） |
| `format_migrations` | `schema_version` (PK), `applied_at`, `backup_uri`, `checksum` |

### 存储分层说明

- **关系型列**：存放主键、目标身份、修订号、任务与计划状态、时间戳及检索索引键，确保状态机流转可原子更新与查询。
- **结构化 JSON 列**：存放方言特有属性、能力矩阵细节、差异步骤、导入列映射等半结构化契约体，避免因多方言演进频繁修改表结构。
- **本地文件系统（库内仅存路径引用）**：用户主动保存的 `.sql` 文件、导出的迁移脚本包、CSV/JSON 交换文件，以及受容量上限管控并在退出/崩溃后自动清理的临时流文件。
- **操作系统凭据库**：独占存储数据库密码、SSH 私钥口令与认证令牌，绝不写入本地状态库、工作区文件、导出清单或诊断日志。
- **内存短期态**：活跃物理会话、有界结果批次缓冲、未提交的本地 `EditDraft` 仅驻留内存，不跨崩溃自动恢复或重放。

---

## 11. 接口一览

### A. 核心引擎服务契约（进程内统一接口，桌面端 / 无界面测试 / 后续 CLI·MCP 共享）

| 领域 | 接口 | 输入 / 输出摘要 | 关键语义约束 |
|---|---|---|---|
| **连接与环境** | `save_profile` / `test_connection` | 配置草稿 + 临时凭据 → 修订号 / 连通与安全校验结果 | 凭据不回传、不落库；校验 TLS 与 SSH 主机密钥 |
| | `inspect_capabilities` | 会话句柄 → `CapabilityMatrix` | 逐项返回五态能力与未验证说明 |
| | `export_profiles_sanitized` | 选中配置 ID → 无密码连接清单 | 强制剥离所有凭据引用与敏感字段 |
| **会话与查询** | `open_session` / `close_session` | 配置修订、凭据、用途 → `SessionHandle` + `SessionGeneration` | 用途隔离；关闭释放缓存与隧道租约，禁隐式提交 |
| | `start_query` / `cancel_run` | 会话、原始语句、范围 → `run_id` / 取消受理状态 | 会话串行；取消请求与实际停止分离，经控制会话核代次 |
| | `next_events` / `read_batch` / `close_result` | `run_id` 或 `ResultHandle` + 游标/字节预算 → 增量事件或 `TypedValue` 批次 | 进度可合并、终态可重取；旧代次事件不可污染新视图 |
| | `commit_tx` / `rollback_tx` | `Query` 会话句柄 → 事务终态回执 | 仅作用于当前显式事务会话，不混入网格编辑 |
| | `list_saved_queries` / `upsert_saved_query` / `delete_saved_query` / `list_recent_sql_files` / `record_recent_sql_file` / `remove_recent_sql_file` / `search_query_history` / `delete_query_history_entry` / `clear_query_history` | 连接 ID、过滤条件或收藏草稿 → 收藏列表、最近本地 SQL 路径引用或分页历史 | 收藏与最近文件打开绝不自动执行；`query_history` 仅 `Standard` 自动落盘；清理引用绝不删除磁盘原文件 |
| **浏览与编辑** | `browse_table` / `fetch_cell_full_value` | `ObjectIdentity` + `BrowseSpec` / `RowIdentity` + 列号 → 分页批次或完整 `TypedValue` | 稳定键分页；复制/编辑截断值前强制拉取全值 |
| | `prepare_row_changes` | `EditDraft` + `snapshot_revision` → 不可变 `RowChangePlan` | 预览阶段不持写锁；校验完整主键与批次上限 |
| | `apply_row_changes` | `plan_id` + 目标身份批准 → `TaskJob` + `ExecutionReceipt` / `ConflictRecord` | 独立短事务锁定复核；拒绝重复启动；未知提交不重试 |
| **结构与比较** | `capture_schema_snapshot` | 会话 + 对象范围 → `SchemaSnapshot` | 区分权限不足与对象缺失；携带 `snapshot_revision` |
| | `diff_snapshots` | 期望快照、目标快照 → `SchemaDiff` | 离线可测、确定性排序；单列候选改名与未覆盖项 |
| | `prepare_ddl_plan` / `export_migration_bundle` | `SchemaDiff` + 勾选集 → `MigrationPlan` / 迁移脚本与预检清单 | 跨环境 1.0 仅开放导出；单表设计校验无未提交数据草稿 |
| | `apply_ddl_plan` | `plan_id` + 目标身份批准 → `TaskJob` + 复检后快照回执 | 执行前复验前置状态；显式标明隐式提交语义 |
| **交换与任务** | `start_export` / `format_rows_copy_as` / `preview_import` / `start_import` | `ExportSpec`、`CopyAsFormat` 或 `ImportMapping` → `TaskJob` 或剪贴板文本 | 流式背压写临时文件原子更名（支持 CSV/JSON/SQL 脚本与多表一致性快照、选区长值回读）；网格 Copy As 共用引擎方言编码；导入全文件预检、分批遇错即停、禁服务端读本地文件 |
| | `list_tasks` / `get_receipt` / `list_verifications` | 过滤条件或 ID → 任务列表、分步回执、待核实项清单 | 覆盖结构化 `TaskJob` 与手写 `QueryRun` 断线产生的所有未决项 |
| | `probe_verification` / `clear_verification_manually` | `verification_id` (+ 人工确认原因) → 只读核验比对结果或消警回执 | 解除对应的 `Object` 级硬阻断或 `Database` 级写前确认门控 |

### B. 桌面壳层协调契约

- **统一命令总线**：`resolve_commands(focus_context) → [CommandDescriptor]` 与 `invoke_command(command_id, focus_context)`，保证菜单、快捷键、工具栏与 `⌘K` 检索的可用状态与禁用文案完全一致。
- **系统能力桥接**：由壳层向引擎注入受控的凭据读写句柄与用户显式授权的文件路径句柄，确保引擎本身零平台 UI 依赖。

### C. 统一错误契约

所有引擎接口共享结构化错误模型：

```text
EngineError {
  category:        Network | Auth | Permission | Syntax | Constraint | Conflict | Cancelled | Protocol | UnknownCommit | Internal
  server_code:     Option<u32>
  sqlstate:        Option<String>
  phase:           Connect | Prepare | Execute | Stream | Commit | Readback | Cancel
  known_effect:    None | Partial | Committed | Unknown
  safe_to_retry:   bool
  next_action:     String       // 面向用户的清晰处理建议
  sanitized_detail: String      // 按界面展示或诊断导出分别净化，剥离凭据与敏感值
}
```

---

## 12. 运行、容量与可靠性

### 12.1 并发控制

- **会话串行与用途隔离**：同一 `SessionHandle` 严格串行派发 `QueryRun`；元数据浏览、手写查询、变更提交、取消控制分属独立物理会话，避免长查询阻塞对象树或污染事务边界。
- **有界流式背压**：结果集按「`512 行` 或 `1 MiB` 先到者」切块，通道中最多允许 `2` 个在途批次等待消费；消费端满载时自动背压减速并监控服务端读超时；超限大单行走独立缓冲通道，防止挤爆批次队列。
- **缓存封顶与截断**：界面仅接收当前可视窗口及少量预取批次；结果缓存触顶即停止拉取、标记 `Truncated` 并清理协议流（必要时隔离重建连接）。
- **变更批次限流**：单批图形编辑提交默认封顶 `200 行`，降低长事务锁竞争与冲突回滚范围。

### 12.2 容量与性能预算

#### 内存上界公式

$$M_{\text{stream}} \le (N_{\text{inflight}} + 1) \times \min(B_{\text{rows}} \times S_{\text{row}},\; B_{\text{bytes}}) + M_{\text{large\_cell}}$$

- $N_{\text{inflight}} = 2$（最大在途批次数），$B_{\text{rows}} = 512$，$B_{\text{bytes}} = 1\text{ MiB}$，$S_{\text{row}}$ 为平均行字节数，$M_{\text{large\_cell}}$ 为单次按需拉取的超长字段上限。

#### 算例

1. **常规宽表流式查询**：假设 $S_{\text{row}} = 256\text{ B}$，则单批大小 $\min(512 \times 256\text{ B},\; 1\text{ MiB}) = 128\text{ KiB}$，流式在途内存封顶 $(2 + 1) \times 128\text{ KiB} = 384\text{ KiB}$；即使宽行触发 $1\text{ MiB}$ 字节上限，在途缓冲仍严格控制在 $3\text{ MiB}$ 以内。
2. **百万行流式导出**：导出 $1{,}000{,}000$ 行、平均 $256\text{ B/行}$ 的结果集（原始净载荷约 $256\text{ MB}$），采用有界分块解码直写磁盘临时文件、不物化全量结果，增量物理内存峰值预算控制在 $\le 128\text{ MiB}$。

#### 关键性能预算（Apple Silicon 实机 Release 基线，待实测检验）

| 指标 | 初始预算 | 达标观测口径 |
|---|---|---|
| 无连接冷启动至可操作 | 中位数 $\le 1.5\text{ s}$，空闲物理内存 $\le 180\text{ MiB}$ | 至少 10 次启动测量，延迟初始化驱动与索引 |
| $10\text{ 万行} \times 20\text{ 列}$ 首屏可交互 | 引擎首批可读至首屏可交互 $P95 \le 150\text{ ms}$ | 分段记录库等待、引擎解码、跨边界传输与布局耗时 |
| $60\text{ Hz}$ 连续滚动 $30\text{ s}$ | $P95$ 帧耗时 $\le 20\text{ ms}$，无 $> 100\text{ ms}$ 主线程停顿 | 覆盖视图复用与等宽格式化 |
| $200\text{ 列} + 8\text{ MiB}$ 长值 | 横向导航流畅、展开不阻塞输入、不误写预览 | 可见列策略与后台按需解码 |
| $100\text{ 万行}$ 流式导出 | 增量物理内存峰值 $\le 128\text{ MiB}$，行数与边界值全一致 | 验证慢磁盘背压与取消清理 |
| $100$ 轮取消与会话关闭 | 零误取消、零遗留控制任务、连接与句柄完全回落 | 覆盖并发双标签与迟到事件 |

### 12.3 可靠性

- **写前落盘（Write-before-act）**：变更提交与导出任务在进入执行阶段前持久化任务元数据与目标身份绑定；执行终态先落回执再通知界面更新。
- **未知提交不重放**：在发送前、发送中、提交应答前后注入断线时，凡无法确认服务端是否已提交，一律进入 `PendingVerification`，展示目标身份与核验步骤，由用户核实后再决定是否新起修正，绝不自动重试原计划。
- **防重复提交**：同一 `plan_id` 在进入执行或已终态后拒绝二次启动；提交按钮在执行期间幂等防连点。
- **原子文件落盘与升级自保**：导出文件经同目录临时文件原子重命名落盘；本地状态库升级先做完整备份，旧版程序拒写新格式。
- **单机到多入口演进**：首版单进程静态集成，无跨进程状态同步负担；后续接入 CLI 与受控 MCP 时，仍复用同一引擎契约与本地回执表，保持单一语义真源。

### 12.4 安全基线

- **认证与最小权限**：优先引导用户在高敏感环境使用数据库只读账号；`SafetyProfile` 中的 `ReadOnlyGuard` 下发服务端只读会话指令（MySQL `SET SESSION transaction_read_only = ON`；PostgreSQL `SET SESSION CHARACTERISTICS AS TRANSACTION READ ONLY`）作为纵深防误触，但绝不宣称替代数据库账号权限。
- **凭据零暴露**：凭据仅存系统凭据库，禁止通过命令行参数传递明文密码；日志、导出配置与诊断包仅保留白名单净化字段；菜单栏与辅助说明不显示任何连接或业务数据。
- **传输与中间人防护**：远程连接默认采用 `VerifyFull` 校验证书与主机名，四档 `tls_policy` 严禁静默降级；SSH 主机密钥变化立即阻断连接；经 SSH 隧道访问时仍保留原目标身份校验。
- **本地留痕控制**：`Protected` 与 `ReadOnlyGuard` 档位下的查询历史与结果缓存默认不落盘；临时文件限定容量并在退出及异常重启时清理；默认禁止服务端读取客户端本地文件。
- **未来扩展/AI 边界**：默认关闭、按项目显式授权、只读元数据优先、外发上下文可检查；任何模型建议只能进入待审查草稿，禁止静默执行或扩大工具权限。

---

## 13. 关键取舍

| 常见设计或前序备选 | 本蓝图的处理 | 理由 |
|---|---|---|
| 用 `⌘S` 直接向数据库提交图形修改 | **替换** | `⌘S` 留给本地文件/草稿保存；数据库写入须用带环境名的显式提交动作，避免保存肌肉记忆误写生产库 |
| 按环境名硬编码（如匹配 `"prod"`）控制安全策略 | **替换** | 将 `EnvironmentTag`（纯语义视觉）与三档 `SafetyProfile` 正交解耦，适配任意团队命名且行为可审计 |
| 图形提交仅复核被修改列 | **替换** | 改为短事务内 `SELECT ... FOR UPDATE` 回读并按 `TypedValue` 复核整行所有已加载非生成列（[ADR-0001](file:///Users/hanbd/Code/project-tableray/TableRay/docs/adr/0001-row-level-loaded-column-conflict-verification.md)），防止跨字段并发覆盖 |
| 客户端私自给多语句 SQL 脚本包裹隐式 `BEGIN...COMMIT` | **删除** | MySQL 下 DDL 会隐式提交，私自套事务会制造虚假原子承诺；改为逐条遇错即停并三段如实报告 |
| 启动本地常驻后台服务 / HTTP 守护进程承载引擎 | **删除（首版）** | 首版进程内直接调用无界面引擎，消除本地端口暴露、守护进程保活与额外 IPC 复杂度，仍保留 UI 解耦与无界面测试能力 |
| 1.0 表结构设计器直接开放改列/删列/改名执行 | **后置（1.x）** | 1.0 仅对建简单表、增常规列与索引开放直执，其余归为 `PlanOnly` 并支持一键发送到 SQL 标签兜底，守住正确性边界 |
| 1.0 跨环境比较页直接提供“一键同步执行” | **后置（1.x）** | 首版先做到整库/单表精准比较、候选改名人工裁决、风险明示与脚本导出，待执行前复检与部分失败恢复打磨完善后再开放直写 |
| 1.0 CSV 导入支持 `Upsert` 覆盖已有行 | **后置（1.x）** | 1.0 仅支持 `InsertOnly` 与 `InsertIgnore` + 分批遇错即停 + 导出剩余行，避免在导入模块引入高风险静默覆盖 |
| 应用启动时遍历服务器所有库和对象构建全局树 | **删除** | 仅加载当前库对象、其他库按需延迟加载，避免多库环境下启动卡顿与无谓元数据负载 |
| 为导出结果在后台暗中重跑任意用户 SQL | **删除** | 任意手写 SQL 可能带副作用或极高开销；截断结果禁止伪装全量，全量导出仅由用户显式发起受支持读取 |
| 1.0 同时支持 SQLite、Redis、时序库及 MySQL 8.0 / MariaDB | **后置（1.x+）** | 首版聚焦 **MySQL 8.4 + PostgreSQL 17** 两大主流关系型数据库跑通完整闭环，避免再扩异构/文件/非关系型引擎稀释正确性与原生体验 |
| 跨异构方言结构比较（如 MySQL ↔ PostgreSQL） | **后置 / 不入主线** | 1.0 结构比较严格限定为同方言同版本，避免不可逆类型映射和语义猜测误导发布审核 |
| 运行时动态插件 ABI | **后置** | 驱动与方言按编译期契约注册，在第二个真实数据库实现落地前不背负动态 ABI 兼容包袱 |
| 跨库数据比较与同步（T07）、原生备份封装、ER 建模 | **后置（1.x 按回退频次排期）** | 聚焦日常查改与发布前结构审查两大最高频痛点，后续按真实回退排行每次只引入一项重能力 |
| 数据看板、团队云协作、通用报表平台 | **删除** | 保持本地、离线、高密度的专业开发工具定位，不向协作 SaaS 漂移 |

---

## 14. 分阶段计划

| 阶段 | 核心交付内容 | 端到端可观测验收标准 |
|---|---|---|
| **M1 · 原型验证（0.0）** | 原生工作区壳层、合成双环境查表与空格检查器、最小化菜单栏三态入口、MySQL 8.4 与 PostgreSQL 17 真实只读查询流式分块与防竞态取消、无界面验收入口、宽表与百万行导出基准实验 | 1. 合成同名两环境按键盘路径 `⌘K → 选测试环境 → 空格看完整长 JSON → Esc 回原单元格` 走通且零误选。<br>2. 两个工作窗口最小化后菜单栏仅现 1 个图标，恢复最后一个按偏好隐藏，菜单文本零敏感信息。<br>3. MySQL 8.4 与 PostgreSQL 17 均通过双标签并发执行，A 标签连续取消 100 次不误杀 B 标签或后续查询。<br>4. 百万行流式导出增量内存峰值 $\le 128\text{ MiB}$，无界面引擎验收双库独立通过。 |
| **M2 · 只读自用（0.1）** | **T01** 双引擎连接与环境治理、对象树（含 PG `database → schema → table` 三层延迟加载）、稳定键分页浏览与精确复制；**T03** 独立会话查询、语句边界识别（含 PG `$$`）、零行与多结果集、PG 事务中止态提示、只读账号与权限缺口提示 | 1. 双引擎两环境同名表（含 PG 多 Schema 同名表）10 次交替定位零误选；大整数/`NUMERIC`/多行中文 JSON 复制后逐字一致。<br>2. 多结果集中第二结果报错保留第一结果与精确错误位置；PG 显式事务报错后正确进入 `InTransactionAborted` 并可一键回滚恢复。<br>3. 无权限、无匹配、加载失败呈现三种明确区分的状态。<br>4. 连续日常自用 7 天并记录所有切回旧工具的原因。 |
| **M3 · 编辑与导出（0.3）** | **T02** MySQL InnoDB 与 PostgreSQL 主键表本地暂存编辑、粘贴越界预览、变更审查、短事务整行已加载列锁定复核（含删除行与 `RowAlreadyDeleted`）及三值并发冲突处理；**T06** RFC 4180 / 电子表格安全 CSV 与 JSON 流式导出及任务中心；统一 `VerificationItem` 分级门控与防重放 | 1. MySQL 与 PostgreSQL 双库均通过两行订单并发提交冲突测试：他会话修改非编辑列或取消其一时整批拒绝写入且无部分提交，三值对比准确；已删行报 `RowAlreadyDeleted`。<br>2. 在发送前、发送中、提交应答前后注入断线，生成持久化 `VerificationItem`（结构化变更硬阻断同表写入、手写 SQL 触发同库横幅与写前二次确认），支持一键只读核验与手动消警且重启不自动重放。<br>3. 100 万行导出核对行数、边界值与字段序；磁盘满或取消时不覆盖已有目标文件。 |
| **M4 · 开发主力（0.6）** | **T04** 双引擎表结构设计、白名单简单 DDL 执行核验与复杂 DDL 一键发送 SQL 标签；CSV 客户端全文件预检、分批遇错即停导入（`InsertOnly` / `InsertIgnore` + 导出剩余行）；四档 `tls_policy` 与 SSH 隧道主机密钥校验；`ScriptRun` 逐条执行、基础补全、同窗单表唯一标签与草稿关闭保护 | 1. MySQL 与 PostgreSQL 开发库新增字段执行后重采元数据与预期一致；审查期间他会话新增同名字段导致旧计划失效并刷新差异。<br>2. CSV 对 `NULL`、空串、引号、中文与嵌入换行在双库往返导入导出逐字一致；中途遇错准确回滚该批、报告已提交批次并导出未导入剩余行。<br>3. 错误证书、主机名不匹配与 SSH 主机密钥变化全部阻断且无静默降级。<br>4. 含活动事务/中止态或未提交草稿的标签关闭时触发显式保护，数据视图有草稿时阻止同表静默 DDL。 |
| **M5 · 跨环境审查与内测（0.9）** | **T05** 同方言同版本（MySQL 8.4 ↔ 8.4、PostgreSQL 17 ↔ 17）库级/Schema 级与单表快捷结构比较、双引擎方言规范化、候选改名人工二选一、未覆盖清单与迁移脚本/预检导出；桌面端与无界面计划一致性验证；深浅色/高对比度/输入法/窄窗覆盖；本地存储升级迁移演练 | 1. MySQL 与 PostgreSQL 各自通过结构比较：开发库多出 `remark`、测试库独有 `legacy_code` 时默认脚本仅新增 `remark`，在临时副本应用后重比差异消失且 `legacy_code` 仍在未处理清单；`AUTO_INCREMENT` / 序列当前值噪声不误报，候选改名默认不选。<br>2. 双库黄金快照交由桌面端与无界面测试入口产出的规范化差异、风险、依赖序与 SQL 完全一致。<br>3. 5 名试用者独立完成核心任务并准确回答“将写哪个库、是否已生效、能否重试”，三项均零误判。 |
| **M6 · 稳定发布（1.0）** | 发行签名公证与干净账户安装演练、本地格式升级与降级拒写保护、无密码连接清单迁出恢复、脱敏诊断指南、第 12 章全量性能与耐久性回归（双引擎覆盖） | 1. 至少 10 个开发日、30 次范围内任务（覆盖 MySQL 与 PostgreSQL 的 T01–T06）独立完成率 $\ge 80\%$。<br>2. 数据误写、精度损失、凭据泄漏、未知提交自动重试四项阻断缺陷为零。<br>3. 启动、首屏、滚动、宽表、百万行导出与百轮取消全部达成预算基线。<br>4. 全新账户安装、旧版升级与无密码清单恢复演练全部通过。 |
| **后续（1.x+）** | 按真实回退频次逐项排期：跨环境受控结构同步、**T07** 跨库数据比较与受控同步、SQLite / MySQL 8.0 / MariaDB / Redis / 时序库等新驱动、XLSX 交换、离线 CLI、项目级受控 MCP | 每次仅推进一项重大能力；按能力矩阵补齐五态支持证据、独立故障注入与无界面契约测试，且不降低 1.0 核心主线质量门槛。 |

---

## 附录

### 附录 A：典型场景链路

#### 链路 1：多环境同名表高频查数与精确复制（T01）

```text
用户处于“开发 · sales”窗口 -> 按 ⌘K 输入 "orders"
  -> 搜索面板先出本地匹配，明确列示 [开发 · sales.orders] 与 [测试 · sales.orders]
  -> 方向键选 [测试 · sales.orders] 回车 -> 聚焦/打开“测试”窗口的 orders 表“数据”子视图
  -> 输入主键筛选条件(参数化) -> 网格定位目标行 -> 按 Space 展开右侧行检查器
  -> 在检查器内搜索 JSON 字段 -> 复制完整多行中文 JSON 与 64 位无符号大整数
     (若单元格为 Unloaded 预览，引擎先按 RowIdentity + 列号拉取完整原始值)
  -> 按 Esc 关闭检查器 -> 焦点精准回到网格原单元格
```

#### 链路 2：批量编辑遭遇并发冲突与未知提交（T02）

```text
用户在测试库 orders 表选中 2 行待处理订单 -> 批量修改状态并粘贴备注 -> 工具栏显示“已修改 2 行，尚未写入”
  -> 打开变更审查，核对环境[测试 · sales · orders]、字段前后值与参数化 SQL -> 点击“提交到测试库”
  -> 引擎冻结 RowChangePlan，在 Apply 短事务内按主键升序锁定并复核原值
  -> [分支 A · 并发冲突] 另一会话已提前取消其中 1 单 -> 引擎回滚整批，返回三值 ConflictRecord
       -> 界面高亮冲突行(原值/当前值/拟写值)，默认按钮“返回修改”，保留本地草稿，另一单未被部分写入
  -> [分支 B · 应答前断线] 发送 COMMIT 后网络中断 -> 引擎标记 TaskJob 为 PendingVerification 并落盘
       -> 菜单栏切为“待核实”，界面给出目标身份与核验步骤；应用重启后仍提醒核验，绝不自动重放
```

#### 链路 3：双标签并发查询与隔离取消（T03）

```text
标签 A(SessionHandle #1, gen=1) 执行全表慢查询 -> 进入 Streaming，用户可滚动已到达批次
标签 B(SessionHandle #2, gen=1) 同时执行另一条查询
用户切回标签 A 按 ⌘. 请求取消
  -> 引擎置标签 A 为 CancelRequested 并冻结 #1 的后续派发
  -> 经独立 Control 会话核验实例、连接标识与 gen=1 后发送取消指令
  -> 标签 A 原查询返回 Cancelled 且协议流清理完成 -> #1 解冻并承接用户排队的下一条 SQL
  -> 全程标签 B 不受影响，旧查询迟到事件因 run_id/gen 校验被安全丢弃
```

#### 链路 4：从开发库改表到发布前跨环境审核交付（T04 + T05 贯穿主场景）

```text
开发库打开 orders 表 -> 切换至表内“结构”子视图 -> 新增可空列 remark -> 检查 DDL 与风险
  -> 确认无未提交数据草稿 -> 在开发库执行 -> 引擎重采元数据确认 remark 定义符合预期
  -> 切回“数据”子视图插入测试记录验证 -> 菜单选择“与其他环境比较” -> 选定测试库
  -> 专有比较文档顶部锁定“期望结构：开发库 → 准备修改：测试库”
  -> 引擎对双端 SchemaSnapshot 执行规范化比较：
       - 开发库多出 remark (默认勾选，低风险新增)
       - 测试库独有 legacy_code (高风险删除，默认不勾选)
       - 未覆盖属性/分区单列于未处理清单
  -> 用户点击“导出迁移 SQL” -> 产出确定性迁移脚本 + 预检查询 + 未处理项清单
  -> 在临时副本执行该脚本后重新比较 -> remark 差异消失，legacy_code 仍清晰留在未处理清单
```

### 附录 B：关键顶层契约草图

以下草图仅用于锚定模块间语义边界，不代表具体语言实现或工程目录结构。

```text
// 1. 全链路唯一目标身份
record ObjectIdentity {
    connection_id:    ConnectionId
    config_revision:  u64
    account_context:  String
    database:         String
    schema:           Option<String>             // MySQL 为 None；PostgreSQL 为具体 schema（如 "public"）
    object_type:      Table | View | Index | Routine | Schema
    object_name:      String
}

// 2. 五态能力矩阵项与三档安全护栏
enum CapabilityLevel {
    Unavailable { reason: String }
    ReadOnly
    PlanOnly
    Executable
    Verifiable
}

enum SafetyProfile {
    Standard
    Protected
    ReadOnlyGuard
}

// 3. 统一待核实项与分级门控作用域
enum VerificationScope {
    Object(ObjectIdentity)                       // 结构化变更：硬阻断同表图形写与 DDL
    Database { connection_id: ConnectionId, database: String } // 手写 SQL：常驻横幅 + 写前二次确认
}

// 4. 不可变变更计划（供单表数据修改、单表 DDL、跨环境迁移共用顶层抽象）
record ChangePlan {
    plan_id:                PlanId
    kind:                   RowEdit | SingleTableDdl | CrossEnvMigration
    target:                 ObjectIdentity
    base_snapshot_revision: u64
    steps:                  List<PlanStep>       // 确定性排序
    prechecks:              List<PrecheckItem>
    risk_level:             Low | Medium | High
    uncovered_items:        List<UncoveredItem>
    allowed_action:         ExportOnly | ApplyWithConfirmation
}

// 5. 核心引擎顶层服务边界（UI 与无界面入口的唯一契约面）
interface CoreEngineService {
    open_session(profile_ref, credential_ephemeral, purpose) -> Result<SessionHandle, EngineError>
    close_session(session) -> Result<CloseOutcome, EngineError>

    start_query(session, sql_text, exec_scope) -> Result<RunHandle, EngineError>
    cancel_run(run) -> Result<CancelReceipt, EngineError>
    next_events(run, last_seq) -> Result<List<RunEvent>, EngineError>
    read_batch(result, cursor, row_limit, byte_budget) -> Result<TypedBatch, EngineError>

    prepare_row_changes(draft, base_snapshot_revision) -> Result<ChangePlan, EngineError>
    apply_plan(plan_id, approved_target, approved_scope) -> Result<TaskHandle, EngineError>

    capture_schema_snapshot(session, scope) -> Result<SchemaSnapshot, EngineError>
    diff_snapshots(desired, target) -> Result<SchemaDiff, EngineError>
    export_migration_bundle(diff, selected_ids, output_target) -> Result<BundleReceipt, EngineError>

    start_export(export_spec, output_target) -> Result<TaskHandle, EngineError>
    start_import(import_mapping, source_file) -> Result<TaskHandle, EngineError>
    get_task_receipt(task_id) -> Result<TaskReceipt, EngineError>
    probe_verification(verification_id) -> Result<VerificationProbeResult, EngineError>
    clear_verification_manually(verification_id, reason) -> Result<VerificationReceipt, EngineError>
}
```
