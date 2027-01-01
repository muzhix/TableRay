# TableRay M5 阶段增量实现全面审查报告与整改建议

> **审查对象**：`main` 分支 `f1d8ece256808e2ac733c809eba41cd321a69b83..HEAD`（`b5b90c4..b7e8057`，共 13 个提交，覆盖 `M5-01`～`M5-12` 工程与验收文档），对照 [blueprint.md](../blueprint.md)（§4.2, §7, §9, §14 M5）、[DESIGN.md](../DESIGN.md)（§3.1–§3.3, §4–§6, §8）、[ADR-0012](adr/0012-schema-compare-spi-and-plan-only-boundary.md)、[plan-m5.md](plan-m5.md) 及既有标杆模块（`ModalSheetDesignSystem`、`ExportSheetView`、`TableDdlPopoverView`）。
> **审查维度**：① 功能实现完整性、正确性、安全护栏与交互效率优化空间（重点剖析双端库/Schema/表手输痛点）；② macOS UI 界面风格一致性、表单与按钮排布、视觉层级、明暗外观与可访问性问题（含 `SchemaCompareEndpointSheet` 实机截图专项剖析）。
> **审查日期**：`2027-01-01`

---

## 0. 审查总览与核心结论

相比 M4 初版大面积“孤岛未接线”，M5 增量交付在**架构纪律与主链路贯通度**上明显更扎实：7-crate 依赖 DAG 零违规、`DialectNormalizer` / `DialectSqlEmitter` SPI 边界清晰、四个比较入口均已接通独立窗口、`T05` 双库自动化与黄金快照字节级一致性测试全绿、`V005` 只读 `user_version` 降级检查落地。

但在**真实可用性、引擎边角正确性、安全/存储契约细节以及 macOS UI 视觉一致性**四个维度上，当前实现仍存在多处 **P0/P1 级问题**，强烈建议在执行 `M5-12`（`R4` 视觉评审与 5 人安全理解内测）之前先行整改，避免将明显缺陷带入内测：

1. **双端配置交互极不友好（全链路手输，未复用引擎已有元数据发现能力）**：`SchemaCompareEndpointSheet` 的源端/目标端「数据库名称」「PostgreSQL Schema」与「单表范围」全部是裸 `TextField` 手动输入，不支持下拉选择或搜索；切换连接且新连接无默认库时还会残留上一个连接的库名；中间箭头为静态不可点击图标，无法在弹窗内一键互换双端；且右键单表进入时静默自动选中同方言第一个连接作为目标端（可能误指向生产环境）却不直接唤起配置确认。事实上，引擎侧 `openSession(purpose: .metadata)` + `listDatabases` / `listSchemas` / `listObjects` 及 `AppRuntime.openWorkspaces` 缓存均已具备，完全可以升级为“可下拉选择 + 过滤搜索 + 必要时手输兜底”的联动体验。
2. **Rust 核心引擎存在 2 处 P0 级 DDL 损坏/空转缺陷与多处 P1 级正确性/安全隐患**：
   - **PG 默认值被双重加引号损坏**：实库内省返回的 `'pending'::character varying` 被错误归类为 `Literal`，经 `format_column_default_clause` 后生成非法/损坏的 `DEFAULT '''pending''::character varying'`；
   - **PG `COLLATE` 与 `IDENTITY` 变更静默输出 0 条 SQL**：差异引擎已识别变更，但 SQL 发射器丢弃了这两个标志位，勾选后无任何语句输出；
   - 此外还有 PG `DESC NULLS LAST` 索引位掩码丢失、PG 分区子表误当普通表比对、批量采集吞错/将断网伪装成权限缺口、`CreateTable` 丢失生成列与 MySQL `INVISIBLE` 索引、`ModifyIndex` 阶段错序且注释变更触发整索引重建、UI 每次勾选都往 SQLite 写新 `change_plans` 记录且 `Standard ↔ Protected` 仍会落盘 `Standard` 侧快照、升级前 `fs::copy` 备份未先 `wal_checkpoint` 等问题。
3. **UI 弹窗与比较工作区存在明显风格割裂与布局/语义缺陷**：
   - 结合实机截图可见，`SchemaCompareEndpointSheet` 未复用全站统一的 `AppModalSheetScaffold` / `AppFormGroupCard` / `AppInlineCallout` 体系，浅色下白卡贴白底缺乏层次；连接 `Picker` 宽度未撑满卡片，与下方输入框严重不齐；底部「取消」与「采集快照并开始比较」分列最左最右，违背 macOS HIG 及本应用既有弹窗规范；目标端卡片强制全橙色边框/标题，与蓝色「开发」环境徽标冲突；
   - 比较主工作区存在**主动作层级倒置**（Footer 唯一主动作「导出迁移 SQL…」用了次级 `.borderedButton` 菜单样式，反而是 Header「重新采集」抢占 `.borderedProminent`，窄窗下甚至顶底同时出现两个导出按钮）、**候选改名裁决卡左右顺序颠倒**（左目标、右期望，与顶栏及常规详情卡完全相反，直接威胁 `R4` 10 秒方向识别门禁）、**安全护栏双横幅重复堆叠**、**预检 SQL 未走单源高亮色板且露出英文徽标**、**表差异组不可折叠且缺少键盘导航**、**`M5-09` 的 `AppMotion` 全站仅接入 1 处**等显著问题。

### M5 开发卡真实落地度核对表

| 卡号 | 能力域 | 台账当前状态 | 真实审查结论 | 关键缺陷与优化空间摘要 |
|---|---|---|---|---|
| `M5-01` | 领域契约与 SPI | 已完成 | **基本完成（有契约细节待补）** | `format_column_default_clause` 与 PG 采集契约不匹配；`RenameCandidate` 评分未考虑列名相似度；未包含 `PrechecksOnly` 导出模式 |
| `M5-02` | MySQL 8.4 快照/规范化/发射 | 已完成 | **主体可用（有 P1 边角缺陷）** | `record_mysql_catalog_gap` 把网络断连也归为权限缺口；`CreateTable` 丢失生成列与 `INVISIBLE`；`ModifyIndex` 未区分 `ALTER INDEX VISIBLE` 与注释变更；`ENUM` 大小写被强制小写 |
| `M5-03` | PostgreSQL 17 快照/规范化/发射 | 已完成 | **存在 P0 缺陷** | **P0**：`'...'::type` 默认值双重引号损坏；**P0**：`COLLATE`/`IDENTITY` 变更输出 0 SQL；**P1**：`DESC NULLS LAST` 丢失、分区子表误作普通表、吞掉权限/网络异常、`CreateTable` 丢生成列 |
| `M5-04` | 确定性差异引擎与改名裁决 | 已完成 | **主体扎实（有中危缺口）** | `RenameColumn` 附带定义修改时缺少 `NULL`/截断预检；`text→varchar` / `bigint→int` 等缩窄未标高风险；PG `tablespace` 差异会死循环 |
| `M5-05` | 迁移计划、原子导出与存储 | 已完成 | **存在 P1 性能/安全缺口** | 缺无状态 `preview_migration_plan` 致每次勾选写库膨胀；`persisted_to_local_store` 落盘前未置位；`Standard↔Protected` 漏拦 `Standard` 侧快照落盘；`ModifyIndex` 排在 Phase 7 存在列改 `TEXT` 报错隐患 |
| `M5-06` | FFI 契约与 `EngineClientM5` | 已完成 | **基本完成（缺辅助发现与预检接口）** | 未暴露 `rendered_prechecks_sql` / `PrechecksOnly` 原子导出；`export_migration_bundle` 未复核 `OnlineProfiles` `config_revision`；缺轻量 profile 元数据列表 API 支撑 UI 下拉 |
| `M5-07` | 比较窗口、入口与双端配置 UI | 已完成 | **交互与样式问题突出** | 端点库/Schema/表全手输；未用 `AppModalSheetScaffold`；`Picker` 未撑满；按钮排布与配色不规范；换连接残存旧库名；无一键互换；右键直入自动选目标风险高 |
| `M5-08` | 差异树、裁决卡与脚本导出 UI | 已完成 | **主流程通但 UI/逻辑瑕疵多** | `selectionStats.unhandledOrUncovered` 计数 Bug；裁决卡左右端方向颠倒；主动作层级倒置；双横幅重复；预检无语法高亮+英文徽标；表组不可折叠；缺字号同步与换行开关 |
| `M5-09` | 全站可访问性、窄窗与动态效果 | 自动化已完成 | **覆盖偏薄（未达全站收口）** | `AppMotion` 全站仅 1 处调用（`WelcomeView`/`ConnectionCenterSidebarView` 仍裸用 `.animation`）；`DiffItemRow` `.combine` 吞掉复选框独立 VoiceOver 操作；比较页无键盘方向键/空格遍历；`1024×700` Header/Filter/Footer 存在拥挤裁切风险 |
| `M5-10` | SQLite 升降级演练与 V005 | 已完成 | **降级保护过关，备份有隐患** | `v99` 只读预检零修改实现正确；但升级前 `fs::copy` 未先 `PRAGMA wal_checkpoint(TRUNCATE)`，存在未归档 WAL 页丢失风险 |
| `M5-11` | 双库 T05 与黄金快照一致性 | 已完成 | **自动化全绿，但用例未覆盖上述 P0/P1** | 现有双库夹具仅测简单列增删与改名，未覆盖 PG 带 cast 默认值、`IDENTITY`/`COLLATE`、分区子表、`DESC NULLS LAST`、生成列建表、无权账号实库负向测试 |
| `M5-12` | R4 视觉评审与 5 人内测 | 待人工执行 | **强烈建议先整改再执行** | 若直接进入 `R4` 与 5 人内测，裁决卡左右反向、手输库表、双横幅与按钮排布将直接影响评审与安全理解评分 |

---

## 第一部分：功能实现深度审查与优化建议

### 1.1 高优先级体验痛点：双端配置全靠手输，而非联动选择

用户在实机体验中直接指出了最突出的可用性短板：**「双库比对相关项是手输的，不是选择的，就很不方便」**。审查 [SchemaCompareEndpointSheet.swift](../apps/macos/Packages/TableRayApp/Sources/TableRayApp/SchemaCompare/SchemaCompareEndpointSheet.swift) 与 [SchemaCompareViewModel.swift](../apps/macos/Packages/TableRayApp/Sources/TableRayApp/SchemaCompare/SchemaCompareViewModel.swift) 后，梳理出以下 6 个具体功能缺陷：

1. **数据库名、PG Schema、单表名全部为裸文本输入**
   - `SchemaCompareEndpointFormCard`（`SchemaCompareEndpointSheet.swift:175-193`）把「数据库名称」和「PostgreSQL Schema」写成纯 `TextField`，`singleTableScopeCard`（`SchemaCompareEndpointSheet.swift:77-96`）把单表范围写成纯 `TextField`。用户必须凭记忆手打两端库名、Schema 名和表名，拼错一个字符就会采集失败或误判空表。
   - **现状盘点（引擎能力其实已具备）**：
     - 已打开的工作窗口在 `AppRuntime.shared.openWorkspaces` 中已缓存 `discoveredDatabases`、Schema 与 `loadedObjectsCatalog`；
     - 未打开工作窗口的连接，`EngineClient`（`EngineClientM2.swift:138-174`）已提供 `openSession(purpose: .metadata)` → `listDatabases` / `listSchemas` / `listObjects` → `closeSession`（其中 `SessionActor` 已自带 PG 切库重连 `ensure_connected_for_database`）。
     - 唯一小缺口：`postgres/src/session.rs:568` 的 `list_objects` 在 `schema == None` 时会默认回退 `"public"`（无法一次列出整库全部用户 Schema 的表），且 `postgres/src/metadata.rs:107` 的 `list_schemas` 未返回 `has_schema_privilege(oid, 'USAGE')`。
2. **切换连接后，新连接无默认库时残留旧连接的数据库名（高危串库隐患）**
   - `SchemaCompareEndpointSheet.swift:167-173`：
     ```swift
     if let defDb = profile.defaultDatabase, !defDb.isEmpty {
         database = defDb
     }
     ```
     若用户从连接 A（默认库 `prod_sales`）切换到连接 B（未填默认库），`database` 不会清空或切换，仍保留 `prod_sales`！应无条件重置为 `profile.defaultDatabase ?? ""` 并触发重新拉取连接 B 的库列表。
3. **源端/目标端连接 Picker 未按方言过滤或分组，且缺少同连接同库无意义比较提示**
   - 源端选 MySQL 8.4 后，目标端下拉列表仍平等展示全部 PostgreSQL 17 连接，选完才在底部红字报错；
   - 若用户误选了两端完全相同的 `(connectionId, database, schema)`，弹窗不提示「两端指向同一对象，比较结果为空」，直接允许点击采集白跑两次会话。
4. **弹窗内无法一键互换源端/目标端**
   - 中间的 `arrow.right.circle.fill`（`SchemaCompareEndpointSheet.swift:36-41`）仅是静态图标。配置时若发现选反了方向，只能手动重新改选两侧连接与库名，不能在确认前一键调换。
5. **右键单表/单库进入的初始流不够安全清晰**
   - `SchemaCompareViewModel.swift:167-186`（`applyPayloadSource`）：当用户从工作区对象树右键 `orders` →「与其他环境比较…」时，代码自动挑选列表里第一个同方言的其他连接作为 `targetConnectionId`（如果连接列表里排在最前的是**生产环境**，目标端就会默选生产！）；同时窗口停留在通用空态页 `emptyOnboardingState`，既没有自动弹出 `SchemaCompareEndpointSheet` 让用户确认目标端，也没有在空态页显示当前已预聚焦单表 `orders`。
6. **PostgreSQL 整库模式 + 手输单表名存在多 Schema 歧义**
   - 当 PG 两端 Schema 留空（比较全部用户 Schema），同时在「比较范围」填入单表名 `orders` 时，若 `public.orders` 与 `billing.orders` 同时存在，当前输入框无法指定究竟比哪一个 Schema 的 `orders`。改成联动选择（选好库/Schema 后从候选表列表点选，整库模式下展示 `schema.table`）可彻底消除歧义。

---

### 1.2 Rust 核心引擎功能正确性与安全护栏缺陷

#### P0 · 阻断级缺陷（会导致生成损坏 DDL 或静默漏变更）

| 编号 | 模块与位置 | 问题描述与影响 | 整改建议 |
|---|---|---|---|
| **E-01** | `postgres/src/schema.rs:1271-1284`<br>`domain/src/compare.rs:744-764`<br>`postgres/src/normalizer.rs:790,832` | **PG 带类型转换的字面量默认值被双重加引号损坏**：PG 17 `pg_get_expr()` 返回 `'pending'::character varying`、` '{}'::jsonb` 等。`classify_pg_default` 仅判断 `starts_with('\'') && !contains('(')` 就归为 `ColumnDefaultKind::Literal`，随后 `format_column_default_clause` 因字符串不以 `'` 结尾又套了一层单引号，最终输出 `DEFAULT '''pending''::character varying'`！既损坏默认值语义，短列执行时还会直接报长度超限。 | 修正 `classify_pg_default`：仅当完整值满足 `is_safely_single_quoted(trimmed)`（无尾部 `::type`）或为纯数字/布尔时才归为 `Literal`，含 `::type` cast 的统一归为 `Expression`（`PostgresNormalizer` 已有 `strip_pg_literal_cast` 可正确折叠）；补充实库 PG 17 带字符串/JSONB/日期默认值的回归用例。 |
| **E-02** | `postgres/src/normalizer.rs:413-466, 800-858` | **PG 列 `COLLATE` 与 `IDENTITY` 变更静默生成 0 条 SQL**：`compare.rs:845-935` 已将 PG 列排序规则变化（`charset_or_collation_changed`）和自增身份变化（`extra_changed`：`ALWAYS` ↔ `BY DEFAULT` / 增删 Identity）生成 `AlterColumn` / `RenameColumn` 差异项，但 `PostgresMigrationEmitter` 解构时直接 `..` 忽略了这两个字段，用户勾选后迁移 SQL 中**完全不出现任何语句**，形成静默丢失与无限重比循环。 | 在 `emit_pg_alter_column_steps` 中补全：① `charset_or_collation_changed` 发射 `ALTER COLUMN ... TYPE <type> COLLATE "<collation>"`；② `extra_changed` 按变化发射 `ADD GENERATED ... AS IDENTITY` / `SET GENERATED ALWAYS\|BY DEFAULT` / `DROP IDENTITY IF EXISTS`（无法安全转换的组合显式入 `UnsupportedOrUncovered`）。 |

#### P1 · 高危缺陷（漏检差异、误删/误建、DDL 执行失败或违背安全不落盘契约）

| 编号 | 模块与位置 | 问题描述与影响 | 整改建议 |
|---|---|---|---|
| **E-03** | `postgres/src/schema.rs:284-294, 917-927` | **PG 索引 `DESC NULLS LAST` 捕获丢失**：`indoption` 位 `0x0002` 为 `1` 表示 `NULLS FIRST`，为 `0` 表示 `NULLS LAST`。当前代码把 `0` 写成 `None`，经规范化后与默认 `DESC NULLS FIRST` 混同，导致 `DESC NULLS LAST` 差异永远检测不到，新建索引也丢失 `NULLS LAST`。 | 单表与批量采集均改为显式填充 `Some(if (opt & 2) != 0 { "FIRST" } else { "LAST" }.to_owned())`，再交由 `PostgresNormalizer` 按方向折叠默认排序。 |
| **E-04** | `postgres/src/schema.rs:724, 742, 767-790` | **PG 分区子表（`relispartition = true`）被当成普通表纳入比较**：批量查询按 `relkind = 'r'` 收集普通表但未过滤 `c.relispartition`。分区父表（`'p'`）进了未覆盖清单，各月/各日分区子表却进了主差异树，导致不同环境分区切片不同时产生满屏误报 `CREATE TABLE` / `DROP TABLE`。 | 批量查询增加 `c.relispartition`，将 `relispartition == true` 统一归入 `uncovered_items(category="partition_child")`。 |
| **E-05** | `postgres/src/schema.rs:795,807,1091-1174`<br>`mysql/src/schema.rs:885-982,1106-1123` | **批量采集错误处理违背 `blueprint.md §4.2`**：① PG 对 `pg_extension`/`pg_proc`/外键/`CHECK`/触发器/`pg_policy` 全部使用 `if let Ok(...)` 或 `.unwrap_or_default()`，既不记录 `permission_gaps`，遇到中途断网也吞错返回残缺快照；② MySQL `record_mysql_catalog_gap` 捕获全部 `mysql_async::Error`（含 `Error::Io` 断网），把网络故障伪装成权限缺口。 | 仅对明确权限拒绝错误码（MySQL `1044`/`1142`/`1227`；PG SQLSTATE `42501`）写入 `permission_gaps` 与 `uncovered_items`；其余网络/协议/超时错误一律立即向上返回 `Err`，绝不交付残缺快照。 |
| **E-06** | `mysql/src/normalizer.rs:631-653, 694-744`<br>`postgres/src/normalizer.rs:766-797` | **`CreateTable` 静默丢失生成列与 MySQL `INVISIBLE` 索引**：新建表含 `GENERATED ALWAYS AS (...) STORED/VIRTUAL` 列时，双端列格式化函数忽略生成列表达式，将其静默降级为普通可写列；MySQL 内联建表索引也漏写 `INVISIBLE`（而独立 `ADD INDEX` 有写），建表后立即出现二次差异。 | 在 `format_mysql_column_def` / `format_pg_column_def` 补齐生成列子句（或在 1.0 明确不支持建表含生成列并将其提升至未覆盖告警）；在 `emit_mysql_create_table_sql` 补齐 `INVISIBLE`。 |
| **E-07** | `runtime/src/schema/migration.rs:647-662`<br>`{mysql,postgres}/src/normalizer.rs` | **`ModifyIndex` 存在阶段错序隐患且对注释/可见性变更做全量重建**：① 仅改索引注释（已标为 `MetadataOnly` + `Low`）或 MySQL 仅切 `VISIBLE/INVISIBLE` 时，仍发射 `DROP INDEX` + `CREATE INDEX` 造成大表锁表重建；② `ModifyIndex` 整步排在 Phase 7（`AlterColumn` 之后），当 MySQL 将索引列从 `VARCHAR(64)` 改为 `TEXT` 并同时改索引加前缀 `col(32)` 时，Phase 5 的 `MODIFY COLUMN` 会在旧索引删除前直接报 `ERROR 1170`。 | ① PG 仅注释变更发射 `COMMENT ON INDEX`、MySQL 仅可见性变更发射 `ALTER TABLE ... ALTER INDEX ... VISIBLE\|INVISIBLE`；② 需要删建的 `ModifyIndex` 拆分为 Phase 2（`DropIndex`）与 Phase 7（`AddIndex`）两步以保证列修改安全通过。 |
| **E-08** | `runtime/src/lib.rs:1359-1362, 1426-1430`<br>`runtime/src/storage/m5.rs`<br>`SchemaCompareViewModel+Planning.swift:199` | **SQLite `change_plans` 勾选即膨胀 + 落盘标志 Bug + 跨护栏快照落盘漏网**：① M5 缺少无状态 `preview_migration_plan`，UI 每次勾选/取消/筛选都调 `prepareMigrationPlan` 往 SQLite 写入完整计划（内含两份完整 SQL 文本）且无清理策略；② `save_migration_plan` 在 `plan.persisted_to_local_store = true` 之前执行，反序列化恒为 `false`；③ `capture_database_schema_snapshot_direct` 只看单端 `safety_profile`，在 `Standard ↔ Protected` 比较中仍会把 `Standard` 侧快照落盘 SQLite，违背 `plan-m5.md §3.4.3`「任一端为 Protected/ReadOnlyGuard 禁止自动落盘」红线。 | ① 参照 T03/T04 拆分无状态 `preview_migration_plan`（交互实时刷新用）与显式固化/导出时的 `prepare_migration_plan`，并在 `storage/m5.rs` 增加基于 `V005` 索引的容量上限清理；② 先置 `persisted_to_local_store = true` 再保存；③ `capture_database_schema_snapshot` 增加 `persist_snapshot: bool`（或由调用方传入双端护栏判定），只要任一端非 `Standard` 则两端均禁止落盘。 |
| **E-09** | `runtime/src/storage/mod.rs:977-1020, 1129-1145` | **SQLite 升级前备份未执行 WAL Checkpoint**：`open_and_migrate_db` 打开 WAL 后直接 `fs::copy` 拷贝主库文件，未先执行 `PRAGMA wal_checkpoint(TRUNCATE)`。若旧版本异常退出留有未刷盘 `-wal`，备份文件将缺失最新提交页。 | 拷贝前先执行 `PRAGMA wal_checkpoint(TRUNCATE)`（或改用 `rusqlite::backup::Backup` API 做一致性热备）。 |

#### P2 · 中危缺陷与引擎侧体验增强

| 编号 | 位置 | 问题描述与优化建议 |
|---|---|---|
| **E-10** | `{mysql,postgres}/src/normalizer.rs` | **`RenameColumn` 附带定义变更时漏生成数据预检**：当 `also_alters_definition == true`（如改名同时收紧 `NOT NULL` 或缩窄长度）时，当前只生成“列存在性”预检，漏生成 `null_rows` / `char_overflow` 预检，建议复用 `AlterColumn` 预检规则。 |
| **E-11** | `runtime/src/schema/compare.rs:1244-1261` | **高风险类型缩窄覆盖不全**：`text → varchar(64)`（`text` 无 `char_max_length`）、`bigint → int`、`bigint unsigned → bigint`、`decimal(18,4) → decimal(10,2)`、`datetime(6) → datetime` 当前仅评为 `Medium` 且无溢出预检，应纳入 `High` 风险并补齐截断/溢出预检查询。 |
| **E-12** | `runtime/src/schema/compare.rs:1239`<br>`postgres/src/normalizer.rs:860-954` | **PG 索引 `tablespace` 差异死循环 & 缺失目标 Schema 建库**：`tablespace` 参与比较但不发射 `TABLESPACE` 子句；整库模式下若源端存在目标端没有的新 Schema，直接发 `CREATE TABLE "billing"."invoices"` 会失败，应前置 `CREATE SCHEMA IF NOT EXISTS "billing";`。 |
| **E-13** | `postgres/src/normalizer.rs:975-1057`<br>`postgres/src/schema.rs:885`<br>`mysql/src/normalizer.rs:708-725, 1022-1095` | **规范化边角精度打磨**：① PG `strip_pg_schema_prefix` 会误剥离字符串字面量内的 `public.`（如 `'public.example.com'`）；② PG `strip_pg_literal_cast` 漏处理数字 cast（`0::bigint`）；③ PG 可空列 `None` vs `DEFAULT NULL` 报假差异；④ PG `PRIMARY KEY (...) INCLUDE (...)` 应截断 `&indkey[..indnkeyatts]`；⑤ MySQL `normalize_mysql_type` 不应把 `ENUM('Active')` 选项值强制小写，并规范化 `decimal(10)` → `decimal(10,0)`；⑥ MySQL `format_mysql_column_def` 对继承表默认字符集的列无需重复吐出冗余 `CHARACTER SET ... COLLATE ...`。 |
| **E-14** | `domain/src/compare.rs:640-666, 790` | **候选改名评分优化 & MariaDB 守卫**：① `score_rename_pair` 目前完全不看列名相似度，同表同时增删多个 `varchar` 列易错配，建议引入 token/后缀/编辑距离加权（如 `customer_phone` ↔ `buyer_phone` 共享 `_phone`）；② `parse_dialect_major_minor` 显式拒绝含 `"mariadb"`（不区分大小写）的版本串。 |
| **E-15** | `ffi/src/lib.rs:1126-1135`<br>`runtime/src/schema/migration.rs:582-607` | **导出端配置修订复核与目录包原子性**：① `export_migration_bundle` 对 `OnlineProfiles` 计划应复核 `config_revision` 未漂移；② `DirectoryBundle` 建议先在同级临时目录写齐 3 个文件再整体原子落位，避免写到第 2/3 个文件磁盘满留下半成品目录。 |

---

### 1.3 Swift 业务逻辑与契约闭环缺陷

1. **【P1 计数 Bug】`selectionStats.unhandledOrUncovered` 在“拆分为独立增列 + 删列”后计算错误**
   - 位置：[SchemaCompareViewModel+Planning.swift:17-40](../apps/macos/Packages/TableRayApp/Sources/TableRayApp/SchemaCompare/SchemaCompareViewModel+Planning.swift#L17-L40)。
   - 原因：`separateDropAndAdd` 产生的 `separateAddDiffItemId` / `separateDropDiffItemId` 并不在 `diff.allItems` 中，代码却把它们的选中数累加进了 `added` / `deleted`，然后用 `diff.allItems.count - (added + modified + deleted)` 反推未勾选数！结果不仅多扣了标准项，还漏算了未勾选的 `separateDropDiffItemId`，导致底栏“未处理/未覆盖 N 项”与右下角 `plan.unselectedItems` 统计不一致。
   - **修复**：直接以 `plan` 为单一真源（`plan.unselectedItems.count + plan.unresolvedRenames.count + plan.uncoveredItems.count + plan.permissionGaps.count`），或把标准项与拆分的改名子项分开计数。
2. **【P1 安全与单源违例】「仅导出预检」绕过 Rust 引擎直接由 Swift 拼装并普通落盘**
   - 位置：[EngineModelsM5Plan.swift:145-156](../apps/macos/Packages/TableRayApp/Sources/TableRayApp/Services/EngineModelsM5Plan.swift#L145-L156) & [SchemaCompareViewModel+Capture.swift:115-128](../apps/macos/Packages/TableRayApp/Sources/TableRayApp/SchemaCompare/SchemaCompareViewModel+Capture.swift#L115-L128)。
   - 问题：Swift 重复实现了预检 SQL 拼装（与 Rust `render_prechecks_sql` 相比丢失了严重级别标注和 MySQL `USE` 提示），且用 `String.write(to:atomically:)` 直接写盘，未走 Rust 引擎的 `0600` 权限 + `fsync` 原子落盘契约（`rust-engine.md`）。
   - **修复**：在 FFI 增加 `MigrationBundleMode::PrechecksOnly`（并在 `FfiMigrationPlan` 暴露 `rendered_prechecks_sql`），统一由 Rust 原子导出。
3. **【P1】连接被删除后未触发快照过期拦截**
   - 位置：[SchemaCompareViewModel.swift:212-222](../apps/macos/Packages/TableRayApp/Sources/TableRayApp/SchemaCompare/SchemaCompareViewModel.swift#L212-L222)。
   - 问题：`checkConfigRevisionStaleness()` 使用 `if let liveDesired = latestProfiles.first(...)`，若源端或目标端连接配置在连接中心被删除，`liveDesired` 为 `nil`，条件跳过，快照反而显示未过期且仍允许导出。
   - **修复**：若 `OnlineProfiles` 模式下原连接在 `latestProfiles` 中已不存在，同样置 `isConfigStale = true` 并给出明确提示。
4. **【P2】`M5-09` 的 `AppMotion` 未在全站生效，且比较窗口缺少核心键盘交互**
   - 全局检索确认 `AppMotion.swift` 仅在 `SchemaCompareView.swift:102` 被调用 1 次，而 `ConnectionCenterSidebarView.swift:160`、`WelcomeView.swift:104` 仍使用裸 `.animation(.easeOut(duration: 0.12), ...)`，未响应系统「减少动态效果」。
   - `SchemaCompareView` 未提供方向键 `↑`/`↓` 遍历差异树、`Space` 勾选当前项、`Esc` 逐层退出（清空搜索 → 关闭弹窗）等 `DESIGN.md §6` 要求的键盘优先闭环。

---

## 第二部分：UI 界面、排版与设计系统一致性审查

### 2.1 专项剖析：`SchemaCompareEndpointSheet`（对照实机截图）

对照用户提供的实机截图与 [SchemaCompareEndpointSheet.swift](../apps/macos/Packages/TableRayApp/Sources/TableRayApp/SchemaCompare/SchemaCompareEndpointSheet.swift) 源码，该弹窗存在 **7 处肉眼可见的明显 UI/风格问题**：

| 序号 | 问题定位（截图现象 + 源码行号） | 违背规范 / 视觉缺陷分析 | 整改建议 |
|---|---|---|---|
| **U-01** | **未复用全站统一弹窗骨架**（`SchemaCompareEndpointSheet.swift:15-75` & `219-280`） | 全站 `CreateTableSheet`、`ExportSheetView`、`ImportWizardSheet`、`TaskCenterView`、`VerificationProbeSheet` 均已统一基于 `AppModalSheetScaffold`（顶部 `subtleSurface` 粘性图标标题栏 + `windowBackground` 滚动体 + 底部 `subtleSurface` 粘性操作栏）与 `AppFormGroupCard` / `AppInlineCallout`。而 `SchemaCompareEndpointSheet` 与 `SchemaCompareCredentialSheet` 均手写裸 `VStack`：浅色模式下 `elevatedCardSurface`（纯白）直接盖在纯白弹窗底板上，卡片层次坍塌；顶部无图标与底纹区分；且无 `ScrollView`，两端均为 PG 17 展开 Schema 栏 + 报错栏时容易高度失控。 | 全部迁入 `AppModalSheetScaffold`（标题栏配 `arrow.left.arrow.right.square` 图标 + 简明副标题），内部分组采用 `AppFormGroupCard`（或带 `windowBackground` 底布的清晰 L2 卡片），方言不匹配/同库提示统一使用 `AppInlineCallout`。 |
| **U-02** | **连接下拉 `Picker` 宽度短缺、与输入框右缘严重错位**（`SchemaCompareEndpointSheet.swift:159-166`） | 截图中 `mysql test (MySQL 8.4)` 和 `yantoo (MySQL 8.4)` 两个下拉框只占卡片约 65% 宽度，右侧空出一大截，与正下方 100% 撑满卡片的 `数据库名称` 输入框视觉割裂、显得松散廉价。根因是 macOS SwiftUI 默认菜单 `Picker` 按文本固有宽度收紧，代码中未设置 `.frame(maxWidth: .infinity)` / 撑满样式。 | 给连接、数据库、Schema、单表选择器统一撑满宽度（`.frame(maxWidth: .infinity)` 或封装全宽下拉按钮组件），保证卡片内所有控件左右边缘严格垂直对齐。 |
| **U-03** | **底部按钮排布违背 macOS HIG 与全站一致性**（`SchemaCompareEndpointSheet.swift:55-68` & `267-276`） | 截图中「取消」贴在最左侧、「采集快照并开始比较」贴在最右侧，中间拉出 480pt 空白。这既不符合 macOS 对话框标准习惯（取消与主操作右侧并排，取消在左、主动作在右），也与同仓 `ExportSheetView`、`CreateTableSheet`、`ImportWizardSheet`、`PastePreviewSheet`、`CellEditSheet` 的右侧成组按钮规范相悖。 | 迁入 `AppModalSheetScaffold` 的 `footerTrailing`，将「取消」与主操作按钮右侧相邻排布（间距 `8 pt`）；`footerLeading` 仅放置轻量只读状态提示（如 `1.0 PlanOnly · 仅只读采集`）。 |
| **U-04** | **主操作按钮失焦灰显与箭头高亮色反差失衡**（`SchemaCompareEndpointSheet.swift:38, 59-67`） | 截图中，窗体非激活态下 `采集快照并开始比较`（`.borderedProminent`）退化为与 `取消` 完全同色同样式的浅灰底黑字，视觉上完全分不清哪个是主按钮；反观中间不可点的装饰图标 `arrow.right.circle.fill` 却始终保持高饱和蓝色，抢占了视觉焦点。 | ① 中间箭头改为轻量次级图标/可点击互换胶囊按钮（避免抢走主 CTA 权重）；② 主操作按钮配明确的图标与语义文案（如 `采集快照并比较`），在窗口激活态保持清晰主权重，同时确保不可点击原因以 `footerLeading` 提示说明，而非让用户猜测为什么按钮是灰的。 |
| **U-05** | **目标端卡片强制橙色边框/标题与环境语义色冲突**（`SchemaCompareEndpointSheet.swift:146, 202` & `SchemaCompareHeaderBar.swift:235, 264`） | 截图中右侧目标端连接是「开发（蓝色圆点）」，但卡片标题 `准备修改（目标端）` 却是橙字、外框也是橙色——而 TableRay 中橙色同时代表 `预发 (Staging)` 与 `Protected` 警示，蓝徽标配橙边框既显脏又产生语义混淆；且一旦目标端真的是「生产（红色）」，硬编码橙框反而弱化了生产红色警示！ | 移除硬编码 `warningAccent` / `bannerWarningBorder`：卡片标题统一使用 `primaryText` + 轻量角色标签（`源端 · 期望结构` / `目标端 · 生成迁移脚本`）；边框按已选目标连接的真实环境色微弱映射（`environmentTintBorder(for: target.environmentTag.tone)`，未选时用 `borderSubtle`），仅当目标为 `Protected`/`Prod` 时额外升级警示态。 |
| **U-06** | **「比较范围」卡片视觉过重且缺乏模式切换感**（`SchemaCompareEndpointSheet.swift:77-96`） | 把一个可选的单表输入框单独做成了横跨 680pt 全宽的厚重卡片，且没有「整库 / Schema」与「仅比较单表」的显式分段切换，用户第一眼要读完整句占位符才知道留空才是整库。 | 改为紧凑模式切换：`比较范围` 分段控制（`整库 / 选定 Schema` \| `指定单表`），默认选中整库时不展示多余输入框（渐进展示，契合 `DESIGN.md §4.2`）；切换为「指定单表」后再展开带搜索过滤的下拉表选择器。 |
| **U-07** | **纯手输缺少连接加载态、凭据缺失内联入口与同构校验反馈** | 在弹窗内换选未开窗连接时，用户完全不知道是否已缓存密码、能否连通、库名是否拼对，只能点「采集快照」关闭弹窗后再弹窗报错或再弹凭据 Sheet，来回折腾。 | 在每端卡片内提供异步元数据刷新指示（加载中转圈 / 需密码时行内显示「输入临时密码加载库列表」微按钮 / 离线手动输入兜底），并把方言不匹配或同库提示用 `AppInlineCallout` 统一呈现。 |

---

### 2.2 比较主工作区（`SchemaCompare/` 其余 6 个核心视图）UI 与布局审查

#### 1. 顶部方向锁定条（[SchemaCompareHeaderBar.swift](../apps/macos/Packages/TableRayApp/Sources/TableRayApp/SchemaCompare/SchemaCompareHeaderBar.swift)）
- **【P1 · 主动作冲突与重复按钮】**：
  - `SchemaCompareHeaderBar.swift:95-118` 中，「开始比较 / 重新采集」始终使用 `.borderedProminent`；而一旦结果已出来，页面唯一主动作应是底栏的「导出迁移 SQL…」（`DESIGN.md §4.1` & `§5.1`），顶栏「重新采集」应降级为次级 `.bordered` 按钮。
  - 更严重的是，窄窗（`< 1120 pt`）下 `SchemaCompareHeaderBar` 又渲染了一个 `.borderedProminent` 的「导出」按钮（`line 107-118`），此时顶栏同时出现**两个并排的蓝色主按钮**（「重新采集」+「导出」），而且底栏 `SchemaCompareFooterBar` 的「导出迁移 SQL…」同时还在屏幕上，造成**一屏两个导出按钮 + 两个顶部主按钮**！
- **【P1 · 安全护栏双横幅重复堆叠】**：
  - 当任一端为 `Protected` / `ReadOnlyGuard` 时，`HeaderBar` 常驻渲染 `safetyGuardBanner`（`line 17-19`），采集成功后 `SchemaCompareViewModel+Capture.swift:83-88` 又写入几乎一字不差的 `statusBanner`，导致顶部连续堆叠两条同义横幅浪费 ~60pt 垂直空间；且 `safetyGuardBanner` 用蓝底（`bannerInfoSurface`）配橙盾牌（`warningAccent`），语义色彩不统一。
- **【P1 · `1024×700` 窄窗拥挤截断风险】**：
  - `directionLockRow`（`line 31-72`）在一行 `HStack` 里塞了 5～6 块元素（源端卡 + 反转钮 + 目标端卡 + 配置钮 + 采集钮 + 窄窗导出钮），当两端均带 `EnvironmentBadge` + `受保护` 护栏胶囊 + 常规库名（如 `M5 MySQL 测试·受保护 · t05_test`）时，1024pt 宽度必然严重截断连接名或库名。
- **【P2 · 端点卡片交互不可感知】**：
  - `SchemaCompareEndpointHeaderCard`（`line 266`）使用 `.onTapGesture` 而非 `Button`，没有 hover 态、无法 Tab 键盘聚焦，VoiceOver 也不会播报其为可点击按钮。

#### 2. 顶部筛选条（[SchemaCompareFilterBar.swift](../apps/macos/Packages/TableRayApp/Sources/TableRayApp/SchemaCompare/SchemaCompareFilterBar.swift)）
- **【P1 · 窄窗下后置筛选芯片被静默裁切】**：`filterChipStrip` 包在 `ScrollView(.horizontal, showsIndicators: false)` 内，与搜索框、勾选框、「展开整库/Schema」按钮挤在同一行。在 `1024×700` 单表模式下，左侧芯片条会被压缩，最关键的「候选改名」「未覆盖」芯片直接滚出视野且**无滚动指示器或渐隐遮罩提示**。建议窄窗下将筛选栏拆为两行紧凑带，或将「隐藏仅元数据」「展开整库」收敛到紧凑菜单/第二行。
- **【P2 · 搜索框底色未与全站对齐】**：`searchBox`（`line 99`）使用 `SemanticTokens.controlSurface` 且无聚焦描边，而工作区侧栏搜索框（`WorkspaceSidebarView.swift:150`）使用 `SemanticTokens.textBackground` + 细描边，视觉风格不统一。

#### 3. 左侧差异树（[SchemaCompareDiffTreeView.swift](../apps/macos/Packages/TableRayApp/Sources/TableRayApp/SchemaCompare/SchemaCompareDiffTreeView.swift) & [SchemaCompareDiffItemRow.swift](../apps/macos/Packages/TableRayApp/Sources/TableRayApp/SchemaCompare/SchemaCompareDiffItemRow.swift)）
- **【P1 · VoiceOver 合并吞掉复选框交互】**：`SchemaCompareDiffItemRow.swift:56-65` 对包含「复选框按钮 + 行聚焦按钮」的整行套了 `.accessibilityElement(children: .combine)`，导致 VoiceOver 无法独立聚焦并勾选/取消复选框（必须补充 `.accessibilityAction(named: ...)` 或仅合并文本区、保留复选框独立可操作）。
- **【P1 · 表级分组不可折叠、无半选态且错位】**：
  - `SchemaCompareTableGroupCard` 不支持折叠/展开，面对几十上百张表的大库时导航效率极低；
  - 父复选框仅有全选/未选两态，部分勾选时仍显示空框（缺 `minus.square.fill` 半选态）；
  - 当某张表只有删除项或中高风险项（`lowRiskEligible.isEmpty`）时，父复选框直接消失（`line 248`），导致该表表名向左缩进约 19pt，与兄弟表卡片竖向错位（应保留禁用态复选框或固定等宽占位并附 tooltip 说明原因）。
- **【P2 · 行底色过重且长摘要缺 Tooltip】**：每条未选行默认全宽铺满 `diffAddedSurface`/`diffModifiedSurface`/`diffRemovedSurface`，在卡片内多行叠加后观感偏花且削弱了激活行选中态对比度；建议改为「左侧 3pt 语义色条 + 透明/极轻悬停底 + 语义徽标」，与 `DESIGN.md §4.2` 表格草稿视觉语言保持统一；同时给 `.lineLimit(1)` 的 `item.summary` 补上 `.help(item.summary)`。

#### 4. 右上详情与候选改名裁决区（[SchemaCompareDetailTopView.swift](../apps/macos/Packages/TableRayApp/Sources/TableRayApp/SchemaCompare/SchemaCompareDetailTopView.swift)）
- **【P0 级安全认知问题 · 候选改名裁决卡左右端方向颠倒！】**：
  - 顶部方向条：`左 = 期望结构（源端）` → `右 = 准备修改（目标端）`；
  - 常规差异详情卡（`SchemaCompareDiffDetailCard:123-134`）：`左 = 期望结构（源端定义）`，`右 = 目标端当前定义（准备修改）`；
  - **候选改名裁决卡（`SchemaCompareRenameCardView:165-177`）**：却把 `目标端旧列` 放在**左边**、把 `期望端新列` 放在**右边**！同一窗口上下两套相反的左右空间映射，极易在 `R4` 与 5 人内测中引发“到底哪一端是目标库”的致命误判！必须统一全窗口空间方位（**左始终为期望结构/源端，右始终为准备修改/目标端**，或采用纵向「目标端当前 `old_col` → 期望改名为 `new_col`」语义流并显式标明目标环境徽标）。
- **【P1 · “不存在”占位文案错用红/绿语义底色】**：
  - `SchemaCompareDiffDetailCard:123-134` 把左侧固定染绿（`diffAddedSurface`）、右侧固定染红（`diffRemovedSurface`）。结果看一条「删除列」差异时，左侧写着 `（期望端不存在此对象）` 却配着绿色新增底色；看一条「新增列」时，右侧写着 `（目标端当前不存在此对象）` 却配着红色删除底色，语义倒挂！不存在一侧应使用中性 `subtleSurface` + `tertiaryText` 斜体/弱化提示。
- **【P2 · 三选一裁决按钮在窄栏易挤压 & 缺少属性级高亮 Diff】**：
  - `decisionButtons`（`line 221-241`）把 3 张含标题+副标题的卡片横排在单个 `HStack` 中，在右侧分栏较窄（约 560pt）或窄窗切页时文字极易多行折断，建议改用自适应布局或紧凑单选列表；
  - 双端定义框目前仅展示两段纯文本，对 `AlterColumn`（如 `varchar(64) NOT NULL` → `varchar(128) NULL`）缺少变化字段的结构化对照或差异高亮。

#### 5. 右下 SQL / 预检 / 未覆盖区（[SchemaCompareDetailBottomView.swift](../apps/macos/Packages/TableRayApp/Sources/TableRayApp/SchemaCompare/SchemaCompareDetailBottomView.swift)）
- **【P1 · 预检查询未复用单源 SQL 语法高亮，且暴露英文严重级徽标】**：
  - `prechecksTab`（`line 138-167`）中，严重级别直接输出英文 `INFO` / `WARNING` / `CRITICAL`，与全站中文界面格格不入；SQL 语句用普通 `Text(item.sql)` 渲染，违反 `DESIGN.md §3.1.3`「SQL 语法高亮全链路单源色板」规则（至少应对预检 SQL 应用与 `SqlSyntaxHighlighter` 同源的高亮 `AttributedString`）。
- **【P2 · 迁移 SQL 预览未对齐 `TableDdlPopoverView` 体验】**：
  - `migrationSqlTab`（`line 97-103`）硬编码 `fontSize: 12.5, wordWrap: false`，未读取用户设置 `AppRuntime.shared.preferences.sqlDefaultFontSize`，也缺少 `TableDdlPopoverView` 已标配的「自动换行」切换按钮。
- **【P2 · 未处理清单交互弱且空卡片占空间】**：
  - `unhandledInventoryTab` 无论有无数据都渲染 4 张大卡片（空项显示一个 `"无"`），且不能点击未勾选差异项或未裁决改名项直接跳回左侧定位处理。

#### 6. 底部 PlanOnly 操作栏（[SchemaCompareFooterBar.swift](../apps/macos/Packages/TableRayApp/Sources/TableRayApp/SchemaCompare/SchemaCompareFooterBar.swift)）
- **【P1 · 唯一主动作视觉弱化】**：
  - `导出迁移 SQL…`（`line 56-71`）是整个比较窗口的**唯一主动作**（`DESIGN.md §5.1`），但当前用 `Menu { ... } primaryAction: { ... }` 配合 `.menuStyle(.borderedButton)`，在 macOS 上渲染为普通灰边次级按钮，与左侧「复制 SQL」「仅导出预检」几乎毫无主次之分！应改用醒目的实心主按钮样式（或「主按钮 `导出迁移 SQL…` + 紧邻紧凑下拉菜单按钮选择目录包」的 Split Button 视觉组合），同时把顶栏「重新采集」降回次级样式。
- **【P1 · 窄窗截断与数字抖动】**：
  - 左侧统计文案在 `1024×700` 下极易把末尾关键的 `未处理/未覆盖 N 项` 截断成 `…`；且所有数字均未启用 `.monospacedDigit()`（违反 `DESIGN.md §3.2`）。窄窗下应收敛为紧凑摘要（如 `已选 3 · 未处理 5`，hover 展示分项明细），并移除顶栏重复的窄窗「导出」按钮。

---

## 第三部分：整改方案设计与分批落地路线图

### 3.1 重点方案一：重构 `SchemaCompareEndpointSheet`（下拉联动选择 + 全站弹窗统一风格）

#### 目标交互流与布局草图（基于 `AppModalSheetScaffold`）

```text
┌──────────────────────────────────────────────────────────────────────────┐
│ [⇄] 配置跨环境结构比较双端                          PlanOnly · 仅只读采集 │  <- subtleSurface 粘性顶栏
│     左侧为期望结构（源端），右侧为准备修改（目标端），绝不跨环境直接写入   │
├──────────────────────────────────────────────────────────────────────────┤
│  ┌─ 源端 · 期望结构 ─────────── [◆ 测试] ─┐       ┌─ 目标端 · 准备修改 ────────── [● 开发] ─┐
│  │ 连接   [ mysql test (MySQL 8.4)     ▾ ]│       │ 连接   [ yantoo (MySQL 8.4)         ▾ ]│
│  │ 数据库 [ t05_test                   ▾ ]│  [⇄]  │ 数据库 [ yantoo_ir                  ▾ ]│
│  │ (PG)   [ 全部用户 Schema（整库）    ▾ ]│ 互换  │ (PG)   [ 全部用户 Schema（整库）    ▾ ]│
│  │        ↻ 刷新列表 · 需密码时行内录入    │       │        ↻ 刷新列表 · 仅展示同方言连接   │
│  └────────────────────────────────────────┘       └────────────────────────────────────────┘
│                                                                                             │
│  ┌─ 比较范围 ──────────────────────────────────── [ (● 整库 / 选定 Schema) | (○ 指定单表) ] ┐
│  │ (仅选“指定单表”时展开) 目标表  [ 筛选或选择表名（合并源/目标端表清单）               ▾ ] │
│  └──────────────────────────────────────────────────────────────────────────────────────────┘
│  [AppInlineCallout: 仅在两端相同/缺密码/方言不匹配时按需展示]                                 │
├──────────────────────────────────────────────────────────────────────────┤
│  1.0 仅生成并导出迁移 SQL，绝不跨环境直写              [ 取消 ]  [ 采集快照并开始比较 ] │  <- subtleSurface 粘性底栏
└──────────────────────────────────────────────────────────────────────────┘
```

#### 技术实现要点（低侵入、渐进增强）
1. **元数据发现三级策略**：
   - **L1（零耗时缓存）**：若选中连接已在 `AppRuntime.shared.openWorkspaces` 打开，直接读取其已加载的 `discoveredDatabases` / Schema / 表清单；
   - **L2（短期无窗 `Metadata` 探测）**：未打开时，在后台静默使用 Keychain 凭据调用轻量引擎接口（推荐新增 `list_profile_databases` / `list_profile_schemas` / `list_profile_tables`，直接复用 Profile 配置并在握手后立即 `zeroize`；PG `schema == None` 一次查齐全部有 `USAGE` 权限的非系统 Schema 表）；
   - **L3（缺密/离线兜底）**：若该连接无 Keychain 密码，不强行弹窗打断，而是在该端卡片显示「需要密码以加载列表 → 输入临时密码」行内动作，并允许用户切换「手动输入名称」兜底，绝不阻塞使用。
2. **联动与护栏细节**：
   - 切换连接时无条件重置旧 `database` / `schema`（带入新连接 `defaultDatabase ?? ""`，无则清空），并取消在途旧探测任务；
   - 中间箭头改为可点击的 `[⇄]` 互换按钮，互换两端连接、库名、Schema 及已缓存的列表；
   - 源端确定方言后，目标端 Picker 对异构方言连接置灰/分组标示不可选，同时允许同连接跨库/跨 Schema 比较，仅在 `(connectionId, database, schema)` 三元组完全一致时弹出 `AppInlineCallout` 警示；
   - 从对象树右键单表/单库唤起时：预填源端 + 预聚焦表名，若目标端尚未由用户确认，**自动打开 `SchemaCompareEndpointSheet`**，且默认不自动预选 `Protected`/`Prod` 连接作为目标端。

---

### 3.2 分批整改路线图（建议优先顺序）

#### 第一批：P0 阻断级修复（必须先修，直接决定正确性与安全认知）
1. **修复 PG 默认值双重加引号损坏（`E-01`）**：修 `postgres/src/schema.rs` `classify_pg_default` 并补充实库带 `'literal'::type` 默认值的双库回归用例。
2. **修复 PG `COLLATE` & `IDENTITY` 零 SQL 空转（`E-02`）**：补全 `postgres/src/normalizer.rs` 的发射逻辑与单测。
3. **修正 `SchemaCompareRenameCardView` 左右方位颠倒（`U-Detail-1`）**：统一全窗口「左 = 期望结构（源端），右 = 准备修改（目标端）」，消除 `R4` 与 5 人内测的最大认知陷阱。

#### 第二批：P1 核心体验重构与引擎/存储安全收口（`M5-12` 人工验收前必做）
4. **重构 `SchemaCompareEndpointSheet` 与 `SchemaCompareCredentialSheet`**：
   - 迁入 `AppModalSheetScaffold` + `AppFormGroupCard` + `AppInlineCallout`；
   - 引擎侧新增轻量 `list_profile_{databases,schemas,tables}`（或封装短期 `Metadata` 探测服务），把库名、PG Schema、单表名升级为**联动下拉选择 + 搜索过滤 + 手输兜底**；
   - 修复 `Picker` 全宽对齐、底部按钮右对齐、目标卡片去硬编码橙框、可点击双端互换、切换连接清空旧库名、右键进入自动弹窗确认目标端。
5. **修复比较主工作区关键 UI 与状态机缺陷**：
   - 统一主动作层级：底栏「导出迁移 SQL…」升级为唯一显眼主按钮（Split Button），顶栏「重新采集」降为 `.bordered`，删除顶栏重复的窄窗「导出」按钮；
   - 消除 `Protected`/`ReadOnlyGuard` 双横幅重复堆叠，统一护栏横幅色彩语义；
   - 修复 `selectionStats.unhandledOrUncovered` 计数 Bug、已删连接过期检测、缺失端红绿底色倒挂、预检英文徽标与 SQL 高亮；
   - `SchemaCompareDiffItemRow` 修复 VoiceOver `.combine` 吞复选框问题；表组支持折叠、半选态与固定列对齐；窄窗（`1024×700`）优化 Header/Filter/Footer 防止裁切并全量补齐 `.monospacedDigit()`。
6. **修复 Rust 引擎 P1 正确性与存储安全缺陷**：
   - PG `DESC NULLS LAST` 捕获修复（`E-03`）、PG `relispartition = true` 过滤（`E-04`）、MySQL/PG 区分断网与权限拒绝（`E-05`）；
   - `CreateTable` 保留生成列与 MySQL `INVISIBLE` 索引（`E-06`）；
   - `ModifyIndex` 拆分 Phase 2 + Phase 7，并对索引注释/MySQL 可见性发射无重建 DDL（`E-07`）；
   - 拆分无状态 `preview_migration_plan`、修正 `persisted_to_local_store` 落盘次序、补齐跨护栏 `Standard ↔ Protected` 双端禁止落盘快照（`E-08`）；
   - SQLite 升级前增加 `PRAGMA wal_checkpoint(TRUNCATE)`（`E-09`）；
   - FFI 暴露 `PrechecksOnly` 原子导出与 `rendered_prechecks_sql`，删除 Swift 重复拼装与非 `0600` 直写，并在 `export_migration_bundle` 复核 `config_revision`。

#### 第三批：P2 体验打磨与全站可访问性收口（进入 M6 前完成）
7. **引擎精度与智能优化**：`RenameColumn` 附带修改补全预检（`E-10`）、高风险类型缩窄覆盖 `text→varchar`/整数/小数精度（`E-11`）、PG `tablespace` 与 `CREATE SCHEMA IF NOT EXISTS`（`E-12`）、双引擎规范化边角（`E-13`）、候选改名列名相似度评分与 MariaDB 版本拒绝（`E-14`）、目录包临时目录整包原子落盘（`E-15`）。
8. **桌面交互与可访问性收口**：
   - `ReadOnlySqlCodeView` 读取 `preferences.sqlDefaultFontSize` 并补「自动换行」开关；
   - `SchemaCompareView` 补齐 `↑`/`↓`/`Space`/`Esc` 键盘导航、未处理清单点击跳转定位与结构化字段差异高亮；
   - 全站排查 `ConnectionCenterSidebarView`、`WelcomeView` 等残余裸 `.animation`，统一经 `AppMotion` 响应系统「减少动态效果」。
9. **扩充双库自动化回归矩阵**：在 `m5_t05_compare.rs` 与 `fixtures/m5/` 增补 PG `'literal'::type` 默认值、`COLLATE`/`IDENTITY`、`DESC NULLS LAST`、分区子表、生成列建表、无权账号实库负向测试，复跑 `./scripts/check.sh` 与 `./scripts/test-dbs.sh --all` 全绿后，再正式开展 `M5-12` `R4` 视觉评审与 5 人安全理解内测。

---

## 第四部分：整改执行记录与实测验证（2027-01-01）

本轮已按上述 P0 / P1 / P2 方案完成核心引擎、FFI 与 macOS 壳层整改，关键落地项与实测证据汇总如下：

### 4.1 整改项落地状态

| 批次 | 编号 / 范围 | 落地状态 | 核心改动文件 |
|---|---|---|---|
| **P0** | `E-01` PG `'literal'::type` 默认值双引号损坏 | **已修复 + 单测** | `engine/crates/postgres/src/schema.rs`、`engine/crates/domain/src/compare.rs` |
| **P0** | `E-02` PG `COLLATE`/`IDENTITY` 零 SQL 空转 | **已修复 + 单测** | `engine/crates/postgres/src/normalizer.rs` |
| **P0** | 候选改名裁决卡左右方向倒置（左源右目标统一） | **已修复** | `SchemaCompareDetailTopView.swift` |
| **P1** | 双端配置库 / PG Schema / 单表改为 3 级联动下拉选择 + 弹窗重构 | **已修复 + 单测** | `engine/crates/runtime/src/lib.rs`、`engine/crates/ffi/src/lib.rs`、`EngineClientM5.swift`、`SchemaCompareDiscoveryModels.swift`、`SchemaCompareViewModel+Discovery.swift`、`SchemaCompareEndpointFormCard.swift`、`SchemaCompareEndpointSheet.swift`、`SchemaCompareCredentialSheet.swift` |
| **P1** | `E-03`～`E-09` 引擎与存储安全修复（`DESC NULLS LAST`、分区子表过滤、断网与权限缺口分离、`CreateTable` 生成列与 `INVISIBLE`、`ModifyIndex` Phase 2/7 拆分与无重建注释/可见性、无状态 `preview_migration_plan` + 落盘次序 + 双端护栏不落盘 + `wal_checkpoint(TRUNCATE)`、`PrechecksOnly` 原子 `0600` 导出） | **已修复 + 单测** | `engine/crates/domain/src/compare.rs`、`engine/crates/{mysql,postgres}/src/{schema,normalizer}.rs`、`engine/crates/runtime/src/{lib.rs,schema/{compare,migration}.rs,storage/{mod,m5}.rs}`、`engine/crates/ffi/src/{lib,m5_types}.rs` |
| **P1** | 比较主工作区 UI 与状态机修复（底栏 Split-Button 唯一主动作、移除顶栏重复导出钮、去护栏双横幅、去目标卡硬编码橙框、修 `selectionStats` 计数与已删连接过期检测、缺失端中性底纹、预检单源 SQL 语法高亮与中文徽标、表组折叠/半选态/对齐、VoiceOver 独立复选框、窄窗两行筛选与 `.monospacedDigit()`） | **已修复 + 单测** | `SchemaCompareHeaderBar.swift`、`SchemaCompareFilterBar.swift`、`SchemaCompareDiffTreeView.swift`、`SchemaCompareDiffItemRow.swift`、`SchemaCompareDetailTopView.swift`、`SchemaCompareDetailBottomView.swift`、`SchemaCompareFooterBar.swift`、`SchemaCompareView.swift`、`SchemaCompareViewModel*.swift` |
| **P2** | `E-10`～`E-15` 精度/评分优化、SQL 字号同步 + 自动换行开关、键盘 `↑`/`↓`/`Space` 导航、全站 `AppMotion` 收口 | **已修复 + 单测** | 同上 + `ConnectionCenterSidebarView.swift`、`WelcomeView.swift` |

### 4.2 实测验证结果

- **Rust 格式与 Lint**：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo deny check` 全部通过（0 警告）；
- **架构边界与 UniFFI 漂移**：`./scripts/check-boundaries.sh`、`./scripts/gen-bindings.sh --check` 全部通过（100% 零漂移）；
- **Rust 单元测试**：`cargo test --workspace` 全量通过（含新增 PG cast 默认值、`COLLATE`/`IDENTITY`、生成列、MySQL `ENUM` 大小写、MariaDB 拒绝与改名相似度评分回归测试）；
- **Swift 格式、Lint 与单测**：`swiftformat --lint`（0/207 需改）、`swiftlint lint --strict`（206 文件 0 违例）、`swift test --package-path apps/macos/Packages/TableRayApp` **83/83 全部通过**（含 `M5SchemaCompareParityTests` SHA-256 字节级一致性与新增 `remediationSelectionStatsAndEndpointSelectionGuards`）；
- **真实双库 `T05` 验收**：`./scripts/test-dbs.sh --m5` 通过（MySQL 8.4.4 & PostgreSQL 17.2 实时采集、导出、副本重放重比、黄金快照字节一致与 `Protected`/`ReadOnlyGuard` 不落盘全绿）；
- **待人工实机项**：`M5-12` 的 macOS 真机三断点截图（`R4`）与 5 人安全理解内测仍待人工执行；远端双轨 CI 未验证。

