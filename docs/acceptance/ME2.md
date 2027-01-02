# ME2 · 多引擎演进阶段二：多态连接端点、两步引擎选择与新引擎生态落地

- **关联权威文档与 ADR**：[blueprint.md](../../blueprint.md) · [GLOSSARY.md](../../GLOSSARY.md) · [DESIGN.md](../../DESIGN.md)（§2.2, §3.1, §4.4） · [dev-landing.md](../../dev-landing.md) · [ADR-0015](../adr/0015-polymorphic-connection-endpoint-and-two-step-engine-picker.md) · [plan-multi-engine-phase2.md](../plan-multi-engine-phase2.md)（`ME2-00`～`ME2-10`）
- **核心实现与夹具**：
  - 领域多态端点、目录与 URI 解析：`engine/crates/domain/src/{identity,connection,session,uri,schema,compare,capability,version}.rs`
  - 本地 SQLite 不可变 `V007` 迁移与样本：`engine/crates/runtime/migrations/V007__polymorphic_connection_endpoint.sql`、`fixtures/sqlite/seed_v6.sql`
  - 共享纯 Rust HTTP/1.1 + `rustls` 流式传输：`engine/crates/transport/src/http.rs`
  - 新增/扩展引擎驱动与适配：
    - `engine/crates/sqlite/**`（`ME2-03` · SQLite 3 Tier 1 默认启用）
    - `engine/crates/mysql/src/adapter.rs`（`ME2-06` · MariaDB 专属适配与独立注册）
    - `engine/crates/postgres/src/adapter.rs`（`ME2-07` · CockroachDB & Amazon Redshift 专属适配与独立注册）
    - `engine/crates/libsql/**`（`ME2-05` · 可选 feature `engine-libsql`，本地文件 + Hrana v2 HTTP）
    - `engine/crates/clickhouse/**`（`ME2-08` · 可选 feature `engine-clickhouse`，纯 Rust HTTP/1.1 分块流式分析驱动）
  - UniFFI 契约与 macOS 原生两步新建连接流：`engine/crates/ffi/src/**`、`apps/macos/Packages/TableRayApp/Sources/TableRayApp/{DesignSystem/EngineIconBadge.swift,ConnectionCenter/{EnginePickerView,EnginePickerCard,ConnectionUriImportPopover,ConnectionEndpointFormSections,ConnectionCenterView+Sheets}.swift,Services/{EngineEndpointModels,EngineProfileDraftBindings,EngineCatalogDefaults,EngineClientEndpointMapping}.swift}`
  - 阶段二无容器快轨验收与矩阵 CI：`engine/crates/acceptance/src/me2_matrix.rs`、`scripts/test-dbs-phase2.sh`、`.github/workflows/multi-engine-phase2-matrix.yml`

## 1. 复现命令与实测结果（2027-01-02，Apple Silicon macOS）

```bash
# 1. Rust 静态门禁、依赖审计、DAG 边界与全特性测试
cargo fmt --manifest-path engine/Cargo.toml --all -- --check
cargo clippy --manifest-path engine/Cargo.toml --workspace --all-targets --all-features -- -D warnings
cargo deny --offline --manifest-path engine/Cargo.toml check
./scripts/check-boundaries.sh
./scripts/gen-bindings.sh --check
cargo test --manifest-path engine/Cargo.toml --workspace --all-features

# 2. 阶段二零 Docker SQLite 无头验收（含冷启动计时）
./scripts/test-dbs-phase2.sh --sqlite

# 3. Release 包体对照（default vs engines-all）
cargo build --manifest-path engine/Cargo.toml --release -p tableray-ffi
cargo build --manifest-path engine/Cargo.toml --release -p tableray-ffi --features engines-all

# 4. macOS 原生格式、设计红线与全量单测
swiftformat --lint apps/macos/TableRayShell apps/macos/Packages/TableRayApp
swiftlint lint --strict
swift test --package-path apps/macos/Packages/TableRayApp
```

### 实测输出摘要

- **静态门禁与合规审计**：
  - `rustfmt` / `clippy --all-targets --all-features -D warnings`：**PASS**（0 警告）
  - `cargo deny --offline check`：**PASS**（`advisories ok, bans ok, licenses ok, sources ok`，零 GPL/AGPL，零 `openssl-sys`/`native-tls`）
  - `./scripts/check-boundaries.sh`：**PASS**（10-crate DAG、`tableray-domain` 零 I/O、`tableray-runtime` 非测试区零 concrete `EngineKind::[A-Z]` 分支、rustls-only、Swift/资产边界全通过）
  - `./scripts/gen-bindings.sh --check`：**PASS**（零漂移）
- **Rust 工作区与无头验收**：
  - `cargo test --workspace --all-features`：**PASS**（`domain` 32/32、`transport` 12/12、`runtime` 42/42 含 `v6 -> v7` 与 `v99` 拒写、`sqlite` 4/4、`clickhouse` 3/3、`libsql` 3/3、`mysql` 含 MariaDB adapter 4 项、`postgres` 含 CRDB/Redshift adapter 4 项、`ffi` 2/2、`acceptance` 2/2，0 失败）
  - `./scripts/test-dbs-phase2.sh --sqlite`（`tableray-acceptance --suite me2-sqlite`）：**PASS** — `cold_start_ms=11 | total_ms=19 | catalog=10 (6 default enabled)`
- **macOS Swift 工程门禁**：
  - `swiftformat --lint`（0/229 文件需格式化）& `swiftlint lint --strict`（0 违规 / 228 文件）：**PASS**
  - `swift test --package-path apps/macos/Packages/TableRayApp`：**PASS**（35/35 XCTest 含 `MultiEnginePhase2Tests` 6/6 + SQLite FFI 端到端闭环，以及 91/91 Swift Testing 20 套件全部通过，0 失败）

## 2. 引擎覆盖矩阵与验证状态

| 引擎 | 开发卡 | 编译状态与 Feature | 实测验证状态 | 备注 / 阻断说明 |
|---|---|---|---|---|
| **MySQL** | `ME1` / `ME2-01` | 默认启用（`engine-mysql`） | 单元测试全绿（本机 Docker 未启动，本轮未复跑容器） | 继承阶段一 5.7/8.0/8.4/9.1 矩阵 |
| **PostgreSQL** | `ME1` / `ME2-01` | 默认启用（`engine-postgres`） | 单元测试全绿（本机 Docker 未启动，本轮未复跑容器） | 继承阶段一 12–18 矩阵 |
| **SQLite** | `ME2-03` | 默认启用（`engine-sqlite` · Tier 1） | **已端到端验证**（`tableray-sqlite` 4/4 + `me2-sqlite` 无头套件 + Swift FFI `testLiveSqliteDriverEndToEndViaEngineClient`） | 零容器依赖，已覆盖 `ReadOnlyGuard` 双重锁、`sqlite3_interrupt` 取消、`BEGIN IMMEDIATE` 写复核与生成列只读 |
| **MariaDB** | `ME2-06` | 默认启用（`engine-mysql` · Tier 1/2） | 离线 6-SPI / `json_valid` 去重 / 时态表与 Sequence 识别 / Tier 分级单测全绿 | `mariadb:10.11`/`11.4` 实机容器**未验证**（本机 Docker 未启动；CI 矩阵已配置） |
| **CockroachDB** | `ME2-07` | 默认启用（`engine-postgres` · Tier 2） | 离线 6-SPI / `SQLSTATE 40001` 禁止自动重放分类 / Tier 2 能力矩阵单测全绿 | `cockroachdb` 实机容器**未验证**（本机 Docker 未启动） |
| **Amazon Redshift** | `ME2-07` | 默认启用（`engine-postgres` · Tier 2 只读分析） | 离线 `SVV_TABLES`/`SVV_COLUMNS`、`CANCEL <pid>` 与分析只读降级单测全绿 | AWS 云端实机集群**未验证**（按计划标注） |
| **LibSQL / Turso** | `ME2-05` | 可选 feature（`engine-libsql` · `engines-all`） | 本地文件 E2E + 本地 Mock Hrana v2 `/v2/pipeline`（Bearer Token + `row_edit = ReadOnly`）全绿 | 真实 `sqld`/Turso 云端实机**未验证** |
| **ClickHouse** | `ME2-08` | 可选 feature（`engine-clickhouse` · `engines-all`） | 离线解码（`UInt64`/`Int128`/`Decimal`/`DateTime64`/`Array`/`Nullable`）+ 本地 Mock HTTP 分块流式 + Header 认证 + `readonly=1` + `KILL QUERY ... SYNC` 全绿 | `clickhouse/clickhouse-server:24.8` 实机容器**未验证**（本机 Docker 未启动） |
| **DuckDB** | `ME2-04` | 目录与 UI 占位已就绪（`is_compiled_enabled = false`） | **阻断（未实现驱动 crate）** | 本机离线 Cargo 缓存不含 `duckdb` crate，待联网拉取 `crates.io` 依赖后按方案 §4.2.2 落地 |
| **SQL Server** | `ME2-09` | 目录与 UI 占位已就绪（`is_compiled_enabled = false`） | **阻断（未实现驱动 crate）** | 本机离线 Cargo 缓存不含 `tiberius` crate，待联网拉取 `crates.io` 依赖后按方案 §4.4.2 落地 |

## 3. 原生两步新建连接交互证据（macOS `TableRayApp`）

- **两步流状态机与零竞品命名**：`ConnectionEditorSheet.create(step: .pickEngine | .configure)` 实现「先选数据库引擎 → 后进专属配置弹窗」；支持自动聚焦搜索框（别名命中 `pg`/`lite`/`ch`/`tds` 等）、按关系型/本地嵌入式/分析型分组网格、常用引擎快捷区、`从连接 URI 导入…`（直达 Step 2 预填）以及 Step 2 顶栏引擎标识胶囊 + `更换引擎…`（保留通用身份/安全护栏与同形态参数，仅替换默认端口）。
- **三种端点专属表单**：`ConnectionEndpointFormSections.swift` 按 `Tcp` / `LocalFile` / `CloudHttp` 精确渲染对应控件，完全隐藏无关字段；支持 LibSQL 在 Step 2 内一键切换本地文件与远端 Hrana HTTP；`EngineIconBadge` 与 `EngineIdentityPill` 全量消费 `SemanticTokens` 动态语义色，严格满足明暗/提高对比度外观与零硬编码 RGB/Hex 红线。
- **人工实机 GUI 视觉核验**：`1440×900` / `1280×800` / `1024×700` 三断点 ×「跟随系统 / 浅色 / 深色 / 提高对比度」四种外观下对引擎选择页与三形态配置弹窗的实机目视审查——**未验证（待人工在真机桌面窗口启动核验）**。

## 4. 包体体积与冷启动实测证据（Release · `aarch64-apple-darwin`）

| 构建配置 | 启用引擎数 | `libtableray_ffi.dylib` | `libtableray_ffi.a` | 引擎冷启动耗时（`me2-sqlite`） |
|---|---|---|---|---|
| `default`（默认发版） | 6（MySQL / MariaDB / PostgreSQL / CockroachDB / Redshift / SQLite） | **17 MiB** | **70 MiB** | **11 ms** |
| `engines-all`（含可选纯 Rust 驱动） | 8（+ ClickHouse / LibSQL） | **17 MiB**（+0 MiB） | **72 MiB**（+2 MiB） | — |

> 注：因 `tableray-clickhouse` 与 `tableray-libsql` 复用 `tableray-transport::http` 纯 Rust HTTP/1.1 + `rustls` 客户端，实现零外部网络依赖增量、零 `openssl-sys`/`native-tls`，对动态库体积增量近乎为零。

## 5. 结论与待办

- **已交付并验证通过**：`ME2-00`、`ME2-01`、`ME2-02`、`ME2-03`、`ME2-05`、`ME2-06`、`ME2-07`、`ME2-08` 以及 `ME2-10` 无容器快轨、包体冷启动门禁与全量 Rust + macOS Swift 单测。
- **诚实标注的阻断与未验证项**：
  1. `ME2-04`（`tableray-duckdb`）与 `ME2-09`（`tableray-mssql`）因本机离线 Cargo 缓存缺少 `duckdb` / `tiberius` 外部 crate 暂记为**阻断**；
  2. 本地 Docker 守护进程未启动，故 MariaDB / CockroachDB / ClickHouse / `sqld` 实机容器矩阵与双库回归 `./scripts/test-dbs.sh --all` 标记为**未验证**（CI 矩阵工作流已落盘）；
  3. Amazon Redshift 云端实机集群与 macOS 桌面三断点 × 四外观人工目视审查标记为**未验证**。
