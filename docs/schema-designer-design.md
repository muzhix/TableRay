# TableRay 表结构与索引展示及变更设计方案（Schema Designer）

> 面向 MySQL 8.4 与 PostgreSQL 17 双引擎的单表结构、索引与 DDL 完整展示及受控变更方案 · 统一复用 `SchemaSnapshot → SchemaDraft → SchemaDiff → MigrationPlan` 管线 · 兼顾高频直觉与生产写入安全

| 元信息 | 内容 |
|---|---|
| **文档路径** | `docs/schema-designer-design.md` |
| **编制日期** | `2026-12-28` |
| **适用阶段** | `提前在当前阶段分步实施（原属 M4 · T04，底座直接复用于 M5 · T05）` |
| **上游权威** | [blueprint.md](../blueprint.md)（§7, §9, §11） · [DESIGN.md](../DESIGN.md)（§3–§6, §8） · [GLOSSARY.md](../GLOSSARY.md) · [dev-landing.md](../dev-landing.md)（§5, §6, §8.5） |
| **关联设计** | [row-commit-transaction-ux-design.md](row-commit-transaction-ux-design.md) · [workspace-ui-redesign.md](workspace-ui-redesign.md) · [ADR-0002](adr/0002-verification-items-and-object-write-gating.md) |
| **文档定位** | 内部设计评审与可执行工程落地方案（遵循 `DESIGN.md §1`，竞品对标仅用于内部评审，产品对外文案与代码中不出现任何竞品名称） |

---

## 1. 背景与现状痛点诊断

当前版本（M2/M3）的表文档标签内虽然预留了「结构」切换入口，但 [TableStructureReadonlyView.swift](../apps/macos/Packages/TableRayApp/Sources/TableRayApp/Workspace/TableStructureReadonlyView.swift) 仅作为过渡占位视图，存在 4 个明显短板：

1. **数据类型展示失真**：直接复用了分页查询结果返回的**传输协议层列头元数据**（如 MySQL wire protocol `ColumnType` 枚举名 `MYSQL_TYPE_LONGLONG`、`MYSQL_TYPE_VAR_STRING`、`MYSQL_TYPE_NEWDECIMAL`、`MYSQL_TYPE_BLOB`、`MYSQL_TYPE_DATETIME`），丢失了真实 DDL 定义（`bigint unsigned`、`varchar(64)`、`decimal(20,6)`、`mediumtext`、`datetime(6)`），开发者无法据此判断字段长度、精度、无符号或真实文本类型。
2. **结构属性信息过简**：仅展示 `# / 列名 / 方言类型 / 可空 / 主键` 5 列，缺少开发日常高频核对的 **默认值、附加属性（`AUTO_INCREMENT` / `IDENTITY` / 生成列 / `ON UPDATE`）、字符集与排序规则、外键引用、CHECK 约束、列注释** 及表级信息（存储引擎、表默认字符集、表注释）。
3. **缺失索引（Index）与原始 DDL 视图**：无法查看表上已建索引、复合索引列顺序、唯一性、算法（`BTREE / HASH / GIN / GiST`）、MySQL 可见性（`INVISIBLE`）或 PostgreSQL 部分索引条件（`WHERE`），也无法直接查看建表 DDL。
4. **不支持结构与索引的在线设计与变更**：哪怕是开发库加一个字段或加一条普通索引，也只能手写 `ALTER TABLE` / `CREATE INDEX`，尚未接入 `SchemaSnapshot → SchemaDraft → SchemaDiff → MigrationPlan` 受控管线。

---

## 2. 成熟产品最佳实践调研与取舍

对标 **TablePlus**、**DataGrip** 与 **Navicat** 在表结构与索引管理上的核心范式，提炼各自优势并结合 TableRay 的安全红线做取舍：

| 维度 | TablePlus | DataGrip | Navicat | TableRay 决策 |
|---|---|---|---|---|
| **视图切换形态** | 同表标签底栏直切：`Data / Structure / Index / Triggers / DDL`（DDL 以轻量弹窗呈现） | 右键弹出独立模态弹窗 `Modify Table`（内分 `Columns / Keys / Indexes / Checks`） | 独立设计标签页：`Fields / Indexes / Foreign Keys / Triggers / Options / SQL Preview` | **采纳同表标签底栏直切 + DDL 轻量气泡**：底栏左侧为 **`[ 数据 \| 结构 \| 索引 ]`** 三段统一原生网格切换 + 紧邻 **`[ DDL ]`** 弹出气泡（点击外部或 `Esc` 即关），保留同窗单表唯一标签与上下文恢复（详见 [schema-views-unification-redesign.md](schema-views-unification-redesign.md)） |
| **列属性呈现** | 主表格平铺完整 SQL 类型与全量列属性（含 `charset / collation / default / extra / fk / comment`），支持列搜索 | 树形/表格 + 右侧属性面板，双引擎方言语义精准 | 主表放核心列，选中某行后底部表单展示方言细节 | **核心高频列平铺于 AppKit `NSTableView` + 右侧检查器（`Space` 开关）承接低频/方言细节**，宽屏信息饱满、窄屏不挤爆 |
| **索引列编辑** | 独立 `Index` 视图，但复合索引靠手敲逗号分隔列名，易错 | 结构化多列选择（支持排序方向、前缀长度、表达式），区分 MySQL/PG 语法 | 独立 `Indexes` 页，弹窗多选列与调序，支持索引方法 | **独立 `索引` 子视图 + 结构化多列索引选择浮层**（勾选列、拖拽调序、`ASC/DESC`、MySQL 前缀长度、PG 方法与条件） |
| **DDL 预览与提交** | 本地暂存 + `DDL` 预览；但 **`⌘S` 直接提交执行**，无风险分级 | 底部实时 `SQL Script Preview`，支持微调或一键打开到 Console 执行 | `SQL Preview` 实时生成，保存即执行，无并发漂移校验 | **复用底部非模态 DDL 预览抽屉（`⌘⇧P`）+ 风险分级 + `⌘S` 严禁直写 DB + 白名单直执 / 高风险一键发 SQL 标签 + 快照漂移复检** |

---

## 3. 信息架构与交互设计

### 3.1 表文档底栏三段式网格切换 + DDL 轻量弹出气泡（零布局抖动）

遵循 `DESIGN.md §4.1`、`row-commit-transaction-ux-design.md` 与 [schema-views-unification-redesign.md](schema-views-unification-redesign.md) 的底栏布局，表文档底栏左侧为三段原生网格切换器与独立 DDL 气泡触发按钮：

```text
+----------------------------------------------------------------------------------------------------------------------+
| [ 数据 | 结构 | 索引 ] [ DDL ] |  7 列 · 3 索引 · 主键: id · InnoDB  |  [+ 新增列] [−]  |  [↩][✕] [DDL 预览] [提交] |
+----------------------------------------------------------------------------------------------------------------------+
```

- **三个统一网格子视图 + 一个按需弹出气泡**：
  1. **`数据`**：现有分页数据网格与受控行编辑（不变）。
  2. **`结构`**：真实方言列定义网格（AppKit `NSTableView`，无末尾操作列），单格内联编辑，本地暂存新增/修改/删除列草稿。
  3. **`索引`**：完整索引列表与单元格锚定结构化索引列编辑器（AppKit `NSTableView`，无末尾操作列），本地暂存新增/修改/删除索引草稿。
  4. **`DDL`（底栏锚定轻量 Popover）**：无论当前在 `数据 / 结构 / 索引`，点击底栏 `[ DDL ]` 向上弹出只读高亮建表 DDL 气泡（MySQL `SHOW CREATE TABLE`；PostgreSQL 规范化重建 DDL），带全高行号、语法高亮、`复制 / 在 SQL 标签打开 / 自动换行 / 刷新` 与紧凑表元信息底栏，**点击外部任意区域或按 `Esc` 立即关闭**。
- **单表统一 `SchemaDraft`**：`结构` 与 `索引` 共享同一份表级 `SchemaDraft`，用户在 `结构` 里新增列 `email` 后，切到 `索引` 即可立刻为待新增的 `email` 列建立索引，并在底部 DDL 预览抽屉统一按依赖顺序生成脚本（先加列、再建索引）。
- **上下文与焦点恢复**：在 `数据 / 结构 / 索引` 间切换或开关 `DDL` 气泡时，保留各自滚动位置、独立过滤词、选中行与草稿状态；切回 `数据` 精准恢复原 `RowIdentity` 单元格焦点（`DESIGN.md §6.2`）。

### 3.2 顶栏减噪与按需折叠过滤条

为保证 `数据 / 结构 / 索引` 切换时表头 Y 坐标零跳动，`结构` 与 `索引` 不再常驻冗余路径顶栏：

- 表级摘要（`7 列 · 1 索引 · 主键: id · InnoDB`）沉降至底栏 `footerMetrics`；
- 过滤框改为按需折叠（`⌘F` 或点击底栏「过滤」在表头上方展开单行过滤条，`Esc` 关闭），各视图独立记忆过滤词；
- 右侧属性检查器统一复用于窗口唯一右侧槽位（顶栏最右检查器按钮或 `Space` 开关）。

### 3.3 `结构 (Structure)` 主网格列规范（精简 7 列 + 独立表属性弹窗与列属性检查器）

采用 AppKit `NSTableView`（复用 `TableRayApp` 现有表格基础设施与双轨字体规范：`SF Pro Semibold 12pt` 表头 + `SF Mono 12pt` 技术标识与类型），并遵循统一的「两段式聚焦优先 + 右侧 `↕` 热区一步展开」单格编辑规则（详见 [structure-grid-and-table-properties-design.md](structure-grid-and-table-properties-design.md)）：

| 列序 | 列标题 | 建议宽度 | MySQL 8.4 展示内容 | PostgreSQL 17 展示内容 | 编辑交互（本地草稿） |
|---:|---|---:|---|---|---|
| 0 | `#`（沟槽） | `48 pt` | 序号 + `+ / • / −` 草稿态符号 | 序号 + `+ / • / −` 草稿态符号 | 只读；沟槽色标对齐 `DESIGN.md §3.1` |
| 1 | `列名` | `176 pt` | `COLUMN_NAME` + `PK` / `FK` 微徽标 | `attname` + `PK` / `FK` 微徽标 | 双击 / `Enter` / 直输内联编辑；已有列改名自动标为高风险 `PlanOnly` |
| 2 | `数据类型` | `176 pt` | 精确 `COLUMN_TYPE`（如 `bigint unsigned`、`varchar(64)`、`decimal(20,6)`、`mediumtext`、`datetime(6)`） | 精确 `format_type()`（如 `bigint`、`character varying(64)`、`numeric(20,6)`、`timestamptz(6)`、`jsonb`、`uuid`） | 单击右侧 `↕` 热区一步选预设；双击 / `Enter` / 直输进入 `NSComboBox` 自由改长度/精度 |
| 3 | `非空` | `56 pt` | 居中原生 Checkbox（勾选 = `NOT NULL`，主键行禁用勾选态） | 居中原生 Checkbox（勾选 = `NOT NULL`，主键行禁用勾选态） | 点 Checkbox 本体或聚焦后按 `Space`/`Enter` 切换；点空白区仅选中聚焦 |
| 4 | `默认值` | `140 pt` | 明确区分 `NULL`（弱灰）、`''`（空串）、字面量、`CURRENT_TIMESTAMP`（表达式） | 区分 `NULL`、字面量、`now()` / `gen_random_uuid()` / `nextval(...)` | 双击 / `Enter` / 直输编辑（空 = 无默认，`NULL` = SQL NULL，函数自动识别为表达式） |
| 5 | `附加属性` | `140 pt` | `auto_increment`、`on update CURRENT_TIMESTAMP`、`VIRTUAL / STORED GENERATED` | `IDENTITY (ALWAYS / BY DEFAULT)`、`GENERATED STORED` | 新增列点 `↕` 或双击切换 `AUTO_INCREMENT` / `IDENTITY`；已有列在检查器查看详情 |
| 6 | `注释` | `220 pt` | `COLUMN_COMMENT` | `col_description()` | 双击 / `Enter` / 直输内联编辑 |

> **表级属性编辑弹窗 & 右侧列属性检查器**：
> - **表级属性**：通过左侧对象树表名右键「编辑表属性…」、底栏表元信息摘要（如 `InnoDB · utf8mb4_0900_ai_ci`）或检查器顶栏按钮唤起独立 `TablePropertiesEditSheet` 弹窗，编辑表名、表注释、MySQL 存储引擎、独立二级联动的默认字符集与排序规则、`CONVERT TO` 转换开关、行格式与 `AUTO_INCREMENT` 起始值，并自带实时 `ALTER TABLE` 预览与 1.0 安全门控；
> - **右侧列属性检查器（`Space` 开关）**：选中任意列时可编辑字段级独立字符集/排序规则覆写（仅字符串列启用，默认显示「继承表默认」）、多行注释与基础属性，下方展示只读外键、`CHECK` 约束、触发器与 1.0 未覆盖项说明。

### 3.4 `索引 (Index)` 主网格与结构化编辑器

| 列序 | 列标题 | 建议宽度 | MySQL 8.4 展示内容 | PostgreSQL 17 展示内容 | 编辑交互（本地草稿） |
|---:|---|---:|---|---|---|
| 0 | `#`（沟槽） | `44 pt` | 序号 + `+ / • / −` 草稿态符号 | 序号 + `+ / • / −` 草稿态符号 | 只读 |
| 1 | `索引名` | `180 pt` | `INDEX_NAME`（主键显示 `PRIMARY` + `PK` 徽标） | `relname`（主键带 `PK` 徽标） | 新增索引自动按 `idx_<table>_<cols>` / `uk_<table>_<cols>` 生成并可手改 |
| 2 | `列与顺序` | `240 pt` | 有序胶囊，如 `order_no ASC`、`customer_note(32) ASC` 或 `(lower(status))` 表达式 | 有序胶囊，如 `status ASC`、`created_at DESC NULLS LAST`、`INCLUDE (amount)` | 点击打开**结构化列选择浮层**：勾选列（含草稿中待新增的列）、拖拽排序、切换 `ASC / DESC`、MySQL 填前缀长度 |
| 3 | `类型` | `100 pt` | `PRIMARY` / `UNIQUE` / `INDEX` / `FULLTEXT` / `SPATIAL` | `PRIMARY` / `UNIQUE` / `INDEX` | 新增时支持切换 `INDEX` / `UNIQUE`（主键与全文/空间为只读或 `PlanOnly`） |
| 4 | `算法 / 方法` | `96 pt` | `BTREE` / `HASH` | `btree` / `hash` / `gin` / `gist` / `brin` | 新增常规索引默认 `BTREE`，选非 B-Tree 方法自动标为 `PlanOnly` |
| 5 | `状态 / 条件` | `160 pt` | `VISIBLE` / `INVISIBLE`（警示徽标） | `VALID` / `INVALID`（错误徽标） + `WHERE <predicate>` 部分索引条件 | 完整只读展示；编辑高级条件归为 `PlanOnly` |
| 6 | `注释` | `160 pt` | `INDEX_COMMENT` | `obj_description()` | 支持新增索引填写注释 |

### 3.5 底部非模态 DDL 预览抽屉（`⌘⇧P`）与底栏提交动作组

直接复用 M3 的非模态抽屉交互范式，避免遮挡主表：

1. **草稿未修改态**：底栏仅展示表摘要 + `+ 列`（在 `结构` 视图）或 `+ 索引`（在 `索引` 视图）+ 刷新按钮（`ReadOnlyGuard` 下隐藏新增按钮）。
2. **本地暂存态**（产生任意列/索引增删改草稿）：
   - 底栏固定槽位激活：`草稿计数徽标（如 +2 列 · +1 索引）`、`↩ 撤销 (⌘Z)`、`✕ 放弃 (⌘⌥Z)`、`DDL 预览 (⌘⇧P)`、主动作按钮。
   - **主动作按钮按「执行资格 × `SafetyProfile`」动态渲染**：
     - 全部变更属于 **1.0 白名单 `Executable`** + `Standard` 档位：`✓ 提交「开发」 (⌘↵)`（点击触发前置校验 + 漂移复检 + 执行）
     - 全部变更属于 **1.0 白名单 `Executable`** + `Protected` 档位：`🛡 审查并提交「生产」 (⌘↵)`（强制展开抽屉并要求输入目标库名二次确认）
     - 含任意 **高风险 / 复杂 `PlanOnly`** 变更（无论档位）：主按钮切换为 **`在 SQL 标签打开 DDL`**，副按钮提供 `复制 DDL`，抽屉顶部明示高风险项清单与不可直执原因。
3. **抽屉内容结构**：
   - **顶部风险与事务提示条**：
     - 风险分级三元徽标（`低风险新增` / `中风险元数据修改` / `高风险结构变更 · 仅计划`）；
     - **方言 DDL 事务明示**：
       - MySQL 8.4：`MySQL DDL 会隐式提交且无法回滚，执行前请核对目标环境。`
       - PostgreSQL 17：`PostgreSQL 常规 DDL 在独立短事务内执行，失败将自动回滚（CONCURRENTLY 除外）。`
   - **左侧变更条目清单**：列出每条 `SchemaDiffItem`（可单项撤销）。
   - **右侧高亮 DDL 代码区**：实时显示精确参数化/转义后的多条 DDL 语句，支持一键复制或发送到当前库独立 SQL 标签（绝不自动执行）。

### 3.6 快捷键与关闭保护

| 快捷键 | 作用域 | 精确行为 |
|---|---|---|
| `⌘F` | `结构` / `索引` | 聚焦顶部列/索引过滤框 |
| `Space` | `结构` / `索引`（非单元格输入态） | 开关右侧列/索引属性检查器 |
| `⌘⇧P` | `结构` / `索引` | 开关底栏锚定的轻量 DDL 预览 Popover 气泡（点击外部或 `Esc` 即关） |
| `⌘↵` | `结构` / `索引`（有未提交草稿时） | 低风险 + `Standard` 原位直执；中/高风险或 `Protected` 自动弹出 DDL 预览 Popover 并聚焦确认区（受 `SafetyProfile` 与门控约束） |
| `⌘S` | 全视图 | **严禁向数据库提交 DDL**（仅触发本地草稿/SQL 文件保存提示） |
| `⌘Z` / `⌘⌥Z` | `结构` / `索引` | 撤销上一步草稿 / 放弃全部本地结构草稿 |
| `Esc` | 当前最内层 | 取消单元格输入 → 关闭索引列选择浮层 → 关闭 DDL 预览 Popover → 收起右侧检查器 |

关闭含未提交 `SchemaDraft` 的表标签或工作窗口时，强制弹出关闭保护（`放弃本地暂存并关闭 / 返回审查 / 取消`，遵循 `DESIGN.md §6.2`）。

---

## 4. 核心引擎领域模型与 SPI 契约（Rust）

所有结构模型均定义在 `tableray-domain`（纯无 I/O、零 `tokio` 依赖），遵循 `dev-landing.md §8.5`「通用骨架 + 强类型方言扩展枚举」约束，**严禁退化为弱类型 `HashMap<String, String>`**。

### 4.1 领域数据结构（`engine/crates/domain/src/schema.rs`）

```rust
/// 完整单表结构快照，绑定 ObjectIdentity、修订号与确定性内容摘要。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableSchemaSnapshot {
    pub identity: ObjectIdentity,
    pub dialect: Dialect,
    pub dialect_version: String,
    pub snapshot_revision: u64,
    pub schema_digest: String,            // 规范化内容 SHA-256，用于并发漂移复检
    pub captured_at: String,              // UTC RFC 3339
    pub comment: Option<String>,
    pub columns: Vec<ColumnSchemaSpec>,
    pub indexes: Vec<IndexSchemaSpec>,
    pub foreign_keys: Vec<ForeignKeySpec>,
    pub check_constraints: Vec<CheckConstraintSpec>,
    pub triggers: Vec<TriggerSummary>,
    pub table_meta: DialectTableMeta,
    pub raw_ddl: String,                  // MySQL SHOW CREATE TABLE / PG 规范化重建 DDL
    pub uncovered_items: Vec<UncoveredSchemaItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DialectTableMeta {
    MySql {
        engine: Option<String>,           // 如 "InnoDB"
        charset: Option<String>,          // 如 "utf8mb4"
        collation: Option<String>,        // 如 "utf8mb4_0900_ai_ci"
        row_format: Option<String>,
        auto_increment: Option<u64>,
        is_partitioned: bool,
    },
    Postgres {
        tablespace: Option<String>,
        relkind: String,                  // "r" 普通表 / "p" 分区父表 / "f" 外部表
        has_rls: bool,
        is_partitioned: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ColumnDefaultKind {
    None,
    Null,
    Literal(String),                      // 明确字面量默认值
    Expression(String),                   // 函数/表达式，如 CURRENT_TIMESTAMP / gen_random_uuid()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColumnSchemaSpec {
    pub ordinal: u32,
    pub name: String,
    pub data_type: String,                // 完整方言 DDL 类型（COLUMN_TYPE / format_type）
    pub nullable: bool,
    pub default_value: ColumnDefaultKind,
    pub is_primary_key: bool,
    pub comment: Option<String>,
    pub dialect_meta: DialectColumnMeta,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DialectColumnMeta {
    MySql {
        charset: Option<String>,
        collation: Option<String>,
        auto_increment: bool,
        on_update_expression: Option<String>,
        generation_expression: Option<String>,
        generation_kind: Option<String>,  // "VIRTUAL GENERATED" | "STORED GENERATED"
        extra_raw: String,
    },
    Postgres {
        collation: Option<String>,
        identity: Option<String>,         // "ALWAYS" | "BY DEFAULT"
        generation_expression: Option<String>,
        storage: Option<String>,          // "plain" | "extended" | "external" | "main"
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum IndexKind {
    Primary,
    Unique,
    Regular,
    Fulltext,
    Spatial,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum IndexSortDirection {
    Asc,
    Desc,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexKeyPart {
    pub ordinal: u32,
    pub column_name: Option<String>,      // 常规列
    pub expression: Option<String>,       // 表达式索引项（如 lower(email)）
    pub direction: IndexSortDirection,
    pub prefix_length: Option<u32>,       // MySQL SUB_PART
    pub nulls_order: Option<String>,      // PG "FIRST" | "LAST"
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexSchemaSpec {
    pub name: String,
    pub kind: IndexKind,
    pub method: String,                   // BTREE / HASH / GIN / GIST / BRIN
    pub key_parts: Vec<IndexKeyPart>,
    pub include_columns: Vec<String>,     // PG INCLUDE (...) 覆盖列
    pub comment: Option<String>,
    pub dialect_meta: DialectIndexMeta,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DialectIndexMeta {
    MySql {
        is_visible: bool,
    },
    Postgres {
        is_valid: bool,
        partial_predicate: Option<String>, // WHERE (...)
        tablespace: Option<String>,
    },
}
```

### 4.2 草稿、差异与不可变 DDL 计划模型

```rust
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableSchemaDraft {
    pub target: ObjectIdentity,
    pub base_snapshot_revision: u64,
    pub base_schema_digest: String,
    pub add_columns: Vec<DraftAddColumn>,
    pub alter_columns: Vec<DraftAlterColumn>,
    pub drop_columns: Vec<String>,
    pub add_indexes: Vec<DraftAddIndex>,
    pub drop_indexes: Vec<String>,
    pub alter_indexes: Vec<DraftAlterIndex>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SchemaRiskLevel {
    Low,                                  // 新增可空列、新增普通索引、仅改注释
    Medium,                               // 新增非空带默认列、新增唯一索引
    High,                                 // 改列类型/长度/改名、删列、改主键、删改索引、重建表
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DdlExecutionEligibility {
    DirectLowRisk,                        // 低风险变更，Standard 环境允许一键直执
    ConfirmRequired,                      // 中/高风险变更，须在 Popover/弹窗勾选确认后原位直执
    BlockedByPolicy,                      // ReadOnlyGuard 或权限不足，仅预览/复制
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DdlPlanStep {
    pub step_index: u32,
    pub target_kind: DdlStepTargetKind,
    pub target_name: String,
    pub summary: String,
    pub sql: String,
    pub risk_level: SchemaRiskLevel,
    pub requires_confirmation: bool,
    pub requires_non_tx: bool,            // PG CONCURRENTLY 须在事务外执行
    pub risk_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SingleTableDdlPlan {
    pub plan_id: String,                  // "plan_<ulid>"
    pub target: ObjectIdentity,
    pub post_apply_target: ObjectIdentity,// 重命名表后用于自动回读的新对象身份
    pub dialect: Dialect,
    pub base_snapshot_revision: u64,
    pub base_schema_digest: String,
    pub eligibility: DdlExecutionEligibility,
    pub overall_risk: SchemaRiskLevel,
    pub transaction_notice: String,       // 方言 DDL 事务告知文案
    pub steps: Vec<DdlPlanStep>,
    pub combined_sql: String,
    pub uncovered_warnings: Vec<String>,
}
```

### 4.3 `DriverSession` SPI 扩展（`engine/crates/domain/src/spi.rs`）

在现有 `DriverSession` trait 上新增两个最小、正交的方法：

1. `capture_table_schema_snapshot(&mut self, target: &ObjectIdentity) -> BoxFuture<'_, Result<TableSchemaSnapshot, EngineError>>`
   - 在 `Metadata`（或 `Browse`）只读会话执行，批量查询系统目录构造完整 `TableSchemaSnapshot`；
   - 严格区分 `Permission`（无权读取元数据）与对象不存在，严禁将无权限伪装为空列列表。
2. `execute_ddl_step(&mut self, sql: &str) -> BoxFuture<'_, Result<(), EngineError>>`
   - 仅由 `tableray-runtime` 在专用 `SessionPurpose::Apply` 会话上调用；
   - PostgreSQL 对常规白名单 DDL 包裹显式短事务（`BEGIN ... COMMIT`），失败自动 `ROLLBACK`；MySQL 直接按序执行并诚实记录每步回执；传输层在执行/提交应答前断线必须返回 `ErrorCategory::UnknownCommit`。

---

## 5. 双引擎元数据采集与方言 DDL 生成规范

### 5.1 MySQL 8.4（`engine/crates/mysql/src/schema.rs`）

- **元数据采集 SQL（按 `TABLE_SCHEMA = ? AND TABLE_NAME = ?` 参数化查询）**：
  1. **表级信息**：`information_schema.TABLES`（`ENGINE`, `TABLE_COLLATION`, `TABLE_COMMENT`, `ROW_FORMAT`, `CREATE_OPTIONS`），字符集由 `information_schema.COLLATION_CHARACTER_SET_APPLICABILITY` 映射；
  2. **列定义**：`information_schema.COLUMNS` 按 `ORDINAL_POSITION ASC` 排序，读取 `COLUMN_NAME`, `COLUMN_TYPE`（完整类型如 `bigint unsigned`、`varchar(64)`、`decimal(20,6)`、`datetime(6)`）, `IS_NULLABLE`, `COLUMN_DEFAULT`, `CHARACTER_SET_NAME`, `COLLATION_NAME`, `COLUMN_KEY`, `EXTRA`, `GENERATION_EXPRESSION`, `COLUMN_COMMENT`；
  3. **索引定义**：`information_schema.STATISTICS` 按 `INDEX_NAME, SEQ_IN_INDEX ASC` 聚合，读取 `NON_UNIQUE`, `COLUMN_NAME`, `EXPRESSION`, `COLLATION`（`A/D`）, `SUB_PART`, `INDEX_TYPE`, `IS_VISIBLE`, `INDEX_COMMENT`；
  4. **外键与约束**：`information_schema.KEY_COLUMN_USAGE` + `REFERENTIAL_CONSTRAINTS` + `TABLE_CONSTRAINTS` + `CHECK_CONSTRAINTS` + `TRIGGERS`；
  5. **权威原始 DDL**：执行 `SHOW CREATE TABLE \`db\`.\`tbl\`` 填充 `raw_ddl`。
- **MySQL 8.4 DDL 生成规则**：
  - 标识符统一反引号转义（内部 `` ` `` 转义为 `` `` ``），始终显式限定 `` `db`.`table` ``；
  - 新增列与新增索引支持合并或按依赖顺序输出标准 `ALTER TABLE` 语句：
    ```sql
    ALTER TABLE `sales_dev`.`orders`
        ADD COLUMN `remark` varchar(255) NULL DEFAULT NULL COMMENT '订单备注' AFTER `status`,
        ADD INDEX `idx_orders_status_created` (`status` ASC, `created_at` DESC);
    ```
  - 字符集/排序规则仅在显式偏离表默认时输出，避免冗余噪声；
  - 若 `DraftAddColumn.default_value` 为 `Expression`（如 `CURRENT_TIMESTAMP` 或 `(uuid())`），按 MySQL 8.4 表达式默认规范包裹括号，避免语法报错。

### 5.2 PostgreSQL 17（`engine/crates/postgres/src/schema.rs`）

- **元数据采集 SQL（基于 `pg_catalog`，按 `nspname = $1 AND relname = $2` 参数化查询，支持任意 schema）**：
  1. **表级信息**：`pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace LEFT JOIN pg_tablespace ts ON ts.oid = c.reltablespace` + `obj_description(c.oid, 'pg_class')`，读取 `relkind`, `relrowsecurity`, 表注释与表空间；
  2. **列定义**：`pg_attribute a LEFT JOIN pg_attrdef d ON d.adrelid = a.attrelid AND d.adnum = a.attnum LEFT JOIN pg_collation co ON co.oid = a.attcollation`（过滤 `a.attnum > 0 AND NOT a.attisdropped`），调用 `format_type(a.atttypid, a.atttypmod)` 还原精确类型、`pg_get_expr(d.adbin, d.adrelid)` 还原默认值/生成表达式、`col_description(a.attrelid, a.attnum)` 读取注释，并读取 `attnotnull`, `attidentity`, `attgenerated`, `attstorage`；
  3. **索引定义**：`pg_index ix JOIN pg_class ic ON ic.oid = ix.indexrelid JOIN pg_am am ON am.oid = ic.relam`，结合 `ix.indisprimary`, `ix.indisunique`, `ix.indisvalid`, `ix.indnkeyatts`, `ix.indkey`, `ix.indoption`, `pg_get_indexdef(ix.indexrelid)` 与 `pg_get_expr(ix.indpred, ix.indrelid)` 精确还原键列顺序、排序方向、`NULLS FIRST/LAST`、`INCLUDE` 覆盖列、表达式与部分索引 `WHERE` 谓词；
  4. **外键、CHECK 与触发器**：`pg_constraint`（`contype IN ('p','f','c','u')` + `pg_get_constraintdef(oid)`）与 `pg_trigger`（过滤 `NOT tgisinternal`）；
  5. **权威原始 DDL**：基于上述 `pg_catalog` 结果按确定性顺序组装 `CREATE TABLE` + `CREATE [UNIQUE] INDEX` + `ALTER TABLE ... ADD CONSTRAINT` + `COMMENT ON`。
- **PostgreSQL 17 DDL 生成规则**：
  - 标识符统一双引号转义（内部 `"` 转义为 `""`），始终显式限定 `"schema"."table"`；
  - 遵循 PG 模块化 DDL 习惯拆分为清晰语句（支持在单一短事务内原子执行）：
    ```sql
    ALTER TABLE "public"."orders"
        ADD COLUMN "remark" varchar(255) NULL;
    COMMENT ON COLUMN "public"."orders"."remark" IS '订单备注';
    CREATE INDEX "idx_orders_status_created" ON "public"."orders" ("status" ASC, "created_at" DESC);
    ```

---

## 6. 变更安全门控与并发漂移复检状态机

### 6.1 单表分层风险直执判定矩阵

对齐 `blueprint.md §7.2`（不提供「发送到 SQL 标签」分流，全部单表变更均原位执行）：

| 变更操作 | 风险等级 | 执行资格 | 说明 |
|---|---|---|---|
| **新建简单表 / 增可空或带默认值列 / 增常规 B-Tree 索引** | `Low` | `DirectLowRisk` | `Standard` 一键直执；`Protected` 须输入库名 |
| **仅改列注释 / 仅改列默认值 / 改表注释 / MySQL 改表默认字符集（不 `CONVERT`）/ 改 `AUTO_INCREMENT`** | `Low` | `DirectLowRisk` | MySQL 仅改默认值生成无锁 `ALTER COLUMN ... SET/DROP DEFAULT` |
| **新增非空无默认列 / 新增 `UNIQUE` 或非常规索引（含 PG `CONCURRENTLY`）/ 改列可空性 / 改列字符集与排序规则** | `Medium` | `ConfirmRequired` | 弹出 `DDL 预览` Popover 勾选风险确认后原位直执（PG `CONCURRENTLY` 事务外执行） |
| **改列类型 / 改列名 / 删列 / 删索引 / 重命名表 / 换引擎 / `CONVERT TO` / 改行格式** | `High` | `ConfirmRequired` | 弹出 `DDL 预览` Popover 或表属性弹窗显式勾选高风险确认（`Protected` 同步核对库名）后原位直执 |
| **`ReadOnlyGuard` 只读护栏** | 任意 | `BlockedByPolicy` | 仅支持预览与复制 DDL，禁止执行 |

### 6.2 执行前 4 道硬护栏（`tableray-runtime::schema::apply`）

```text
用户触发提交白名单 SingleTableDdlPlan
  ├─ 护栏 1：校验 SafetyProfile（ReadOnlyGuard 拒执；Protected 校验二次目标库名确认）
  ├─ 护栏 2：校验同表数据视图无未提交 EditDraft（存在则拦截并提示先提交或放弃数据草稿）
  ├─ 护栏 3：校验 VerificationItem 门控（命中 Object 级硬阻断；命中 Database 级须携带二次知情令牌）
  ├─ 护栏 4：在 Apply 会话重采 TableSchemaSnapshot 并比对 schema_digest：
  │           ├─ 不一致 -> 立即作废旧 plan_id，返回 Conflict(SchemaDrifted) 并刷新前端结构视图
  │           └─ 一致   -> 落盘 task_jobs(kind='ddl_apply', status='running')
  │                        -> 按方言执行白名单 DDL 步骤
  │                        ├─ 成功 -> 重采 TableSchemaSnapshot 核验预期 -> 落盘 ExecutionReceipt -> 返回新快照
  │                        ├─ 明确失败 -> 记录失败步骤与错误码（PG 自动回滚；MySQL 如实报告已执行/失败步骤）
  │                        └─ 应答前断线 -> 落盘 Object 级 VerificationItem(PendingVerification)，硬阻断同表后续写入
```

---

## 7. 跨语言 FFI 与 macOS 壳层落地清单

### 7.1 UniFFI 接口新增（`engine/crates/ffi`）

- `capture_table_schema(session_id, target) -> FfiTableSchemaSnapshot`
- `prepare_single_table_ddl_plan(draft) -> FfiSingleTableDdlPlan`（纯确定性、零写锁，用于前端实时刷新底部 DDL 预览抽屉与执行资格判定）
- `apply_single_table_ddl_plan(session_id, plan_id, approved_target, acknowledged_db_verifications) -> FfiDdlApplyReceipt`（内含执行后自动重采的新 `FfiTableSchemaSnapshot`）

### 7.2 Swift 模块拆分（`apps/macos/Packages/TableRayApp/Sources/TableRayApp/`）

- `Services/TabDocumentModels.swift`：
  - `TableSubViewMode` 扩展为 `.data` / `.structure` / `.indexes` / `.ddl`；
  - `TableTabDocumentState` 新增 `schemaSnapshot: AppTableSchemaSnapshot?`、`schemaLoadingState`、`schemaDraft: AppTableSchemaDraft`、`ddlPreviewPlan: AppSingleTableDdlPlan?`、`isDdlPreviewDrawerExpanded: Bool`。
- `SchemaDesigner/`（新建/完善目录）：
  - `TableSchemaHeaderBar.swift`：表级元数据摘要条 + 过滤框 + 属性检查器开关；
  - `TableStructureGridView.swift`：基于 AppKit `NSTableView` 的真实结构展示与内联草稿编辑（取代原 `TableStructureReadonlyView`）；
  - `TableIndexGridView.swift`：索引主表 + `IndexColumnsPickerPopover.swift`（结构化多列选择、排序、方向与前缀长度）；
  - `TableDdlReadonlyView.swift`：只读建表 DDL 高亮视图 + 复制/发送到 SQL 标签；
  - `TableSchemaInspectorView.swift`：右侧列/索引/表级只读约束（外键、CHECK、触发器、未覆盖项）检查器；
  - `TableDdlPreviewDrawer.swift`：底部非模态 DDL 预览与风险/事务提示抽屉（与 `TableChangePreviewDrawer` 视觉风格完全一致）。

---

## 8. 分阶段实施路线与验收标准

鉴于你计划在本阶段提前实现，建议按 **2 个可独立交付与验收的切片** 推进，确保每步完成后 `./scripts/check.sh` 与 `./scripts/test-dbs.sh` 全绿：

### 切片 1：真实元数据采集 + 只读 `结构 / 索引 / DDL` 视图（立即可见、修复截图全部展示痛点）

- **Rust**：`tableray-domain::schema` 模型 + MySQL 8.4 / PostgreSQL 17 `capture_table_schema_snapshot` + `tableray-ffi` 暴露 `capture_table_schema`。
- **Swift**：底栏升级为 `数据 | 结构 | 索引 | DDL`，替换 `TableStructureReadonlyView` 为完整只读 `TableStructureGridView`、`TableIndexGridView`、`TableDdlReadonlyView` 与右侧 `TableSchemaInspectorView`。
- **验收标准**：
  1. MySQL 8.4 `orders` 表准确展示 `bigint unsigned`、`varchar(64)`、`decimal(20,6)`、`mediumtext`、`datetime(6)`、字符集/排序规则、默认值、Extra、外键与注释，零 `MYSQL_TYPE_*` 残留；
  2. PostgreSQL 17 同名表准确展示 `format_type()` 类型、`IDENTITY`、默认值、部分索引 `WHERE` 与多 Schema 路径；
  3. 索引页完整列出主键、唯一索引、复合索引列顺序与算法；DDL 页完整呈现可复制建表语句；
  4. 无权限账号打开结构页呈现明确「权限不足」态，不伪装为空表。

### 切片 2：单表结构与索引在线设计器（完整 T04 受控变更闭环）

- **Rust**：`TableSchemaDraft → SchemaDiff → SingleTableDdlPlan`（双引擎方言 SQL 生成 + 风险分级）+ `apply_single_table_ddl_plan`（含数据草稿互斥、`schema_digest` 漂移复检、执行后重采核验与 `VerificationItem` 断线闭环）。
- **Swift**：`+ 列` / `+ 索引` 本地暂存编辑、结构化索引列选择浮层、底部非模态 DDL 预览抽屉（`⌘⇧P`）、按 `SafetyProfile` 与白名单分级提交、高风险一键发送到 SQL 标签、草稿关闭保护。
- **验收标准**：
  1. 双引擎开发库新增可空列与复合索引，预览 DDL 精准、点击「提交到开发库」执行成功并自动重采刷新，切回 `数据` 页可立即写入新列；
  2. 修改已有列类型或删除列时，UI 允许暂存并实时生成准确 `ALTER TABLE` 预览，直执按钮禁用并引导「在 SQL 标签打开 DDL」；
  3. 审查期间由另一会话修改表结构，点击提交触发 `SchemaDrifted` 拒绝执行并刷新最新结构；
  4. `数据` 页存在未提交 `EditDraft` 时，阻止同表执行 DDL；
  5. 发送 DDL 期间注入断线，落盘 `Object` 级 `VerificationItem` 硬阻断同表后续写入且重启不重放。
