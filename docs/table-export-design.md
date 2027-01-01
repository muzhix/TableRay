# Navicat 数据库表导出能力调研与 TableRay 对标实现方案

> 面向 MySQL 8.4 与 PostgreSQL 17 双引擎 · 基于 Navicat 官方一手文档的全景调研 · 对标 TableRay 现有无界面核心引擎与 macOS 原生壳层给出分阶段可落地实现方案

| 元信息 | 内容 |
|---|---|
| **文档路径** | `docs/table-export-design.md` |
| **编制日期** | `2027-01-01` |
| **文档状态** | `Phase A & Phase B（P0）已落地实现并通过全量单测与门禁（双库容器实机验证待 Docker 环境）· Phase C/D 待排期` |
| **权威层级** | `blueprint.md > DESIGN.md > dev-landing.md > plan-*.md > code` |
| **上游与关联文档** | [blueprint.md](../blueprint.md)（§8, §10–§14） · [DESIGN.md](../DESIGN.md)（§1, §3–§7） · [GLOSSARY.md](../GLOSSARY.md) · [dev-landing.md](../dev-landing.md) · [ADR-0002](adr/0002-verification-items-and-object-write-gating.md) · [ADR-0003](adr/0003-uniffi-pull-event-stream-and-opaque-batch-payload.md) · [ADR-0012](adr/0012-schema-compare-spi-and-plan-only-boundary.md) |
| **合规声明** | 本文档为内部调研与设计评审材料；遵循 [DESIGN.md §1](../DESIGN.md)，产品对外文案、界面提示与代码中严禁出现任何竞品名称。 |

---

## 1. Navicat 数据库表导出能力全景调研

本章节严格依据 Navicat 官方一手文档（macOS / Windows 在线用户手册、官方产品特性矩阵与支持中心）整理，对公开手册未明确枚举的细分交互项在 §1.6 如实标注「未验证」，不采信二手博客推断。

### 1.1 入口与导出体系分工

Navicat 围绕「数据库表导出」并非只有单一入口，而是拆分为 **3 个直接导出机制** 与 **3 个高频重叠的相邻工具**。理解其职责边界对 TableRay 避免入口割裂至关重要：

#### 直接表导出机制

1. **Export Wizard（导出向导）**（官方手册：`Data Migration Tools → Export Wizard`）
   - **对象树入口**：在导航/对象面板右键（macOS Control-click）单张表、视图或多选表 → `Export Wizard`；或在对象工具栏点击 `Export Wizard`。
   - **多表批量导出**：在向导第 2 步对象勾选列表中支持一次勾选多张表/视图，并右键选择 **Export Selected to Same File**（合并为单文件，如 Excel 多工作表或单 SQL 文件）或 **Export Selected to Same Folder**（每表独立输出至同一目录）。
   - **表数据视图入口（带筛选/分页）**：在 Data Viewer 应用筛选、排序或选中行后点击工具栏 `Export`，提示导出 **Current X Records**（当前筛选/选中集）或 **Data in This Page**（当前页），随后进入 Export Wizard。
   - **查询结果入口**：在 Query Editor / Query Results 通过 `File → Export Result` 或结果工具栏/右键发起导出；若需在 Export Wizard 中作为可复用的定期/批量导出源，macOS 手册明确要求先将查询保存为已保存查询（Saved Query）。
2. **Dump SQL File（转储 SQL 文件）**（官方手册：`Dump & Execute SQL / Script File`）
   - 右键已打开的 **Database**、**Schema** 或 **选中的表** → `Dump SQL File` → 仅提供两个直出选项：
     - **Structure Only**（仅结构 DDL）
     - **Structure And Data**（结构 DDL + 表记录数据）
   - **关键特征**：直接弹出文件保存框（RDBMS 为 `.sql`），**没有多步选项配置对话框**；执行完成后提供 `Open` 按钮在查询编辑器中打开产物。官方手册中该菜单**不含「仅数据（Data Only）」选项**。
3. **Copy As（剪贴板快捷导出）**（官方手册：`Data Viewer → RDBMS Data Viewer`）
   - 在表数据或查询结果网格中选中单元格、行或列头，右键 `Copy As` 直接生成 SQL 或制表符文本到剪贴板（详见 §1.5）。

#### 相邻工具与关键分工边界

| Navicat 工具 | 官方入口 | 与表导出的真实分工 |
|---|---|---|
| **Data Transfer（目标设为 File）** | `Tools → Data Transfer` | **关键发现**：Navicat 并没有把细粒度 SQL 导出选项放在 `Dump SQL File` 中，而是放在了 `Data Transfer`（将 Target 切换为 `File`）的 `Advanced Options` 中——包括 `Drop`、`Drop with CASCADE`、`Create tables`、`Create records`、`Use complete insert`、`Use extended insert`、`Maximum statement size (KB)`、`Lock tables`、`Use transaction / Use single transaction`、`Include Auto Increment / Indexes / Foreign Keys / Triggers` 等。官方知识库也明确引导需要自定义 SQL 转储选项的用户改用 `Data Transfer → File`。 |
| **Backup & Restore → Extract SQL** | `Backup` 列表 → `New Backup` / `Extract SQL` | 内置备份产出专有压缩格式（Navicat 15–17 为 `.nb3`，早期为 `.psc`），支持 `Lock All Tables` / `Use Single Transaction (InnoDB)`；`Extract SQL` 可按对象选择将备份解包为 `.sql` 文件。 |
| **Data Dictionary（数据字典）** | `Tools → Data Dictionary` | Navicat 17 强化特性，面向结构文档交付（封面、目录、页眉页脚模板），输出 **PDF** 文档，不属于表数据导出。 |

### 1.2 Export Wizard 支持格式矩阵（Navicat 16 / 17）

依据官方产品特性矩阵（`navicat-premium-feature-matrix`、`navicat-for-mysql-feature-matrix`、`navicat-for-postgresql-feature-matrix`）与 macOS / Windows 在线手册：

| 类别 | 格式 | 扩展名 | 版本覆盖 | 平台覆盖 | 备注 |
|---|---|---|---|---|---|
| 文本类 | Text file | `*.txt` | 全版本（含 Essentials / Lite） | macOS / Windows / Linux | 通用定界文本 |
| 文本类 | CSV file | `*.csv` | 全版本 | macOS / Windows / Linux | 逗号分隔值 |
| 文本类 | HTML file | `*.html`, `*.htm` | 全版本 | macOS / Windows / Linux | HTML `<table>` 输出 |
| 文本类 | XML file | `*.xml` | 全版本 | macOS / Windows / Linux | 支持元素或属性模式 |
| 文本类 | JSON file | `*.json` | 全版本 | macOS / Windows / Linux | JSON 对象数组输出 |
| 文本类 | SQL script file | `*.sql` | 全版本 | macOS / Windows / Linux | SQL 插入脚本 |
| 表格类 | Excel 97–2003 / Excel 2007+ | `*.xls`, `*.xlsx` | Standard / Enterprise / Premium | macOS / Windows / Linux | Essentials / Lite 不含；`.xls` 历史依赖 Office 组件 |
| 数据库类 | DBF / dBase file | `*.dbf` | Standard / Enterprise / Premium | macOS / Windows / Linux | 历史 xBase 格式 |
| 数据库类 | MS Access file | `*.mdb`, `*.accdb` | Standard / Enterprise / Premium | **仅 Windows 版** | macOS 明确不支持 |

- **MySQL 与 PostgreSQL 对比**：两者在 Export Wizard 的目标格式列表**完全一致**，差异集中在 SQL 转储与 `Data Transfer → File` 的方言语法选项（见 §1.4）。
- **版本演进说明**：当前 Navicat 官网实时矩阵中出现的 **Apache Parquet (`*.parquet`)** 为 **Navicat 18** 新增格式，不属于 Navicat 16 / 17 基线；ODBC、Paradox、Lotus 仅存在于导入向导而非导出向导。

### 1.3 Export Wizard 五步交互与选项清单

Navicat Export Wizard 采用固定 5 步向导，并支持将第 1–4 步配置保存为 **Export Profile** 供复跑或接入 **Automation** 定时批处理：

| 向导步骤 | 核心能力与官方明确记录的配置项 |
|---|---|
| **Step 1 · Choose File Format** | 单选目标文件格式；支持 **Load Profile** 直接加载历史导出配置。 |
| **Step 2 · Choose Saving Path** | 勾选源对象（表 / 视图 / 已保存查询）与对应 `Export to` 路径；多选右键支持 **Export Selected to Same File**（如 Excel 自动按表拆分 Worksheet）与 **Export Selected to Same Folder**；高级设置含 **Encoding**（字符编码，含 UTF-8 等）与 **Add Timestamp**（按指定时间格式向文件名追加时间戳防覆盖）。 |
| **Step 3 · Choose Fields** | 默认勾选 **All fields**；取消勾选后可按表在 **Available fields** 中选择导出列子集。 |
| **Step 4 · Choose Additional Options** | 按第 1 步格式动态展示：<br>• **通用行为**：`Append`（向已有文件追加而非覆盖）、`Continue on error`（遇错继续）、`Include column titles`（输出列头）、`Blank if zero`（数值为 `0` 时输出空）。<br>• **定界与类型格式化（TXT / CSV 及共享格式化项）**：`Record delimiter`（CR/LF/CRLF）、`Field delimiter`（逗号/Tab/分号/空格/自定义）、`Text qualifier`（`"`/`'`/无）、`Decimal symbol`（`.`/`,`）、`Date order`（YMD/MDY/DMY）、`Date delimiter`、`Zero padding date`、`Time delimiter`、`Binary data encoding`（`Base64` 或无编码）。<br>• **XML 专项**：`Use attributes format in XML`（勾选输出 `<RECORD Col="Val"></RECORD>`，未勾选输出子元素）。 |
| **Step 5 · Save and Start Export** | 展示实时进度条、已处理记录/对象数、日志、错误信息与取消按钮；支持 **Save Profile / Save Profile As**（macOS 落盘于 `~/Library/Application Support/PremiumSoft CyberTech/Navicat CC/.../Profiles`），可在 **Automation** 中编排为 `Batch Job` 并经 macOS CLI `-batchjob <Name>` 定时执行。 |

### 1.4 Dump SQL File 与 Data Transfer（Target = File）双库差异

| 维度 | MySQL（Navicat 行为） | PostgreSQL（Navicat 行为） |
|---|---|---|
| **DDL 与元数据来源** | 支持基于 `SHOW CREATE TABLE` 输出建表语句，并按选项包含 `DROP TABLE IF EXISTS`、`AUTO_INCREMENT`、索引、外键、触发器、视图及库级例程/事件。 | 输出 `CREATE SEQUENCE`、`ALTER SEQUENCE ... OWNED BY`、`CREATE TABLE`、索引、外键、触发器、视图与函数，并在数据写入后通过 `SELECT setval(...)` 同步序列当前值。 |
| **引用与删除保护** | 常用 `SET FOREIGN_KEY_CHECKS = 0` / 恢复包裹，避免因外键依赖顺序导致导入报错。 | `Data Transfer → Advanced Options` 提供 PostgreSQL 专属 **Drop with CASCADE** 与对象名大小写转换选项。 |
| **DML 插入选项（Data Transfer → File）** | `Use complete insert statements`（带列名）、`Use extended insert statements`（多行合并 `VALUES (...), (...)`）+ `Maximum statement size (KB)`、`Use delayed / ignore / replace insert`、`Lock source/target tables`、`Use transaction / Use single transaction`。 | `Use complete insert statements`、`Use extended insert statements`、`Use transaction / Use single transaction`、`Create tables` / `Create records` 独立开关。 |

### 1.5 数据网格 Copy As 快捷导出

依据 macOS 官方手册（`Data Viewer → RDBMS Data Viewer`），数据网格右键 `Copy As` 明确提供：

- **Insert Statement**：将选中行/单元格复制为 SQL `INSERT` 语句。
- **Update Statement**：将选中行/单元格复制为 SQL `UPDATE` 语句。
- **Tab Separated Values（TSV）**：细分为 3 个子项——`Field Name only`（仅列名）、`Data only`（仅数据）、`Field Name and Data`（列名与数据）。

### 1.6 官方公开文档未覆盖的边界（标注「未验证」）

为避免将第三方猜测当作既定事实，以下细节在 Navicat 官方公开文档中未逐项枚举，如需像素级对标需在实机客户端复核：

1. **Export Wizard 第 4 步各格式的细分勾选框清单**：公开手册未明确列举 Export Wizard 内部（而非 `Data Transfer → File` 内部）对 `*.sql` 是否独立提供 `CREATE TABLE` / `Extended Insert` / `Lock` / `Transaction` 开关；对 `*.json` 是否提供缩进美化或 NDJSON 开关；对 `*.html` 是否提供 CSS/边框配置；对 `*.dbf` 是否提供 dBase 版本选择；对 `*.xlsx` 是否提供自定义 Sheet 名或 1,048,576 行超限策略。
2. **Encoding 下拉完整枚举**：确认存在 `Encoding` 下拉与 `UTF-8`，但未逐条列明是否独立列出 `UTF-8 with BOM`、`GBK`、`Big5`、`Shift-JIS` 等编码。
3. **PostgreSQL `Dump SQL File` 内部数据语句形态**：未明确说明固定默认是输出 `INSERT INTO`（配 `BEGIN; ... COMMIT;`）还是 `COPY ... FROM stdin;`。
4. **macOS Apple Silicon 上 `.xls` 兼容状态与 Navicat 17 新增 `Copy As` 项**：未在公开手册中发现除 `Insert` / `Update` / `TSV` 外的其他 `Copy As` 格式声明。

---

## 2. TableRay 现有导出实现盘点与差距分析

### 2.1 现有底座盘点（已具备的工程与安全优势）

通过审计仓库现有代码，TableRay 已在 M3–M5 落地了一套架构非常干净的流式导出与任务中心底座，**多项核心安全与性能指标已经优于传统桌面工具**：

| 模块 | 现有源码锚点 | 已实现能力与优势 |
|---|---|---|
| **导出领域契约** | [engine/crates/domain/src/export.rs](../engine/crates/domain/src/export.rs) | 定义了互斥 4 态 `ExportScope`（`Selection` / `LoadedBuffer` / `FullTableBrowse` / `FullConfirmedQuery`）、`ExportFormat`（`Csv` / `Json`）、`CsvExportMode`（`Rfc4180Lossless` / `SpreadsheetSafe` 公式注入防护）、`CsvNullSentinel`（`EmptyUnquoted` / `Custom`）、`JsonExportStyle`（`JsonArray` / `Ndjson`）与 `ExportPreviewSample`。 |
| **流式执行与原子落盘** | [engine/crates/runtime/src/transfer/export.rs](../engine/crates/runtime/src/transfer/export.rs) | 1. **写前落盘**：先在 SQLite `task_jobs` 登记 `TaskKind::Export`，再注册 `TaskManager` 取消标记。<br>2. **有界背压**：`BatchLimits { max_rows: 512, max_bytes: 1 MiB, max_total_rows: None, preview_threshold_bytes: usize::MAX }` + `max_inflight_batches = 2`，百万行导出增量物理内存预算 $\le 128\text{ MiB}$。<br>3. **原子落盘**：写入同目录 `.tableray-export-<ulid>.tmp`（权限 `0o600`）→ `BufWriter` 刷盘 → `sync_all()` → `fs::rename`；取消或磁盘满立即清理临时文件，绝不损毁已有同名文件。<br>4. **防竞态取消**：经独立 `Control` 会话发送 MySQL `KILL QUERY` / PG `CancelToken` 并排空协议流。 |
| **原始值保真** | [engine/crates/domain/src/value.rs](../engine/crates/domain/src/value.rs) | 全程直接基于 `TypedValue` 编码：严格区分 `NULL` 与 `EmptyString`，JSON 支持 `preserve_big_numbers_as_string` 防止超出 IEEE-754 安全整数（$2^{53}-1$）的 `Int64`/`UInt64` 与 `Decimal` 精度丢失，`Blob`/`Unknown` 十六进制保真。 |
| **多文件原子暂存先例** | [engine/crates/runtime/src/schema/migration.rs](../engine/crates/runtime/src/schema/migration.rs) | `export_migration_bundle` 已验证目录包导出范式：所有子文件先 `0o600` 暂存并 `sync_all()`，全部落盘后再统一 `rename`。 |
| **UniFFI 与 macOS 壳层** | [engine/crates/ffi/src/m3_types.rs](../engine/crates/ffi/src/m3_types.rs)、[ExportSheetView.swift](../apps/macos/Packages/TableRayApp/Sources/TableRayApp/TransferTasks/ExportSheetView.swift)、[TaskCenterView.swift](../apps/macos/Packages/TableRayApp/Sources/TableRayApp/TransferTasks/TaskCenterView.swift) | 已基于 `AppModalSheetScaffold` 实现统一导出弹窗与实时样本预览，全量 SQL 导出强制展示 SQL 并经用户显式勾选确认（绝不暗中重跑手写 SQL）；路径完全经 `NSSavePanel` 授权传入 Rust。 |

### 2.2 对标差距与现存代码缺口清单

对照第 1 章调研与开发者高频工作流，TableRay 当前存在 **6 大核心差距（含 2 处现有实现缺口）**：

| 编号 | 差距类别 | 现有实现状态（源码实证） | 对标缺口与痛点 | 优先级 |
|---|---|---|---|---|
| **G1** | **现有导出功能缺口（选区与长值）** | `ConnectedWorkspaceController+Tasks.swift:117-169` 仅向 `selectionRows` 传入单个 `selectedRowIndex` 且 `unloadedLocators` 恒为 `[]`；`runtime/src/transfer/export.rs:326` 将 `unloaded_locators` 以 `..` 忽略，遇到 `TypedValue::Unloaded` 仅写出截断预览文本。 | 1. 无法导出多选行；<br>2. 含超过 4 KiB 长文本/JSON 的选中行导出会产生静默截断，违背 `blueprint.md §1.2 #3` 原始值保真原则。 | **P0** |
| **G2** | **SQL 脚本导出与表转储缺失** | `ExportFormat` 仅含 `Csv` 和 `Json`；虽已有 `SHOW CREATE TABLE`（MySQL）、`build_pg_raw_ddl`（PG）及 `DialectSqlEmitter`（ADR-0012），但尚未形成表级/库级 SQL 转储与 `INSERT` 数据导出管线。 | 开发/测试/发布场景最高频的「导出建表 DDL + INSERT 数据（或仅结构 / 仅数据）」能力完全缺失，用户被迫切回其他客户端。 | **P0** |
| **G3** | **网格 Copy As 快捷复制偏弱** | `GridTableViewCoordinator+ContextMenu.swift:27-94` 仅有 `精确复制单元格原值 (⌘C)` 与 `复制整行为 JSON`。 | 缺少日常贴入 SQL 调试、工单与 Excel 的 **复制为 SQL INSERT / UPDATE**、**复制为 TSV（含/不含表头）**、**复制为 CSV** 与 **复制为 Markdown 表格**。 | **P0** |
| **G4** | **CSV / 文本编码与格式细节未放开** | 引擎已有 `delimiter: u8`，但 `ExportSheetView.swift:297` 硬编码为 `","`；引擎固定写入无 BOM UTF-8 与 `CRLF`，无换行符、文本限定符、二进制编码（Hex/Base64）与 JSON 缩进美化选项。 | 中文用户用 Excel 双击打开 CSV 极易乱码（缺 **UTF-8 with BOM** 开关）；无法导 TSV 或分号分隔 CSV；JSON 缺少 Pretty Print 选项。 | **P0** |
| **G5** | **XLSX 导出、多表批量导出与列子集缺失** | 仅支持单表或单结果集导出全部列，无 `.xlsx` 编码器，无对象树多表勾选/批量导出，无文件名时间戳模板，无导出预设复用。 | 向业务/运营/财务交付报表时，`.xlsx`（含多表多 Sheet + 大整数防科学计数法）是刚需；批量导多张表只能逐张点开重复配置。 | **P1** |
| **G6** | **入口割裂与任务中心反馈不足** | 导出仅在工作区工具栏有按钮；对象树右键菜单（`ObjectBrowserOutlineView+ContextMenu.swift`）、`CommandRegistry`、`⌘K` 与应用菜单均未接入导出；`TaskCenterView.swift:44` 需手动点击刷新进度且完成后无「在 Finder 中显示」。 | 无法在侧栏对表/Schema/库右键直出转储或导出，也无法键盘 `⌘K` 直达；长导出过程缺乏无感实时进度反馈与产物一键定位。 | **P0** |

---

## 3. TableRay 对标取舍原则

TableRay 不做功能堆砌的「对话框迷宫」，而是坚持 `blueprint.md` 与 `DESIGN.md` 确立的四条红线，做**超越式对标**：

| 决策分类 | 纳入范围 | 设计取舍与理由 |
|---|---|---|
| **坚守并超越（已有护栏不可退让）** | • `TypedValue` 原始值保真<br>• 诚实范围契约（截断绝不冒充全量、禁暗中重跑手写 SQL）<br>• `0o600` 临时文件 + `sync_all` + 原子 `rename`<br>• 百万行流式有界内存（$\le 128\text{ MiB}$）<br>• CSV `SpreadsheetSafe` 公式注入防护<br>• `SafetyProfile` 与 `ObjectIdentity` 强绑定 | Navicat 的 `Append`（原地追加）若中途断线极易损坏目标文件，TableRay **不提供不安全的原地追加模式**（统一新文件原子落盘，覆盖前由 macOS `NSSavePanel` 显式确认）；同时保留「一键只读导出在 `ReadOnlyGuard` 下可用」与「`Protected` 下零敏感缓存落盘」。 |
| **核心对标并优化体验（P0 / P1）** | • **统一 SQL 导出入口**：融合 Navicat 的「右键快捷转储（仅结构 / 结构与数据）」与「细粒度 SQL 脚本配置」，不再把用户割裂在 `Dump SQL File` 与 `Data Transfer → File` 两个入口。<br>• **网格 `Copy As` 完整矩阵**：SQL `INSERT` / `UPDATE`、CSV、TSV（三态）、JSON、Markdown。<br>• **CSV / TXT / JSON 补完**：UTF-8 BOM、自定义分隔符/换行符/引号、二进制 Hex/Base64、JSON Pretty Print。<br>• **原生流式 `.xlsx`**：支持多表合并为单工作簿多 Sheet、冻结首行、大整数/高精度 `Decimal` 强制文本保真防 Excel 15 位浮点截断。<br>• **多表批量导出 + 列子集选择 + 导出配置预设（Export Preset）**。<br>• **一致性读快照**：多表全量导出可选开启只读可重复读事务，在不锁业务写流量的前提下保证跨表数据时间点一致。 | 既覆盖 95%+ 真实研发与交付高频场景，又在跨表一致性、长值完整性与 Excel 大整数保真上解决传统工具的经典坑位。 |
| **低频可选扩展（P2，按需排期）** | • **Apache Parquet (`.parquet`)**：面向数据分析/数仓交换，复用编解码槽位。<br>• **XML / HTML 表格**：纯文本流式编码器，复杂度低，按用户需求决定是否启用。<br>• **离线 CLI 批处理（`tableray-cli export`）**：复用同一无界面引擎与导出预设，配合 macOS `launchd` 或 CI 执行定时导出。 | 符合 `blueprint.md §8.3` 与 `§13`，避免首版引入本地常驻守护进程与重型 Automation 调度 UI。 |
| **明确不做（Non-Goals）** | • **MS Access (`.mdb` / `.accdb`)**：Windows 专有且生态萎缩。<br>• **DBF (`.dbf`)**：10 字符列名截断与古老类型系统违背保真原则。<br>• **Excel 97–2003 (`.xls`)**：65,536 行旧格式已淘汰，统一使用 `.xlsx`。<br>• **专有加密/二进制备份格式（如 `.nb3`）**：违背 `blueprint.md §1.2 #5`「资产可带走、脱离客户端可独立使用」原则。 | 保持引擎精简、许可证合规（`cargo-deny` 零 GPL/AGPL）与产品心智清晰。 |

---

## 4. TableRay 对标实现方案

### 4.1 总体架构与 Crate DAG 归属

严格遵循 [dev-landing.md](../dev-landing.md) 与 [docs/agents/rust-engine.md](agents/rust-engine.md) 的 7-Crate 单向无环依赖约束（CI 由 `./scripts/check-boundaries.sh` 强制校验）：**`tableray-runtime` 严禁依赖 `tableray-mysql` 或 `tableray-postgres`**，所有方言相关 SQL 导出逻辑通过 `tableray-domain` 定义的 SPI Trait 注入（与 [ADR-0012](adr/0012-schema-compare-spi-and-plan-only-boundary.md) 保持完全一致的架构模式）。

```mermaid
flowchart TB
    subgraph Shell["macOS 原生壳层 (apps/macos/Packages/TableRayApp)"]
        Entry["多入口统一收敛<br/>对象树右键 / 工具栏 / ⌘K / Copy As"]
        Sheet["渐进式 ExportSheetView<br/>单表轻量 · 多表展开 · 预设加载"]
        TaskUI["TaskCenterView<br/>自动轮询进度 · 取消 · Finder 定位"]
        CmdBus["CommandRegistry & NSSavePanel/NSOpenPanel"]
    end

    subgraph FFI["装配与边界层 (tableray-ffi / tableray-acceptance)"]
        Bridge["UniFFI Async 契约 + 驱动/方言导出器注入"]
    end

    subgraph Runtime["无界面核心运行时 (tableray-runtime)"]
        Orch["ExportOrchestrator<br/>单表/多表调度 · 一致性读快照 · Unloaded 回读"]
        Codecs["ExportCodec 编解码槽位<br/>CSV/TSV · JSON/NDJSON · SQL · XLSX"]
        Staging["AtomicStagingWriter<br/>0o600 临时文件 · sync_all · 单/多文件原子替换"]
        PresetStore["SQLite V006 ExportPreset 存储"]
    end

    subgraph Domain["纯领域契约 (tableray-domain · 零 I/O)"]
        Contracts["ExportSpec · ExportFormat · CopyAsFormat · ExportPreset"]
        SPI["DialectSqlDumpEmitter SPI + DriverSession"]
    end

    subgraph Drivers["方言驱动层 (零互依赖)"]
        MySQL["tableray-mysql<br/>MySqlSqlDumpEmitter (MySQL 8.4)"]
        PG["tableray-postgres<br/>PostgresSqlDumpEmitter (PG 17)"]
    end

    Entry --> CmdBus
    CmdBus --> Sheet
    Sheet --> Bridge
    TaskUI --> Bridge
    Bridge --> Orch
    Bridge -.->|注册 SPI| MySQL
    Bridge -.->|注册 SPI| PG
    Orch --> Codecs
    Orch --> Staging
    Orch --> PresetStore
    Orch --> SPI
    Codecs --> Contracts
    MySQL --> SPI
    PG --> SPI
```

### 4.2 核心领域契约演进（`tableray-domain`）

#### 1. 导出格式与编码选项（`engine/crates/domain/src/export.rs`）

在保留既有字段向后兼容的前提下扩展 `ExportFormat` 与辅助类型：

```rust
/// 文本类导出的字符编码（默认 Utf8）
pub enum TextFileEncoding {
    Utf8,
    /// 带 UTF-8 BOM (0xEF 0xBB 0xBF)，解决 macOS/Windows Excel 双击打开中文 CSV 乱码
    Utf8Bom,
}

/// 文本行尾格式
pub enum LineEnding {
    Crlf, // RFC 4180 标准，CSV 默认
    Lf,   // Unix / macOS / SQL 脚本默认
}

/// 二进制列（Blob / Unknown）的文本序列化方式
pub enum BinaryEncoding {
    HexPrefixed, // 0x...（现有默认，与 SQL 语义一致）
    Base64,      // 兼容标准 Base64 交换
}

/// SQL 导出包含内容
pub enum SqlDumpContent {
    StructureOnly,
    DataOnly,
    StructureAndData,
}

/// SQL 数据插入形态
pub enum SqlInsertStyle {
    /// 单行 INSERT INTO tbl (c1, c2) VALUES (...);
    SingleRow,
    /// 批量多行 INSERT INTO tbl (c1, c2) VALUES (...), (...);
    Extended {
        max_rows_per_stmt: u32,   // 默认 500
        max_bytes_per_stmt: u32,  // 默认 1_048_576 (1 MiB)
    },
    /// 方言容错插入：MySQL INSERT IGNORE / PG INSERT ... ON CONFLICT DO NOTHING
    InsertIgnore {
        max_rows_per_stmt: u32,
        max_bytes_per_stmt: u32,
    },
}

pub struct SqlExportOptions {
    pub content: SqlDumpContent,
    pub insert_style: SqlInsertStyle,
    /// 是否输出列名列表（默认 true，避免目标表列序变化导致错位）
    pub include_column_names: bool,
    /// 是否在建表前输出 DROP TABLE IF EXISTS
    pub include_drop_table: bool,
    /// 仅 PostgreSQL 生效：DROP TABLE IF EXISTS ... CASCADE（高风险，默认 false）
    pub drop_cascade: bool,
    /// 是否用事务包裹单表/全量数据导入（默认 true；DDL 交互按方言说明）
    pub wrap_in_transaction: bool,
    /// MySQL：输出 SET FOREIGN_KEY_CHECKS = 0/1；PG：忽略或注释说明
    pub disable_foreign_key_checks: bool,
    /// MySQL：保留 AUTO_INCREMENT 起始值；PG：数据写入后输出 setval(...) 同步序列
    pub sync_auto_increment_or_sequence: bool,
    /// 仅对目标对象可见且可导出的二级索引、外键与注释
    pub include_indexes_and_constraints: bool,
    /// 仅支持单表/多表导出；对任意手写 SQL 查询结果导出仅允许 DataOnly 且需指定目标表名
    pub override_target_table_name: Option<String>,
    pub line_ending: LineEnding,
}

pub struct XlsxExportOptions {
    pub include_header: bool,
    pub freeze_header_row: bool,
    /// 大于 2^53-1 的整数与超过 15 位有效数字的 Decimal 强制以文本写入（默认 true，防止 Excel 精度丢失）
    pub preserve_precision_as_text: bool,
    /// 公式注入防护（同 CSV SpreadsheetSafe，默认 true）
    pub escape_formula_cells: bool,
    /// NULL 单元格显示（默认空单元格；可选自定义字面量如 "NULL"）
    pub null_display: Option<String>,
    /// 超出 Excel 单 Sheet 上限（1,048,576 行）时的策略：报错阻断或自动切分 Sheet（如 orders_2）
    pub on_row_limit_exceeded: XlsxRowLimitPolicy,
}

pub enum XlsxRowLimitPolicy {
    FailWithHint,
    SplitIntoSheets,
}

pub enum ExportFormat {
    Csv {
        mode: CsvExportMode,
        null_sentinel: CsvNullSentinel,
        include_header: bool,
        delimiter: u8,                  // 开放 ',' / '\t' / ';' / '|' / 自定义
        quote_char: u8,                 // 默认 b'"'
        line_ending: LineEnding,
        encoding: TextFileEncoding,
        binary_encoding: BinaryEncoding,
    },
    Json {
        style: JsonExportStyle,
        pretty_print: bool,             // 仅 JsonArray 时生效，默认 false（紧凑流式）
        preserve_big_numbers_as_string: bool,
        binary_encoding: BinaryEncoding,
    },
    SqlScript(SqlExportOptions),
    Xlsx(XlsxExportOptions),
}
```

#### 2. 导出范围、列投影与输出目标（`ExportScope` & `ExportDestination`）

```rust
/// 单个表导出条目（支持列子集与独立输出名）
pub struct TableExportItem {
    pub target: ObjectIdentity,
    /// None 表示全列；Some(cols) 按用户勾选顺序投影（严格经白名单标识符校验）
    pub selected_columns: Option<Vec<String>>,
    /// 若从表数据视图发起且附带当前筛选/排序，可传入 BrowseSpec；对象树批量导出时为 None
    pub browse_spec: Option<BrowseSpec>,
}

pub enum ExportScope {
    /// 网格选中的多行（修复 G1：支持多行 + 按 UnloadedCellLocator 回读全值）
    Selection {
        source_identity: Option<ObjectIdentity>,
        columns: Vec<ColumnMeta>,
        rows: Vec<TypedRow>,
        unloaded_locators: Vec<UnloadedCellLocator>,
        selected_columns: Option<Vec<String>>,
    },
    /// 当前已读内存缓冲（保留诚实截断标记）
    LoadedBuffer {
        source_identity: Option<ObjectIdentity>,
        columns: Vec<ColumnMeta>,
        rows: Vec<TypedRow>,
        is_truncated: bool,
        selected_columns: Option<Vec<String>>,
    },
    /// 单表全量导出（可带筛选排序与列投影）
    FullTableBrowse {
        connection_id: String,
        config_revision: u64,
        item: TableExportItem,
        consistent_snapshot: bool,
    },
    /// 用户显式确认的手写 SQL 全量导出
    FullConfirmedQuery {
        connection_id: String,
        config_revision: u64,
        database: String,
        schema: Option<String>,
        confirmed_sql: String,
        selected_columns: Option<Vec<String>>,
    },
    /// 多表 / Schema / 整库批量导出（新增）
    MultiTable {
        connection_id: String,
        config_revision: u64,
        tables: Vec<TableExportItem>,
        /// 多表开启单一只读 REPEATABLE READ 快照事务，保证跨表时间点一致
        consistent_snapshot: bool,
        /// 单表失败时默认 FailFast；用户显式开启后跳过失败表并在回执汇总
        continue_on_table_error: bool,
    },
}

pub enum ExportDestination {
    /// 单文件输出（单表全部格式、多表合并为单 SQL 文件或单 XLSX 多 Worksheet）
    SingleFile { path: String },
    /// 目录批量输出（每表一个文件，经 NSOpenPanel 授权目录）
    Directory {
        dir_path: String,
        /// 如 "{table}" 或 "{schema}.{table}_{timestamp}"
        filename_template: String,
        timestamp_format: Option<String>,
    },
}
```

#### 3. 网格快捷复制契约（`CopyAsFormat`）

```rust
pub enum CopyAsFormat {
    RawCell,                               // 现有 ⌘C 精确原值
    Tsv { include_header: bool, header_only: bool },
    Csv { include_header: bool, mode: CsvExportMode },
    Json { pretty: bool, preserve_big_numbers_as_string: bool },
    SqlInsert { include_column_names: bool, extended: bool },
    SqlUpdate,                             // 仅具完整主键的单表可用；无主键时明确禁用并提示原因
    MarkdownTable,                         // 自动转义 `|` 与换行，贴入 PR / Issue / 文档即用
}
```

- **全值前置拉取**：当用户选中的行包含 `TypedValue::Unloaded` 单元格时，在生成剪贴板文本前经 `fetch_cell_full_value` 补拉完整原始值（超出剪贴板安全阈值如 16 MiB 时明确提示改用文件导出，避免卡死系统剪贴板）。

#### 4. 方言 SQL 转储 SPI（`tableray-domain/src/spi.rs`）

为保持 `tableray-runtime` 对具体数据库驱动零依赖，新增无状态方言导出 SPI：

```rust
pub trait DialectSqlDumpEmitter: Send + Sync {
    fn dialect(&self) -> Dialect;

    /// 文件头注释（标注工具版本、方言版本、导出时间 UTC、源对象摘要、会话时区与未覆盖对象提醒）
    fn emit_file_header(&self, ctx: &SqlDumpHeaderContext) -> String;

    /// 会话前置语句（如 MySQL SET NAMES utf8mb4 / FOREIGN_KEY_CHECKS=0；PG SET standard_conforming_strings=on）
    fn emit_session_prologue(&self, opts: &SqlExportOptions) -> String;

    /// 单表结构 DDL（同时返回该表无法由 1.x 自动转储的 UncoveredItem 清单，如触发器/分区/RLS 等权限或能力缺口）
    fn emit_table_ddl(
        &self,
        snapshot: &TableSchemaSnapshot,
        opts: &SqlExportOptions,
    ) -> Result<(String, Vec<UncoveredItem>), EngineError>;

    /// 单行数据值格式化为合法、无注入风险的方言 SQL 字面量（严格基于 TypedValue + 列方言类型）
    fn format_typed_value_literal(
        &self,
        value: &TypedValue,
        column: &ColumnMeta,
    ) -> Result<String, EngineError>;

    /// 生成单条/批量 INSERT 语句头与尾（支持 SingleRow / Extended / InsertIgnore）
    fn emit_insert_prefix(
        &self,
        target: &ObjectIdentity,
        columns: &[ColumnMeta],
        opts: &SqlExportOptions,
    ) -> String;

    fn emit_insert_suffix(&self, opts: &SqlExportOptions) -> &'static str;

    /// 单表数据写完后的收尾（如 PG setval 同步序列）
    fn emit_table_post_data(
        &self,
        snapshot: &TableSchemaSnapshot,
        opts: &SqlExportOptions,
    ) -> String;

    /// 会话收尾语句（如恢复 FOREIGN_KEY_CHECKS=1 / COMMIT）
    fn emit_session_epilogue(&self, opts: &SqlExportOptions) -> String;

    /// 为网格 Copy As 生成单行 UPDATE 语句（基于主键精确 WHERE 条件）
    fn emit_copy_update_statement(
        &self,
        target: &ObjectIdentity,
        pk_columns: &[ColumnMeta],
        pk_values: &[TypedValue],
        columns: &[ColumnMeta],
        values: &[TypedValue],
    ) -> Result<String, EngineError>;
}
```

### 4.3 MySQL 8.4 与 PostgreSQL 17 双引擎导出语义矩阵

下表定义两个首发引擎在 SQL 转储、一致性快照与类型字面量编码上的精确契约，确保导出文件可在同版本目标库无损回放：

| 语义维度 | MySQL 8.4（`tableray-mysql`） | PostgreSQL 17（`tableray-postgres`） |
|---|---|---|
| **一致性读快照（多表/全表）** | 在独立 `Browse` 会话依次执行：<br>`SET SESSION TRANSACTION ISOLATION LEVEL REPEATABLE READ;`<br>`START TRANSACTION WITH CONSISTENT SNAPSHOT, READ ONLY;`<br>全部表读完后 `COMMIT;`（不持表锁、不阻塞 InnoDB 线上写）。 | 在独立 `Browse` 会话执行：<br>`BEGIN TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY;`<br>全部表读完后 `COMMIT;`（MVCC 严格一致读、零写阻塞）。 |
| **建表 DDL 来源** | 优先采集单表 `SHOW CREATE TABLE` 原始权威 DDL；当用户取消勾选 `include_indexes_and_constraints` 或 `sync_auto_increment_or_sequence` 时，基于 `TableSchemaSnapshot` 走 `MySqlMigrationEmitter` 确定性重建（并剥离 `AUTO_INCREMENT=N`）。 | 基于 `TableSchemaSnapshot` 规范化重建 `CREATE TABLE`、独立 `CREATE [UNIQUE] INDEX`、外键约束与 `COMMENT ON TABLE/COLUMN`；若存在自增序列且勾选序列同步，在数据后输出 `SELECT setval(pg_get_serial_sequence(...), COALESCE(MAX(col), 1), MAX(col) IS NOT NULL) FROM ...;`。 |
| **DROP 与外键处理** | `DROP TABLE IF EXISTS \`db\`.\`tbl\`;`；文件头尾配 `SET @OLD_FOREIGN_KEY_CHECKS=@@FOREIGN_KEY_CHECKS, FOREIGN_KEY_CHECKS=0;` 与恢复语句。 | `DROP TABLE IF EXISTS "schema"."tbl"`（仅当显式勾选 `drop_cascade` 时追加 `CASCADE` 并标高风险提示）；外键约束支持按需延后至表数据导入完毕后 `ALTER TABLE ... ADD CONSTRAINT` 发射，避免循环引用与加载期外键检查开销。 |
| **事务与批量插入** | `INSERT [IGNORE] INTO \`tbl\` (\`c1\`, \`c2\`) VALUES (...), (...);`；按 `max_rows_per_stmt` 与 `max_bytes_per_stmt`（防超出 `max_allowed_packet`）双阈值自动切片；可选 `BEGIN; ... COMMIT;`。 | `INSERT INTO "schema"."tbl" ("c1", "c2") VALUES (...), (...) [ON CONFLICT DO NOTHING];`；默认开启 `SET standard_conforming_strings = on;`，包裹于 `BEGIN; ... COMMIT;`。 |
| **类型字面量精确编码** | • `Null` → `NULL`<br>• `EmptyString` → `''`<br>• `Int64`/`UInt64`/`Decimal` → 原始数字字面量（不加引号）<br>• `Text` → 单引号包裹并严格转义 `'`、`\`、`\0`、`\n`、`\r`<br>• `Temporal` → `'YYYY-MM-DD HH:MM:SS.ffffff'`<br>• `Blob`/`Unknown` → `X'48656C6C6F'`（空字节为 `X''`） | • `Null` → `NULL`<br>• `EmptyString` → `''`<br>• `Int64`/`UInt64`/`Decimal` → 原始数字字面量（特殊 `NaN`/`Infinity` 走 `'NaN'::numeric`）<br>• `Text` → 仅转义 `'` 为 `''`（在 `standard_conforming_strings=on` 下反斜杠保留原样；含 NUL 字节显式报错）<br>• `Blob` → `'\x48656c6c6f'::bytea`<br>• `Temporal` / `UUID` / `JSONB` / 数组 → 保留原始字面量并按列类型显式转义 |
| **未覆盖对象诚实声明** | 若表含触发器、分区、生成列或权限不可见项，在导出脚本顶部注释区与 `ExecutionReceipt` 明示 `UncoveredItem` 列表，**绝不宣称产出为完整热备**。 | 同左：明确列出未包含的 RLS 策略、触发器、视图、函数、扩展与自定义类型，保持与跨环境结构比较（`T05`）一致的诚实口径。 |

### 4.4 流式编解码槽位、内存预算与可靠性设计

#### 1. 统一 `ExportCodec` 抽象（`engine/crates/runtime/src/transfer/codec.rs`）

将现有 `StreamRowEncoder` 升级为可扩展的多表编解码器接口：

```rust
pub trait ExportCodec: Send {
    fn begin_export(&mut self, meta: &ExportRunMeta) -> Result<(), EngineError>;
    fn begin_table(&mut self, table_ctx: &TableExportContext) -> Result<(), EngineError>;
    fn write_row(&mut self, row: &TypedRow) -> Result<(), EngineError>;
    fn end_table(&mut self, stats: &TableExportStats) -> Result<(), EngineError>;
    fn finish_export(self: Box<Self>) -> Result<CodecFinishStats, EngineError>;
}
```

- **单表流式路径**：`ExportOrchestrator` 驱动 `BatchLimits { max_rows: 512, max_bytes: 1 MiB, max_total_rows: None, preview_threshold_bytes: usize::MAX }` + `max_inflight_batches = 2`，每消费完 1 批立即释放，确保流式内存满足 `blueprint.md §12.2` 公式：
  $$M_{\text{stream}} \le (N_{\text{inflight}} + 1) \times \min(B_{\text{rows}} \times S_{\text{row}},\; B_{\text{bytes}}) + M_{\text{large\_cell}}$$
- **SQL 脚本导出**：按行直接写入 64 KiB `CountingBufWriter`；对于 `ExtendedInsert`，仅缓存当前待闭合语句的字节计数与行计数，触达阈值（默认 500 行或 1 MiB）立即输出 `;` 换行刷盘，常驻内存 $O(1)$。
- **XLSX 原生流式导出与依赖合规**：
  - 选用纯 Rust crate **`rust_xlsxwriter`**（双许可 **`MIT OR Apache-2.0`**，完全符合 [engine/deny.toml](../engine/deny.toml) 白名单，零 GPL/AGPL、零 OpenSSL/native-tls 依赖）。
  - 启用 `constant_memory` 特性（`rust_xlsxwriter = { version = "...", features = ["constant_memory"] }`）：每写完一行立即刷入受控临时文件，内存开销仅与单行大小成正比，从而在导出数十万行至百万行 `.xlsx` 时仍能将增量物理内存压在 $\le 128\text{ MiB}$ 预算内。
  - **Excel 经典坑位主动防护**：
    1. **大整数与高精度金额防截断**：Excel 数值底层为 IEEE-754 双精度浮点（仅 15 位有效数字），`Int64`/`UInt64` 绝对值 $> 2^{53}-1$ 或有效数字 $> 15$ 位的 `Decimal`（如雪花 ID、订单号、高精度金额）默认强制以文本单元格写出并在导出回执中提示，绝不静默变成 `1.23456789012345E+18`。
    2. **公式注入防护**：勾选 `escape_formula_cells` 时对以 `= + - @ \t \r` 开头的 `Text` 单元格写入文本字符串（或前导转义），防止打开 Excel 时触发 DDE/公式执行。
    3. **Worksheet 命名与行列硬上限**：自动净化 Excel 禁用字符（`[ ] : * ? / \`）并截断至 31 字符且去重（PG 多 Schema 同名表自动命名为 `schema_table`）；对超过 `1,048,576` 行（含表头）或 `16,384` 列的数据集，按 `XlsxRowLimitPolicy` 显式阻断提示或自动拆分为 `orders (2)` 工作表，绝不静默丢行。

#### 2. `Selection` 导出长值回读闭环（修复 G1）

- 当 `ExportScope::Selection` 的 `unloaded_locators` 非空时，`ExportOrchestrator` 在写临时文件前，校验 `config_revision`，经 `Browse` 会话按 `RowIdentity + column_ordinal` 逐个调用 `fetch_cell_full_value` 回读完整 `TypedValue` 并回填到待导出行。
- 若某行在导出前已被其他会话删除，立即中止导出并返回明确 `EngineError { category: Conflict, next_action: "选中行已变化或被删除，请刷新表数据后重新导出" }`，绝不把 `已省略 (8.0 MiB)` 预览文本静默写入导出文件。

#### 3. 单文件与多文件原子落盘（复用 `migration.rs` 已验证模型）

- **单文件目标**：同目录创建 `0o600` 临时文件 `.tableray-export-<ulid>.tmp` → `flush()` + `sync_all()` → 原子 `rename`。
- **目录批量目标（多表每表一文件）**：所有表分别写入目标目录内 `.tableray-export-<ulid>-<idx>.tmp`（`0o600`），每张表完成后 `sync_all()`；全部表成功后再顺序原子 `rename` 到目标文件名。若中途取消、磁盘满（`ENOSPC`）或 `FailFast` 报错，清理全部临时文件，确保目标目录不留下半成品残缺文件，也不覆盖任何已有同名文件。
- **文件名模板安全校验**：白名单占位符仅允许 `{database}`、`{schema}`、`{table}`、`{timestamp}`，严格过滤路径穿越字符（`/`、`\`、`..`、`NUL`），防止恶意表名逃逸出用户授权目录。

#### 4. 导出配置预设持久化（SQLite 不可变迁移 `V006`）

遵循 `docs/agents/rust-engine.md` 的不可变迁移规范，追加 `V006__export_presets.sql`（不修改 `V001`–`V005`）：

```sql
CREATE TABLE export_presets (
    preset_id       TEXT PRIMARY KEY,          -- 前缀 ULID: expr_...
    name            TEXT NOT NULL UNIQUE,      -- 用户自定义预设名，如 "Excel 交付标准" / "MySQL 完整转储"
    format_kind     TEXT NOT NULL CHECK (format_kind IN ('csv', 'json', 'sql_script', 'xlsx')),
    format_json     TEXT NOT NULL,             -- 序列化 ExportFormat（纯格式配置，不含凭据、连接地址或输出路径）
    filename_tpl    TEXT,                      -- 可选文件名模板（不含目录绝对路径）
    created_at      TEXT NOT NULL,             -- UTC RFC 3339
    updated_at      TEXT NOT NULL
);
```

- **隐私与 `SafetyProfile` 卫生**：`export_presets` 仅保存纯格式选项与相对文件名模板，**绝不持久化连接凭据、主机地址、SQL 正文或业务输出路径**；因此在 `Protected` 与 `ReadOnlyGuard` 环境下亦可安全读取预设且不泄露任何生产环境信息。

### 4.5 macOS 原生交互与渐进式 UI 设计（严守 `DESIGN.md`）

#### 1. 统一命令总线与多入口收敛（不堆叠图标墙）

将导出与任务中心全面纳入 [CommandRegistry.swift](../apps/macos/Packages/TableRayApp/Sources/TableRayApp/Services/CommandRegistry.swift)，保证应用菜单、工具栏、右键菜单、快捷键与 `⌘K` 全局检索的启用条件与禁用原因完全同源：

| 入口位置 | 菜单 / 命令项 | 快捷键 | 行为说明 |
|---|---|---|---|
| **对象树右键 · 单表 / 多选表** | `导出数据…`<br>`转储 SQL 文件 ▸`<br>　`• 仅结构 (.sql)…`<br>　`• 结构与数据 (.sql)…` | — | `导出数据…` 预选当前选中表（支持多选）并打开统一导出弹窗；`转储 SQL 文件` 直接走标准预设弹 `NSSavePanel` 极速直出并入任务中心（与 Navicat 一样顺手，但保留 `0o600` 原子写与任务回执）。 |
| **对象树右键 · Database / PG Schema** | `批量导出表数据…`<br>`转储 SQL 文件 ▸ [仅结构 / 结构与数据]` | — | 预勾选该库/Schema 下全部普通表进入多表导出弹窗，或一键转储整个库/Schema SQL。 |
| **表数据 / SQL 结果工具栏 & 主菜单** | `导出当前数据…`（主菜单 `文件 → 导出…`） | `⌘⇧E` | 打开导出弹窗，按当前活动标签上下文自动聚焦范围（选中行 / 当前已读 / 全量表或确认 SQL）。 |
| **数据网格右键（单格 / 多行选区）** | `复制为 ▸`<br>　`• 精确单元格原值` (`⌘C`)<br>　`• SQL INSERT 语句`<br>　`• SQL UPDATE 语句`（仅主键表）<br>　`• TSV（含列名与数据）`<br>　`• TSV（仅数据）`<br>　`• TSV（仅列名）`<br>　`• CSV（含列名）`<br>　`• JSON`<br>　`• Markdown 表格` | `⌘C`（单格） | 统一基于 `TypedValue` + 方言 SPI 格式化；无主键表或查询结果上 `SQL UPDATE` 显式置灰并给出禁用提示。 |
| **全局快速打开 (`⌘K`) & 工具菜单** | `导出当前视图数据…`<br>`打开任务中心…` | `⌘⇧E`<br>`⌘⇧J` | 键盘优先直达；遵守 IME 组合态回车保护。 |

#### 2. 渐进式 `ExportSheetView` 布局（严守 `ModalSheetDesignSystem` 与明暗高程）

避免把简单导出做成 Navicat 式强制翻 5 页的笨重向导，采用 **「单表一屏直出，多表左树右配，高级项按需折叠」** 的 macOS 原生渐进式 Sheet：

```text
+------------------------------------------------------------------------------+
| [图标] 导出表数据 · orders                    [开发 · sales]   [预设: 默认 ▾] |  <- L1 subtleSurface 顶栏
+------------------------------------------------------------------------------+
| (多表模式时左侧展开 220pt 对象与列投影清单) |  导出范围（单表模式）              |  <- windowBackground 滚动画布
|                                          |  ( ) 选中 12 行（自动补拉完整长值） |
|                                          |  ( ) 当前已读 1,000 行（已截断）   |
|                                          |  (•) 全表导出（应用当前筛选与排序）|
|                                          |                                   |
|                                          |  目标格式                          |  <- L2 elevatedCardSurface 分组卡
|                                          |  [ CSV / 文本 | JSON | SQL | XLSX ]|  <- interactiveAccent 激活态
|                                          |  ┌──────────────────────────────┐ |
|                                          |  │ 按格式动态呈现核心选项        │ |
|                                          |  │ ▸ 高级选项（编码/换行/一致性读）│ |
|                                          |  └──────────────────────────────┘ |
|                                          |                                   |
|                                          |  实时输出预览（前 3 行样本）       |  <- ReadOnlySqlCodeView / 等宽预览
|                                          |  ┌──────────────────────────────┐ |
|                                          |  │ INSERT INTO `orders` (...)   │ |
|                                          |  └──────────────────────────────┘ |
+------------------------------------------------------------------------------+
| ⓘ 导出不锁表 · 经临时文件原子落盘                  [取消]  [选择位置并导出…]    |  <- L1 subtleSurface 底栏
+------------------------------------------------------------------------------+
```

- **视觉与无障碍红线（`DESIGN.md §3.1`）**：
  - 全部色彩令牌取自 `DesignSystem/SemanticTokens.swift`（SwiftLint `no_raw_color_literals` 强制校验）；分组卡片使用 L2 `elevatedCardSurface` + `borderSubtle`，杜绝深色模式卡片凹陷；
  - 格式分段切换、勾选激活使用 `interactiveAccent`（严禁借用 `environmentDev`）；
  - SQL 预览区直接复用 `ReadOnlySqlCodeView` 单源语法色板，确保浅色 / 深色 / 提高对比度即时重绘；
  - `SQL` 模式下勾选 `DROP TABLE ... CASCADE` 等高风险项时使用 `AppInlineCallout`（图标 + 明确文字 + 警示语义色）提示，且实心按钮严格满足 WCAG AA（$\ge 4.5:1$）对比度；
  - 多表/列投影清单不滥用 `.accessibilityElement(children: .combine)`，保证 VoiceOver 可独立聚焦每一张表和列的 Checkbox。

#### 3. 任务中心实时体验增强（`TaskCenterView.swift`）

- 当 `TaskCenterView` 打开且存在 `running` 任务时，自动以轻量间隔（如 `500 ms`）拉取 `list_task_jobs` 更新进度条、当前表名、已写行数/字节数与耗时（数字启用 `.monospacedDigit()` 防止跳动），不再依赖手动点击刷新。
- 导出任务完成后，依据 `ExecutionReceipt` 记录的输出路径提供：
  - **在 Finder 中显示**（`NSWorkspace.shared.activateFileViewerSelecting([url])`）；
  - **在 SQL 标签中打开**（仅当产物为 `.sql` 且文件体积 $\le 10\text{ MiB}$ 时启用，大文件明确提示避免撑爆编辑器，且打开绝不自动执行）。
- 菜单栏（`StatusBarController`）继续严守 **零泄露约束**：导出运行中仅切为 `TableRayBusyTemplate`，文案固定为 `TableRay · 任务运行中`，严禁出现表名、库名或输出路径。

---

## 5. 分阶段落地路线图与验收矩阵

遵循 `AGENTS.md`「单次聚焦单张开发卡」与诚实交付纪律，将对标实现拆分为 4 个可独立合入与独立验收的阶段：

| 阶段 | 优先级 | 核心交付范围 | 涉及代码与迁移 | 端到端可观测验收标准 |
|---|---|---|---|---|
| **Phase A · 补齐短板与 Copy As** | **P0** | 1. 修复 `Selection` 多行选区传递与 `Unloaded` 全值回读；<br>2. 放开 CSV 分隔符（逗号/Tab/分号/自定义）、`UTF-8 BOM`、`LF/CRLF`、二进制 `Hex/Base64` 与 JSON `pretty_print`；<br>3. 落地网格右键 `Copy As` 完整菜单（SQL `INSERT` / `UPDATE` / TSV 三态 / CSV / JSON / Markdown）；<br>4. 接入 `CommandRegistry`（`⌘⇧E` / `⌘⇧J`）、`⌘K`、对象树右键菜单与 `TaskCenterView` 实时轮询 + Finder 定位。 | `domain/export.rs`、`runtime/transfer/export.rs`、`ffi/m3_types.rs`、`ExportSheetView.swift`、`GridTableViewCoordinator+ContextMenu.swift`、`ObjectBrowserOutlineView+ContextMenu.swift`、`CommandRegistry.swift`、`TaskCenterView.swift` | 1. MySQL 8.4 与 PG 17 双库实测：选中含 8 KiB 长 JSON + `NULL` + `""` + `UInt64::MAX` 的 5 行导出 CSV/JSON 逐字保真无截断；<br>2. `UTF-8 BOM` 文件前 3 字节为 `EF BB BF`，在 Excel/Numbers 正常解析中文；<br>3. 无主键表右键 `Copy As → SQL UPDATE` 显式置灰并显示原因；<br>4. 通过 `./scripts/check.sh` 与 `./scripts/test-dbs.sh`。 |
| **Phase B · 双引擎 SQL 导出与快速转储** | **P0** | 1. 定义 `DialectSqlDumpEmitter` SPI 并在 `tableray-mysql` / `tableray-postgres` 实现；<br>2. 支持单表/多表 `StructureOnly` / `DataOnly` / `StructureAndData`、`SingleRow` / `ExtendedInsert` / `InsertIgnore`、一致性读快照、MySQL `FOREIGN_KEY_CHECKS` 与 PG `setval` 序列同步；<br>3. 对象树表/Schema/库右键直出「转储 SQL 文件」与完整 SQL 导出选项；<br>4. 脚本头与回执输出 `UncoveredItem` 清单。 | `domain/spi.rs`、`mysql/src/dump.rs`、`postgres/src/dump.rs`、`runtime/transfer/sql_codec.rs`、`ffi/lib.rs`、`ExportSheetView.swift` | 1. **双库回放闭环**：MySQL 8.4 与 PG 17 各自将含大整数、`DECIMAL`、`BYTEA/BLOB`、微秒时间、多行中文、外键与自增序列的样本库导出为 `.sql`，在全新临时库完整回放后，逐表行数与每列 `TypedValue` 100% 一致，且自增序列下次插入不冲突；<br>2. 100 万行 SQL 流式导出增量物理内存 $\le 128\text{ MiB}$，中途取消零残留且不损毁已有文件；<br>3. `./scripts/check-boundaries.sh` 验证 `runtime` 零驱动依赖。 |
| **Phase C · 原生流式 XLSX、多表批量与预设** | **P1** | 1. 经 `cargo-deny` 校验接入 `rust_xlsxwriter`（`constant_memory`）；<br>2. 实现单表/多表 `.xlsx` 导出（单工作簿多 Worksheet、冻结首行、大整数/高精度 `Decimal` 文本保真、公式防护、1,048,576 行上限策略）；<br>3. 实现多表目录批量原子导出、列子集投影、文件名时间戳模板；<br>4. 新增 `V006__export_presets.sql` 持久化导出预设。 | `engine/Cargo.toml`、`runtime/transfer/xlsx_codec.rs`、`runtime/storage/migrations/V006__export_presets.sql`、`ExportSheetView.swift` | 1. 多表导出为单 `.xlsx` 后各表独立成 Sheet，超 15 位雪花 ID 与高精度金额在 Excel/LibreOffice 中逐位准确、不发生科学计数法截断；<br>2. 多表目录导出中途注入磁盘满/取消时，已暂存临时文件全部清理，目标目录零残缺文件；<br>3. `Protected` / `ReadOnlyGuard` 下验证不落盘任何敏感连接或业务路径；<br>4. 浅色 / 深色 / 提高对比度与 `1024 × 700` 窄窗全状态视觉验收通过。 |
| **Phase D · 扩展格式与离线 CLI（按需）** | **P2** | 1. 按需评估接入 `Parquet`（列式交换）或 `XML` / `HTML` 编码器；<br>2. 在 `tableray-cli` 落地后暴露 `tableray export --preset <name>`，复用同一 `CoreEngineFacade` 与回执表，支持用户经 `launchd` 或 CI 定时调度。 | `runtime/transfer/*_codec.rs`、`tableray-cli`（后续独立 crate） | 与桌面端共用同一份黄金样本测试集，产出文件（剔除可变时间戳后）字节级一致。 |

### 上游文档同步与阶段落地台账

按 `AGENTS.md` 文档权威顺序，已完成以下上游同步与 Phase A + Phase B 交付验证：

1. **[blueprint.md](../blueprint.md)**：已同步 `§8.1`、`§8.3` 与 `§11`（纳入多表一致性快照、列投影、CSV/JSON 扩展编码、SQL 脚本转储与 `format_rows_copy_as` 契约）。
2. **[dev-landing.md](../dev-landing.md)**：已同步 `§5.1`（`DialectSqlDumpEmitter` SPI）与 `§8.6`（流式导出与 Copy As 契约）。
3. **[ADR-0013](adr/0013-dialect-sql-dump-and-export-codecs.md)**：已新增并采纳，固化方言 SQL 转储 SPI、只读可重复读快照、原子落盘与统一 Copy As 决策。
4. **实测门禁状态**：
   - `Phase A` & `Phase B`（Rust 7-Crate DAG、MySQL 8.4 & PostgreSQL 17 SQL Dump Emitters、UniFFI 绑定零漂移、macOS SwiftPM 壳层与单测；已补齐 MySQL 焦点侧栏 `表 (N)` 分组右键、顶部数据库下拉、侧栏底栏 `+` 菜单及 `⌘K` 整库多表导出与快捷转储入口）：**已通过**（`rustfmt`、`clippy -D warnings`、`check-boundaries.sh`、`gen-bindings.sh --check`、`cargo-deny check licenses bans sources`、`cargo test --workspace` 全绿、`swiftformat --lint`、`swiftlint lint --strict` 0 违规、`swift test` 全量通过）。
   - **双库 Docker 实机验收（`./scripts/test-dbs.sh`）**：当前执行沙箱无 Docker Daemon Socket 权限，标为**未验证**，需在开启本机 Docker 环境后运行 `./scripts/test-dbs.sh` 补齐实机回放验证。
   - **`Phase C`（原生流式 `.xlsx`、`rust_xlsxwriter` 接入与 `V006__export_presets.sql`）与 `Phase D`**：待下一轮开发卡推进。

---

## 附录：一手参考来源

### A. Navicat 官方一手文档

- Navicat Online Manual (macOS): `https://www.navicat.com/manual/online_manual/en/navicat/mac_manual/index.html`（章节：*Data Migration Tools → Export Wizard*、*Data Transfer*、*Dump & Execute SQL / Script File*、*Backup & Restore*、*Data Viewer → RDBMS Data Viewer*、*Automation*、*Query → Query Results*）
- Navicat Online Manual (Windows): `https://www.navicat.com/manual/online_manual/en/navicat/win_manual/index.html?export_wizard.html`
- Navicat Support Center / KB: `https://help.navicat.com/hc/en-us`
- Navicat Official Feature Matrices:
  - `https://www.navicat.com/en/products/navicat-premium-feature-matrix`
  - `https://www.navicat.com/en/products/navicat-for-mysql-feature-matrix`
  - `https://www.navicat.com/en/products/navicat-for-postgresql-feature-matrix`
- Navicat Data Modeler Manual（用于区分 Data Dictionary 与 Export SQL 边界）: `https://www.navicat.com/manual/online_manual/en/navicat_data_modeler_4/win_manual/index.html`

### B. 第三方库许可与流式能力来源

- `rust_xlsxwriter`（MIT OR Apache-2.0，`constant_memory` / `streaming` 特性文档）: `https://docs.rs/rust_xlsxwriter`

### C. TableRay 仓库内依据文档与源码

- 产品与架构文档：[blueprint.md](../blueprint.md)、[DESIGN.md](../DESIGN.md)、[GLOSSARY.md](../GLOSSARY.md)、[dev-landing.md](../dev-landing.md)、[ADR-0012](adr/0012-schema-compare-spi-and-plan-only-boundary.md)、[engine/deny.toml](../engine/deny.toml)
- 现有导出核心源码：[engine/crates/domain/src/export.rs](../engine/crates/domain/src/export.rs)、[engine/crates/runtime/src/transfer/export.rs](../engine/crates/runtime/src/transfer/export.rs)、[engine/crates/runtime/src/schema/migration.rs](../engine/crates/runtime/src/schema/migration.rs)、[engine/crates/ffi/src/m3_types.rs](../engine/crates/ffi/src/m3_types.rs)、[ExportSheetView.swift](../apps/macos/Packages/TableRayApp/Sources/TableRayApp/TransferTasks/ExportSheetView.swift)、[TaskCenterView.swift](../apps/macos/Packages/TableRayApp/Sources/TableRayApp/TransferTasks/TaskCenterView.swift)、[ConnectedWorkspaceController+Tasks.swift](../apps/macos/Packages/TableRayApp/Sources/TableRayApp/Services/ConnectedWorkspaceController+Tasks.swift)、[GridTableViewCoordinator+ContextMenu.swift](../apps/macos/Packages/TableRayApp/Sources/TableRayApp/DataGrid/GridTableViewCoordinator+ContextMenu.swift)
