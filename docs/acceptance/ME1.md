# ME1 · 多引擎演进阶段一：架构解耦、SPI 完备化与 MySQL/PostgreSQL 全版本兼容

- **关联权威文档与 ADR**：[blueprint.md](../../blueprint.md) · [GLOSSARY.md](../../GLOSSARY.md) · [DESIGN.md](../../DESIGN.md)（§2.2, §3.1, §5.1–§5.2） · [dev-landing.md](../../dev-landing.md) · [ADR-0014](../adr/0014-engine-kind-version-decoupling-and-tiered-degradation.md) · [plan-multi-engine-phase1.md](../plan-multi-engine-phase1.md)（`ME1-00`～`ME1-06`）
- **核心实现与夹具**：
  - 领域契约与 SPI：`engine/crates/domain/src/{identity,version,capability,spi,compare,sql_lexer}.rs`
  - 零方言硬编码运行时与 CI 守卫：`engine/crates/runtime/src/**`、`scripts/check-boundaries.sh`
  - 不可变 SQLite `V006` 迁移与演练样本：`engine/crates/runtime/migrations/V006__multi_engine_dialect.sql`、`fixtures/sqlite/seed_v5.sql`
  - 双驱动多版本探测、目录路由与 PG 18 虚拟生成列修复：`engine/crates/mysql/src/**`、`engine/crates/postgres/src/**`
  - UniFFI 契约与 macOS 原生壳层：`engine/crates/ffi/src/**`、`apps/macos/Packages/TableRayApp/**`
  - 多版本矩阵验收套件与双轨 CI：`engine/crates/acceptance/src/me1_matrix.rs`、`fixtures/me1/{mysql,postgres}-me1-init.sql`、`scripts/test-dbs-matrix.sh`、`.github/workflows/multi-version-matrix.yml`

## 1. 复现命令与实测结果（2027-01-02，Apple Silicon macOS + Docker 28.5.1）

```bash
# 1. 全量工程门禁（Rust fmt/clippy/deny/边界守卫/UniFFI 漂移/单测 + SwiftFormat/SwiftLint/swift test）
cargo fmt --manifest-path engine/Cargo.toml --all -- --check
cargo clippy --manifest-path engine/Cargo.toml --workspace --all-targets -- -D warnings
cargo deny --manifest-path engine/Cargo.toml check
./scripts/check-boundaries.sh
./scripts/gen-bindings.sh --check
cargo test --manifest-path engine/Cargo.toml --workspace
swiftformat --lint apps/macos/TableRayShell apps/macos/Packages/TableRayApp
swiftlint lint --strict
swift test --package-path apps/macos/Packages/TableRayApp

# 2. 基线双库全量回归（MySQL 8.4.4 + PostgreSQL 17.2，含 TCP RST 故障注入与 M5 黄金快照一致性）
./scripts/dev-dbs.sh up
./scripts/test-dbs.sh --all

# 3. 多版本 Docker 矩阵验收（逐容器拉起 -> 初始化合成夹具 -> tableray-acceptance --suite me1 -> 销毁）
./scripts/test-dbs-matrix.sh --all
./scripts/test-dbs-matrix.sh --image postgres:18
```

### 实测输出摘要

- **静态门禁与单元测试**：
  - `rustfmt` / `clippy -D warnings` / `cargo-deny check`（`advisories ok, bans ok, licenses ok, sources ok`）：**PASS**
  - `./scripts/check-boundaries.sh`（7-crate DAG、`tableray-domain` 零 I/O、`tableray-runtime` 非测试区零 `EngineKind::(MySql|Postgres)`、rustls-only、Swift/资产边界）：**PASS**
  - `./scripts/gen-bindings.sh --check`：**PASS**（零漂移）
  - `cargo test --workspace`：**PASS**（`domain` 28/28、`transport` 10/10、`runtime` 41/41、`mysql` 8/8、`postgres` 10/10、`ffi` 2/2、`acceptance` 2/2，共 101 项通过，0 失败）
  - `swiftformat --lint`（0/218 文件需格式化）& `swiftlint lint --strict`（0 违规 / 217 文件）：**PASS**
  - `swift test --package-path apps/macos/Packages/TableRayApp`：**PASS**（91/91 项通过，20 套件，0 失败；含 `M5SchemaCompareParityTests` 字节级一致性与 `MultiEnginePhase1Tests`）
- **基线双库回归（`./scripts/test-dbs.sh --all`）**：
  - `[S3a]` MySQL 8.4.4（1.00s）：**PASS**
  - `[S3b]` PostgreSQL 17.2（1.41s）：**PASS**
  - `[D02]` SPI 数据边界（128 KiB Unloaded 回读、200 列宽表、权限拦截）：**PASS**
  - `[D04]` 100 轮并发取消（MySQL 8365 次并发查询 / PG 3481 次并发查询）：**PASS**
  - `[M2-T01/T03]` 连接治理、懒加载元数据、主键分页、多结果集与 PG `InTransactionAborted`：**PASS**
  - `[D07]` 双库受控行编辑 + 真实 TCP RST 故障注入（`D07-01..D07-08`）：**PASS**
  - `[M5-T05]` 黄金快照离线一致性（`mysql_sha256=4bb7325bea0843ea45418f59b5c30f093151c1b0bbc45cc42d00d2ccf403a943`、`pg_sha256=72693608cc3060c943a2f3071f57ca21fe656499acb64f0c222e0aab0de02bb7`，与 Swift `M5SchemaCompareParityTests` 逐字节一致）+ 双库实时比较与副本重放：**PASS**

## 2. 专业能力证据（多版本 Docker 实测矩阵：10 / 10 通过）

| Docker 镜像 | 探测变体与真实版本 | 实测 `SupportTier` | 关键验证结果 |
|---|---|---|---|
| `mysql:5.7.44` | `mysql_official` · `5.7.44` | `Tier2CompatibleDegraded` | **PASS** — `ReadOnlyGuard` 变量路由生效；单表与整库目录快照零 `Unknown column`/`Table doesn't exist` 错误，且 `CHECK_CONSTRAINTS` 显式记入 `uncovered_items`；行编辑（`ADR-0001`）可用；`single_table_ddl = PlanOnly` 且写入口硬拒绝（`Permission`） |
| `mysql:8.0.40` | `mysql_official` · `8.0.40` | `Tier1Verified` | **PASS** — `baseline_verified = true`；全链路浏览、查询、目录快照、行编辑、单表 DDL 执行与自比对全绿 |
| `mysql:8.4.4` | `mysql_official` · `8.4.4` | `Tier1Verified` | **PASS** — 基线全量 `--suite all` 与 `--suite me1` 双绿 |
| `mysql:9.1` | `mysql_official` · `9.1.0` | `Tier2CompatibleDegraded` | **PASS** — 识别前瞻版本并降级至 Tier 2；行编辑、查询、目录快照、取消与带兼容告警的同版本比较全绿；单表 DDL 写入口硬拦截 |
| `mariadb:11.4` | `mariadb` · `11.4.14-MariaDB-ubu2404` | `Tier3ReadOnlyFallback` | **PASS** — 握手不因缺少 `@@GLOBAL.server_uuid` 崩溃；`server_id` 实例核验驱动 `KILL QUERY` 成功；`row_edit = ReadOnly`，DDL / 比较 / 导入全部 `Unavailable` 且写入口硬拦截 |
| `postgres:12` | `postgres_official` · `12.22` | `Tier2CompatibleDegraded` | **PASS** — `server_version_num = 120022`；`ReadOnlyGuard`、浏览、查询、目录快照、取消、行编辑与带兼容告警的自比对全绿；单表 DDL `PlanOnly` 硬门控生效 |
| `postgres:14` | `postgres_official` · `14.25` | `Tier1Verified` | **PASS** — `baseline_verified = true`；全链路读写、单表 DDL、取消与比较全绿 |
| `postgres:16` | `postgres_official` · `16.16` | `Tier1Verified` | **PASS** — `baseline_verified = true`；全链路读写、单表 DDL、取消与比较全绿 |
| `postgres:17.2` | `postgres_official` · `17.2` | `Tier1Verified` | **PASS** — 基线全量 `--suite all` 与 `--suite me1` 双绿 |
| `postgres:18` | `postgres_official` · `18.7` | `Tier2CompatibleDegraded` | **PASS** — `server_version_num >= 180000`；动态建表实测 `GENERATED ALWAYS AS (...) VIRTUAL`（`attgenerated = 'v'`），`describe_table_edit_capability` 标为 `is_generated=true` 且 `ReadOnly`，快照将虚拟生成列显式纳入 `uncovered_items` |

## 3. 原生交互证据（macOS `TableRayApp`）

- **类型去版本化与驱动描述符驱动**：`AppDialect` 重构为 `AppEngineKind`（`MySQL` / `PostgreSQL`），由 `AppDriverDescriptorRegistry` 缓存引擎下发的 `defaultPort`、`usesSchemaNamespace`、`defaultSchemaName`、`requiresReconnectOnDatabaseSwitch`；`ConnectionFormView` 切换引擎时仅在当前端口等于旧引擎默认端口时自动更新端口，绝不覆盖自定义端口。
- **消除 Swift 侧 SQL 拼接重复**：删除 `TableChangePreviewSupport.swift` 中全部私有方言字面量与引号格式化函数，`RowChangeSqlPreviewFormatter.renderSql` 直接消费 Rust 引擎产出的 `previewSql` / `readablePreviewSql`。
- **能力矩阵统一门控与三元兼容模式呈现**：
  - `CreateTableSheet`、`TablePropertiesEditSheet`、`TableSchemaFooterActions`、`PaginatedTableTabView+Schema` 全部改为消费 `capabilityMatrix.singleTableDdl` 与 `plan.eligibility`；
  - `ConnectionTestResultBanner` 展示真实版本+变体、三元支持等级徽章与降级原因；
  - `WorkspaceCompatibilityModeCapsule`（L2 胶囊 + L3 能力详情 Popover）在 `supportTier != .tier1Verified` 时呈现；
  - `SqlTabWorkspaceView` 在 `Tier3ReadOnlyFallback` 时展示只读兜底顶栏风险提示；
  - `SchemaCompareHeaderBar` 展示非基线兼容告警横幅；
  - 上述所有视图均严格经 `DesignSystem/SemanticTokens.swift` 获取动态语义色与高程表面，零业务视图硬编码 RGB/Hex（`swiftlint lint --strict` 0 违规，`AppearanceAndSettingsTests` 与 `MultiEnginePhase1Tests` 全绿）。
- **人工实机视觉核验项**：`1440×900` / `1280×800` / `1024×700` 三断点 ×「跟随系统 / 浅色 / 深色 / 提高对比度」四种外观下对兼容模式胶囊、Popover 与 Tier 3 SQL 提示条的实机截图目视审查——**未验证（待人工在真机 GUI 窗口启动核验）**。

## 4. Rust 核心、SQLite `V006` 与架构护栏证据

- **无 I/O 领域层与零分支运行时**：`tableray-domain` 新增 `version.rs`、`capability.rs`、`DialectSyntax`、`DialectDdlPlanner`、`EngineRegistration` 且保持零 `tokio`/网络/I/O 依赖；`tableray-runtime/src/` 非测试代码实现 0 处 `EngineKind::MySql` / `EngineKind::Postgres` 分支，并由 `scripts/check-boundaries.sh` 永久 CI 守卫。
- **零往返写入口硬门控（`ADR-0014`）**：`apply_row_changes`、`apply_single_table_ddl_plan`、`start_csv_import` 建链后直接读取握手缓存的 `CapabilityMatrix`，无界面或过期计划无法绕过 Tier 2/3 降级门控。
- **本地 SQLite `V006` 不可变迁移与升降级**：`V001..V005` 零修改；`V006__multi_engine_dialect.sql` 在事务外关闭 `PRAGMA foreign_keys = OFF`、事务内重建 3 张表并更名列为 `engine_kind` + 归一化 `'mysql84' -> 'mysql'` / `'postgres17' -> 'postgres'` + 执行 `PRAGMA foreign_key_check`（断言 0 行）并恢复 `ON`；`v1 -> v6`、`v4 -> v6`、`v5 -> v6`（`seed_v5.sql` 覆盖全部 3 张外键子表行数零流失）与 `v99` 零字节修改拒写、未知 slug 返回 `ErrorCategory::Protocol` 均已通过单测验证；无密码导出清单升级至 `schema_v = 2` 且兼容 `schema_v = 1` 历史导入。
- **黄金快照摘要稳定**：`compute_database_schema_digest` 在 `DATABASE_SCHEMA_SNAPSHOT_V1` 中按 `ADR-0014` 锁定 `b"MYSQL84"` / `b"PG17"` 兼容域标签，既有 M5 黄金样本 100% 兼容加载。

## 5. 结论

- **工程静态门禁、Rust 核心、macOS Swift 单测、基线双库回归与 10 镜像多版本 Docker 矩阵**：**全部通过**（零阻断级缺陷）。
- **人工实机 GUI 视觉断点核验**：标注为**未验证**，待人工在桌面窗口按三断点 × 四外观完成目视确认后收口。
