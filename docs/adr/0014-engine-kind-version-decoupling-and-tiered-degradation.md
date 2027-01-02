# ADR-0014: 引擎家族与服务端版本解耦、三档能力降级契约与 SQLite `V006` 规范化

- **状态**：已采纳（`2027-01-02`，并修订 [ADR-0012](0012-schema-compare-spi-and-plan-only-boundary.md) §3 的版本门控边界）
- **关联文档**：[GLOSSARY.md](../../GLOSSARY.md) · [multi-engine-evolution-roadmap.md](../multi-engine-evolution-roadmap.md) · [plan-multi-engine-phase1.md](../plan-multi-engine-phase1.md) · [ADR-0001](0001-row-level-loaded-column-conflict-verification.md) · [ADR-0012](0012-schema-compare-spi-and-plan-only-boundary.md) · [ADR-0013](0013-dialect-sql-dump-and-export-codecs.md)

## 背景

TableRay 1.0 使用 `Dialect { MySql84, Postgres17 }` 将引擎家族与固定基线版本号耦合在同一枚举中，并在 `tableray-runtime`、SQLite `CHECK` 约束及 Swift 壳层留下多处硬编码分支。随着产品演进至多版本（MySQL `5.7 / 8.0 / 8.4 / 9.x`、PostgreSQL `12–18`）与未来多数据库接入，必须建立一套**不削弱数据保真与写入安全红线、同时不引入运行时分支膨胀**的长期架构契约。

## 决策

1. **正交拆分 `EngineKind`、`ServerFlavor` 与 `SupportTier`，以引擎写入口硬门控兜底**：
   - 将持久化枚举由 `Dialect { MySql84, Postgres17 }` 替换为无版本号的 `EngineKind { MySql, Postgres }`；握手阶段动态探测并缓存 `ServerVersion`、`ServerFlavor` 与 `EngineFeatureFlags`，经纯函数评定三档 `SupportTier`：
     - **`Tier1Verified`**（MySQL `8.0 / 8.4`、PostgreSQL `14–17`，由 PR 快轨 `8.4 + 17` 与 Nightly/发版全量矩阵含代表性 `TCP RST` 故障注入共同守卫）：全链路读写、单表 DDL 与跨环境 `PlanOnly` 比较可用；
     - **`Tier2CompatibleDegraded`**（MySQL `5.7 / 9.x`、PostgreSQL `12 / 13 / 18`）：允许具备 `ADR-0001` 锁定回读自验证的行编辑与参数化导入，但**单表 DDL 统一封顶为 `PlanOnly`**（可设计可预览不可直执）；
     - **`Tier3ReadOnlyFallback`**（`< 5.7`、`< 12` 及阶段一未专属适配的 MariaDB / TiDB / CockroachDB / Redshift 等变体）：允许建连，但禁用全部客户端自动生成写入入口（`row_edit = ReadOnly`，`single_table_ddl / cross_env_compare / import_data = Unavailable`）；手写 SQL 编辑器（`execute_query`）的可写性继续正交由 `SafetyProfile` 管控，并在编辑器顶栏显式提示风险。
   - **引擎侧零往返硬拦截**：`tableray-runtime` 的 `apply_row_change_plan`、`apply_single_table_ddl_plan` 与 `import_csv` 在建立 `Apply` 会话后，直接检查握手缓存的 `CapabilityMatrix`，能力不满足时在发起任何写语句前返回 `ErrorCategory::Permission`；`preview/prepare_single_table_ddl_plan` 亦按 `SupportTier` 将 Tier 2/3 标为 `BlockedByPolicy`。

2. **修订 ADR-0012 §3 跨环境比较版本门控，并锁定 `V1` `schema_digest` 域标签稳定**：
   - 放宽 `diff_snapshots` 版本门控为「**同 `EngineKind` + 同 `ServerFlavor` + 同主次版本**（MySQL 同 `(major, minor)`、PostgreSQL 同 `major`）」，继续硬拒绝跨异构引擎、跨变体与跨主次版本比较；`Tier 1` 正常 `PlanOnly`，`Tier 2` 允许 `PlanOnly` 并附非基线告警与完整 `UncoveredSchemaList`，`Tier 3` 固定 `Unavailable`。
   - `CompareEndpointIdentity` 保留轻量序列化结构（`#[serde(alias = "dialect")]` / `#[serde(alias = "dialect_version")]`），由确定性纯函数 `parse_server_version` 实时推导变体与支持等级，零破坏兼容 1.0 离线黄金快照与旧落库快照。
   - **`compute_database_schema_digest` 在 `DATABASE_SCHEMA_SNAPSHOT_V1` 中刻意为 `EngineKind::MySql` / `EngineKind::Postgres` 保留历史域标签 `b"MYSQL84"` / `b"PG17"`**（未来新增引擎使用规范大写 slug），确保既有 SQLite 快照与 M5 黄金夹具摘要字节级永不失效。

3. **补齐 `DialectSyntax` 与 `DialectDdlPlanner` 纯无 I/O SPI，以 CI 锁死 `tableray-runtime` 零引擎分支**：
   - 沿用 ADR-0012 / ADR-0013 模式，新增 `DialectSyntax`（含 `SqlLexerProfile` 与 `format_preview_literal`，同步将网格草稿预览值 SQL 下沉至 Rust `RowChangePlan.readable_preview_sql`）与 `DialectDdlPlanner`（仅承接纯方言 SQL 编译与事务属性，通用校验、风险分级与计划组装保留在 `tableray-runtime`；在 `PlanOnly` 预览时基于 `EngineFeatureFlags` 对目标版本不支持的高版本 DDL 选项发出告警或拦截），经统一 `EngineRegistration` 注入。
   - 在 `scripts/check-boundaries.sh` 增加静态源码守卫，阻断 `engine/crates/runtime/src/` 非测试代码出现 `EngineKind::MySql` / `EngineKind::Postgres` 分支。

4. **SQLite `V006` 统一列名为 `engine_kind` 并采用开放非空约束**：
   - 借 `V006` 12 步表重建移除枚举 `CHECK` 之机，将 `connection_profiles`、`schema_snapshots`、`saved_queries` 三张表的 `dialect` 列一次性更名为 `engine_kind`（约束改为 `CHECK (length(trim(engine_kind)) > 0)`），归一化历史值 `'mysql84' -> 'mysql'`、`'postgres17' -> 'postgres'`（`saved_queries` 保留 `'any'`）。
   - 执行 `V006` 时必须在事务外关闭 `PRAGMA foreign_keys = OFF`（防止重建 `connection_profiles` 触发 `workspace_layouts` / `saved_queries` / `recent_sql_files` 的 `ON DELETE CASCADE` 数据清空），事务内执行 `PRAGMA foreign_key_check` 断言 0 行后再恢复 `ON`。
   - Rust 存储读取层通过 `EngineKind::from_slug_compat` 严格解析，遇到未知 slug 显式返回 `ErrorCategory::Protocol`，绝不静默回退为 MySQL，阶段一亦不引入 `EngineKind::Unknown` 变体。

## 备选方案与取舍

- **允许 Tier 2（MySQL 9.x / PG 18）直执单表 DDL，或连行编辑也一并禁用**：前者违背 TableRay“未完整验证 DDL 绝不盲目直执”的安全红线，后者则会让具备 `ADR-0001` 运行时锁定复核闭环的 `row_edit` 白白丧失实用价值，故取 `single_table_ddl = PlanOnly`、`row_edit = Executable` 的平衡点。
- **在 `V006` 保留 SQLite 列名为 `dialect`，或把 `schema_digest` 域标签改为 `b"MYSQL"` / `b"POSTGRES"`**：既然 `V006` 必须做完整 12 步重建，保留 `dialect` 会留下永久跨层术语漂移；反之，改动 `V1` 摘要域标签会使既有落库快照摘要全部失配，保留兼容域标签成本最低且零破坏。
- **将 `Tier3ReadOnlyFallback` 的 `Query` 会话强制注入服务端只读锁**：会剥夺用户使用手写 SQL 排查或应急处理未专属适配变体的逃生能力，并与正交的 `SafetyProfile::ReadOnlyGuard` 语义混叠，故维持手写 SQL 仍由 `SafetyProfile` 正交管控。

## 后果

- 未来维护者**切勿随意修改** `compute_database_schema_digest` 中 `MySql -> b"MYSQL84"` / `Postgres -> b"PG17"` 的 `V1` 域标签映射；
- 阶段二接入 SQLite / DuckDB / MariaDB / MSSQL 时，`tableray-runtime` 与 SQLite 约束均无需再做表结构迁移或核心分支修改，仅需注册新的 `EngineRegistration` 并按需升级 `V007`（多态端点）。
