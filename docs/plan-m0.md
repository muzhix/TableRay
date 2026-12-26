# TableRay M0 阶段详细技术方案与实施计划（plan-m0.md）

> M0 · 工程骨架与核心技术尖刺（覆盖 `D00` 仓库基线及进 M1 前必过尖刺 `S1 / S2 / S3a / S3b / S4`）

| 元信息 | 内容 |
|---|---|
| **阶段编号** | `M0`（前置工程骨架与核心尖刺） |
| **文档版本** | `Plan M0 V1.0` |
| **编制日期** | `2026-12-26` |
| **权威层级** | `blueprint.md > DESIGN.md > dev-landing.md > plan-*.md > code` |
| **依据文档** | [blueprint.md](../blueprint.md)（V1.2） · [DESIGN.md](../DESIGN.md)（V1.1） · [dev-landing.md](../dev-landing.md)（V1.2） · [GLOSSARY.md](../GLOSSARY.md) · [AGENTS.md](../AGENTS.md) |
| **关联 ADR** | [ADR-0001](adr/0001-row-level-loaded-column-conflict-verification.md) · [ADR-0002](adr/0002-verification-items-and-object-write-gating.md) · [ADR-0003](adr/0003-uniffi-pull-event-stream-and-opaque-batch-payload.md) · [ADR-0004](adr/0004-thin-xcodeproj-with-local-swiftpm-app-package.md) |
| **参考工时** | `20～35 h`（双引擎基线，按单人 + AI 协作口径估算） |
| **阶段状态** | `进行中（Linux 引擎与双库轨道 M0-01～M0-05 及 M0-07/M0-09 引擎侧已通过；待 Apple Silicon macOS 实机完成 M0-06/S1、M0-07 Swift 端/S2、M0-08/S4 与 macOS 构建）` |

> 本文档受 `AGENTS.md` 约束，既是 M0 的详细技术方案，也是本阶段的动态执行台账；每完成一张开发卡或尖刺，须在本文件第 7 节同步更新完成状态、实测证据、ADR 链接与阻断项。

---

## 1. M0 目标、现状盘点与范围边界

### 1.1 阶段目标

在进入 M1（0.0 双环境查表与双库只读原型）之前，建立**可复现、可守卫、跨平台可验证**的工程地基，并用真实工具链与真实容器实例将首版最大的五类技术不确定性（主图标格式、UniFFI 宽表吞吐、MySQL 8.4 驱动与 TLS/取消契约、PostgreSQL 17 驱动与 Extended Query/未知 OID/中止态契约、`NSTableView` 200 列滚动帧率）一次性验证闭环并沉淀为 ADR，避免把底层风险拖入业务开发期。

### 1.2 仓库现状盘点（基线核对）

| 类别 | 已就绪资产 | M0 待补齐项 |
|---|---|---|
| 权威规范与协作规则 | `blueprint.md`、`DESIGN.md`、`dev-landing.md`、`GLOSSARY.md`、`AGENTS.md`、`docs/agents/*`、`docs/adr/0001–0004` | 增补 `.gitignore` 工程产物忽略规则；新建 `docs/ops/third-party-licenses.md`、`docs/acceptance/D00.md` 与 `docs/adr/0005–0009` |
| 图标与品牌资产 | `icon/TableRay.icon/`、`icon/Classic.xcassets/`、`icon/TableRayUI.xcassets/`、`icon/Mark/` | 接入 `TableRay.xcodeproj` 主 target（`Bundle.main`），完成 `S1` 主图标方案判定与 `AppAssets.swift` 封装 |
| 远程环境脚本 | `.agents/setup.sh`（锁定 Rust `1.101.0`、`cargo-deny 0.22.3`、预拉双库镜像） | 落地仓库根目录 `rust-toolchain.toml`、`engine/deny.toml`、`.swiftformat`、`.swiftlint.yml` 与全套 `scripts/*.sh` |
| Rust 核心引擎 | 尚未初始化 | 搭建 7-crate Workspace 最小骨架、`tableray-domain` 最小契约、`tableray-transport` 四档 `rustls`、`S3a/S3b` 双库尖刺与 `check-boundaries.sh` |
| macOS 原生壳层 | 尚未初始化 | 搭建薄 `TableRay.xcodeproj` + 三渠道 `.xcconfig` + `Packages/TableRayApp` + `Packages/TableRayBridge` + `S1/S2/S4` 实机验证 |
| 自动化 CI | 尚未初始化 | 落地 `.github/workflows/ci.yml`（`engine-linux` + `macos-app` 双轨门禁） |

### 1.3 范围边界（严格防膨胀）

| M0 必交付（Do） | M0 明确不做（Don't） |
|---|---|
| Rust 7-crate Workspace 最小可编译骨架 + Crate DAG 自动守卫 | 完整连接管理、SQLite 业务表迁移（`V001` 留待 M2）、编辑写链路、结构比较、导入导出业务逻辑 |
| 薄 `.xcodeproj` + 三渠道 `.xcconfig` 硬隔离 + `TableRayApp` / `TableRayBridge` 本地 SwiftPM 包 + 可启动最小原生窗口（含中英文品牌标语与 `TableRayArtwork`） | 完整双环境查表原型（`D01` 属 M1）、`⌘K` 面板、对象树、菜单栏三态业务联动（留待 M1）、空白占位菜单 |
| 本地双库 Docker 基座（`mysql:8.4.4` + `postgres:17.2` + TLS 证书夹具 + 合成边界数据） | 个人真实数据库接入、个人 Keychain 读取、第三方云库测试 |
| 统一脚本入口（`lib.sh`、`doctor.sh`、`dev-dbs.sh`、`gen-bindings.sh`、`check-boundaries.sh`、`check.sh`、`build-macos.sh`、`test-dbs.sh`）与双轨 CI | 开发者签名、公证、`.dmg` 打包（留待 M6）、假成功/跳过校验的伪门禁脚本 |
| 进 M1 前 5 项必过尖刺：`S1`、`S2`、`S3a`、`S3b`、`S4`，每项产出实测数据与 ADR | `S6`（TextKit 2 + IME + Tree-sitter，进 M2 前执行）、`S5`（OpenSSH + `SSH_ASKPASS`，进 M4 前执行）——严格遵循 `dev-landing.md §13.2` Just-In-Time 准入策略 |

---

## 2. 总体架构与实施蓝图

M0 的核心交付按「**工具链与边界守卫 → 核心引擎骨架与双库尖刺 → macOS 薄壳与跨语言/滚动尖刺 → 双轨 CI 与准出收口**」四层推进，并天然区分**Linux 可独立验证轨道**与**Apple Silicon macOS 实机轨道**：

```mermaid
flowchart LR
    subgraph L1["基座与守卫（Linux / macOS 通用）"]
        M01["M0-01 工具链锁定与 doctor.sh"]
        M02["M0-02 Rust 7-Crate 骨架与 DAG 守卫"]
        M03["M0-03 双库 Docker 夹具与 transport TLS"]
    end

    subgraph L2["双库引擎尖刺（Linux + Docker 可先行）"]
        M04["M0-04 S3a MySQL 8.4.4 驱动尖刺"]
        M05["M0-05 S3b PostgreSQL 17.2 驱动尖刺"]
    end

    subgraph L3["macOS 薄壳与体验尖刺（Apple Silicon 实机）"]
        M06["M0-06 薄壳/三渠道/icon 与 S1 图标尖刺"]
        M07["M0-07 UniFFI 绑定与 S2 宽表批次尖刺"]
        M08["M0-08 S4 NSTableView 200 列滚动尖刺"]
    end

    subgraph L4["收口与 M1 准出"]
        M09["M0-09 check.sh / 双轨 CI / D00 验收"]
    end

    M01 --> M02
    M02 --> M03
    M03 --> M04
    M03 --> M05
    M01 --> M06
    M02 --> M07
    M06 --> M07
    M06 --> M08
    M04 --> M09
    M05 --> M09
    M07 --> M09
    M08 --> M09
```

---

## 3. 详细技术方案

### 3.1 子方案 A：工具链锁定、质量守卫与三渠道隔离

#### 3.1.1 仓库级配置文件

1. **`rust-toolchain.toml`**（仓库根目录）：
   - 锁定 `channel = "1.101.0"`（Edition 2024）、`profile = "minimal"`；
   - `components = ["rustfmt", "clippy"]`；
   - macOS 实机构建额外校验 `aarch64-apple-darwin` target（不把 macOS target 强塞进 `rust-toolchain.toml` 导致 Linux CI 无谓下载，而是在 `scripts/doctor.sh` 与 `scripts/gen-bindings.sh` 按宿主机平台校验）。
2. **`engine/deny.toml`**（许可证与漏洞守卫）：
   - `[licenses]` 显式仅放行商业独立分发安全许可：`MIT`、`Apache-2.0`、`BSD-2-Clause`、`BSD-3-Clause`、`ISC`、`Zlib`、`Unicode-3.0`、`CDLA-Permissive-2.0`（`MPL-2.0` 如确需引入须在 `docs/ops/third-party-licenses.md` 专项说明，默认先拒）；明确拒绝 `GPL-*`、`AGPL-*`、`LGPL-*`、`SSPL-*`；
   - `[advisories]` 对未修复安全漏洞按 `deny` 阻断；
   - `[bans]` 对多版本重复依赖给出 `warn`，禁用 `openssl-sys`（强制统一 `rustls`，避免宿主机 OpenSSL 差异与许可隐患）。
3. **`.gitignore` 增补**：
   - 保留 `TableRay-Light-Dark/` 与 `.DS_Store`；
   - 增补 `/engine/target/`、`apps/macos/.build/`、`apps/macos/Packages/*/.build/`、`apps/macos/build/`、`DerivedData/`、`*.xcuserstate`、`.scratch/`、`fixtures/.generated/`（测试动态生成的临时 TLS 证书与运行产物）。
4. **`.swiftformat` 与 `.swiftlint.yml`**（落实 `DESIGN.md` 自动化设计守卫）：
   - `.swiftformat` 锁定 `--swiftversion 6.0`、4 空格缩进、明确排序规则，仅扫描 `apps/macos/TableRayShell` 与 `apps/macos/Packages/TableRayApp`（排除 `TableRayBridge/Sources/TableRayBridge/Generated`）。
   - `.swiftlint.yml` 除标准 Swift 6 并发与可维护性规则外，编码 4 条 `error` 级 `custom_rules`（CI 阻断）：

| 自定义规则 ID | 拦截目标 | 豁免白名单 | 对应规范 |
|---|---|---|---|
| `no_raw_color_literals` | 业务视图中的 `Color(red:`、`Color(hex:`、`NSColor(calibratedRed:`、`NSColor(srgbRed:` | `**/DesignSystem/**`、`**/Tests/**` | `DESIGN.md §3.1` |
| `no_cmd_s_for_db_commit` | `.keyboardShortcut("s", modifiers: .command)` 邻近出现 `commit` / `apply` / `submit` / `execute` 等数据库写入语义 | 无（`⌘S` 永不触发数据库写入） | `DESIGN.md §6.1` |
| `no_direct_dock_icon_override` | 任意业务代码调用 `NSApp.applicationIconImage` 或 `NSApplication.shared.applicationIconImage` | `**/App/TableRayDockAppearance.swift`（仅 `S1` 选 Classic 方案时存在） | `DESIGN.md §2.2` |
| `no_sensitive_menubar_interpolation` | `MenuBar/` 目录下的字符串插值引用 `host`、`port`、`database`、`schema`、`table`、`sql`、`credential`、`password` | 无 | `DESIGN.md §7` |

#### 3.1.2 三渠道运行环境硬隔离（自 M0 生效）

在 `apps/macos/TableRayShell/Config/` 下建立三份 `.xcconfig`（`Debug.xcconfig`、`Beta.xcconfig`、`Release.xcconfig`），通过 `Info.plist` 变量注入并在启动阶段读取，彻底杜绝开发调试串库或串凭据：

| 维度 | `Debug` | `Beta` | `Release` |
|---|---|---|---|
| `PRODUCT_BUNDLE_IDENTIFIER` | `app.tableray.TableRay.debug` | `app.tableray.TableRay.beta` | `app.tableray.TableRay`（发布前在 `docs/ops/release-checklist.md` 最终锁定） |
| `TABLERAY_CHANNEL` | `debug` | `beta` | `release` |
| `TABLERAY_KEYCHAIN_SERVICE` | `app.tableray.TableRay.debug.credentials` | `app.tableray.TableRay.beta.credentials` | `app.tableray.TableRay.credentials` |
| `TABLERAY_DATA_DIR_NAME` | `TableRay-Debug` | `TableRay-Beta` | `TableRay` |
| `Application Support` 路径 | `~/Library/Application Support/TableRay-Debug` | `~/Library/Application Support/TableRay-Beta` | `~/Library/Application Support/TableRay` |

- **引擎参数透传契约**：Rust 核心引擎不自行猜测 `~/Library/Application Support`，`CoreEngineConfig { data_dir, temp_cache_quota_mib, ... }` 强制由调用方显式传入；`tableray-acceptance` 与所有单元测试强制传入 `tempfile::TempDir`，与本机用户目录零接触。

---

### 3.2 子方案 B：Rust 7-Crate Workspace 最小骨架与依赖守卫

#### 3.2.1 Workspace 拓扑与锁定依赖

在 `engine/Cargo.toml` 中声明 7 个成员 crate（`resolver = "3"`，全部采用 `edition = "2024"`、`rust-version = "1.101.0"`），遵循「骨架阶段不引入无调用方的外部依赖」原则，M0 实际引入以下在 M0 骨架与尖刺中**真实被调用**的依赖（其余如 `rusqlite`、`csv`、`sqlparser` 保留在 `dev-landing.md §2.2` 清单中，待 M1/M2/M3 对应模块启动时按锁定版本引入）：

| Crate | M0 角色与最小公开内容 | 允许的内部依赖 | 禁止依赖（CI 阻断） |
|---|---|---|---|
| `tableray-domain` (`OPEN`) | 纯无 I/O 领域契约：`ConnectionId` / `SessionGeneration`、`ObjectIdentity`（含 `schema: Option<String>`）、`SafetyProfile`、`TlsPolicy`（四档）、`CapabilityLevel`、`TypedValue`（完整 11 变体 + 等价语义单测）、`SessionPurpose`、`TransactionState`（四态含 `InTransactionAborted`）、`EngineError`（十类 `category` + `phase` + `known_effect`）、`BatchPayload` / `RunEvent` 基础 DTO、最小 `DatabaseDriver` / `TransportTlsConfig` trait | 无 | `tokio`、`rustls`、`rusqlite`、`mysql_async`、`tokio-postgres`、`std::fs` / 网络库 |
| `tableray-transport` (`CLOSED`) | 双驱动共用 `rustls 0.23` 传输安全层：`build_tls_client_config(policy, custom_ca_pem)`、自定义 `ServerCertVerifier` 精确实现 `VerifyFull` / `VerifyCA` / `RequiredNoVerify`、`Disabled` 显式策略区分；零静默降级单测；预留 `TunnelProvider` trait（`S5` 留进 M4 前） | `tableray-domain` | `tableray-runtime`、`tableray-mysql`、`tableray-postgres` |
| `tableray-runtime` (`CLOSED`) | 最小 `CoreEngineFacade` 骨架：`CoreEngineConfig`（显式 `data_dir` 验证与 `0700` 目录创建）、引擎版本/健康检查接口、拉取式长轮询 `next_events` 最小状态机与 `S2` 合成宽表批次发生器（`512 行 / 1 MiB` 背压上限、`4 KiB` 超长值切为 `Unloaded`） | `tableray-domain` | `tableray-mysql`、`tableray-postgres`、`tableray-transport`、任何 Apple 框架 |
| `tableray-mysql` (`CLOSED`) | `mysql_async 0.34.x`（`default-features = false, features = ["rustls-tls", ...]`，禁用 `native-tls`）对接 `tableray-transport`：承接 `S3a` 协议行到 `TypedValue` 零损解码、多结果集、`KILL QUERY` 控制会话、只读会话设置与四档 TLS 验证 | `tableray-domain`、`tableray-transport` | `tableray-runtime`、`tableray-postgres` |
| `tableray-postgres` (`CLOSED`) | `tokio-postgres 0.7.x` + `tokio-postgres-rustls 0.13.x` 对接 `tableray-transport`：承接 `S3b` Extended Query `RowStream` 到 `TypedValue` 零损解码（含未知 OID 原始字节）、`CancelToken` / `pg_cancel_backend`、`ReadyForQuery` 事务中止态追踪、只读会话设置与四档 TLS 验证 | `tableray-domain`、`tableray-transport` | `tableray-runtime`、`tableray-mysql` |
| `tableray-ffi` (组装层) | `uniffi 0.28.x` proc-macro 导出层（命名空间 `tableray_ffi_v1`）：`crate-type = ["staticlib", "cdylib", "rlib"]`（`cdylib` 供 `uniffi-bindgen` 提取元数据，`staticlib` 供 macOS XCFramework 静态链接），暴露 `engine_info()`、`ping()`、以及 `S2` 验证所需的 `start_synthetic_stream()` / `next_events()` / `read_batch()` | `tableray-domain`、`tableray-runtime`、`tableray-mysql`、`tableray-postgres` | 无越权反向依赖 |
| `tableray-acceptance` (测试组装层) | 独立无界面测试二进制与集成测试套件：直接驱动 `runtime + mysql + postgres` 跑通 `S3a`、`S3b` 与 `S2` Rust 侧吞吐基准；不依赖 AppKit/Xcode/Keychain，输出结构化 JSON/文本实测摘要 | `tableray-domain`、`tableray-runtime`、`tableray-mysql`、`tableray-postgres` | 禁止引入任何 UI/macOS 专属依赖 |

#### 3.2.2 `TypedValue` M0 核心单测清单（`tableray-domain`）

在 M0 即通过单元测试锁定以下不可变语义（对齐 `blueprint.md §5.1`）：
- `TypedValue::Null != TypedValue::EmptyString` 且 `TypedValue::EmptyString != TypedValue::Text("")`（或构造器归一化保证空串统一落入 `EmptyString`）；
- `TypedValue::Unloaded { byte_len, preview }` 显式携带原始字节长度与可选预览，禁止隐式转为 `Text`；
- `TypedValue::DbDefault` 独立于 `Null`；
- `TypedValue::Int64(i64::MAX)`、`TypedValue::UInt64(u64::MAX)`、`TypedValue::Decimal { raw: "12345678901234567890.000100", scale: 6 }` 保持原值、零浮点近似且保留尾随小数位；
- `TypedValue::Temporal { raw, precision, tz_context }` 保留微秒精度与时区上下文；
- `TypedValue::Blob` 与 `TypedValue::Unknown { raw_bytes, dialect_type }` 完整保留非 UTF-8 原始字节序列；
- `ObjectIdentity` 校验：MySQL `schema: None` 与 PostgreSQL `schema: Some("public")` 在同库同名表下判为不同身份；`config_revision` 变化导致身份不等。

#### 3.2.3 边界守卫脚本 `scripts/check-boundaries.sh`

使用 `cargo metadata --manifest-path engine/Cargo.toml --no-deps --format-version 1` 配合 `python3`（VM 与 macOS 均预装）自动校验四类硬规则，任一违规则非零退出：
1. **Rust 内部 Crate DAG 校验**：白名单断言每个内部 crate 允许依赖的内部 crate 集合，严禁出现环或越权边。
2. **Rust 外部禁入依赖校验**：
   - `tableray-domain` 禁止直接或传递依赖 `tokio`、`rustls`、`rusqlite`、`mysql_async`、`tokio-postgres`；
   - 整个 workspace 禁止引入 `openssl-sys`（强制全链路 `rustls`）。
3. **Swift 边界与资产红线校验**：
   - 禁止 `apps/macos/` 内出现 `TableRay-Light-Dark` 引用；
   - 禁止 `apps/macos/Packages/TableRayApp/Sources/` 除 `Services/EngineClient` 外直接 `import TableRayBridge`；
   - 禁止 `TableRayApp` 通过 `Bundle.module` 加载 `TableRayArtwork` 或 `*Template` 图标资源（必须走 `DesignSystem/AppAssets.swift` 的 `Bundle.main`）；
   - 校验 `TableRay.xcodeproj` 中不同时混入 `icon/TableRay.icon` 与 `icon/Classic.xcassets`（满足 `DESIGN.md §2.2` 互斥约束）。

---

### 3.3 子方案 C：macOS 薄壳工程、SwiftPM 业务包与 UniFFI 桥接

#### 3.3.1 目录与包结构（落地 [ADR-0004](adr/0004-thin-xcodeproj-with-local-swiftpm-app-package.md)）

```text
apps/macos/
├── TableRay.xcodeproj/
│   └── project.pbxproj                  # 极薄外壳：仅管入口、Entitlements、三渠道 .xcconfig、icon/ 引用、链接 TableRayApp
├── TableRayShell/
│   ├── TableRayEntry.swift              # @main 入口：读取渠道配置、构造 CoreEngineConfig(data_dir)、挂接 TableRayApp 根视图
│   ├── Info.plist                       # 引用 xcconfig 变量，含 Bundle ID、渠道标识、版权与版本
│   ├── TableRay.entitlements            # 非沙盒独立分发权限（允许出站网络、按需配置 Hardened Runtime 兼容项）
│   └── Config/
│       ├── Debug.xcconfig
│       ├── Beta.xcconfig
│       └── Release.xcconfig
└── Packages/
    ├── TableRayBridge/
    │   ├── Package.swift                # 声明 binaryTarget(TableRayCoreFFI.xcframework) + TableRayBridge Swift 包装 target
    │   ├── Binaries/                    # 本地构建产出的 XCFramework（不直接提交大二进制，由 gen-bindings.sh 构建；仅保留校验清单元数据）
    │   └── Sources/TableRayBridge/
    │       └── Generated/               # 只读：uniffi-bindgen 生成的 Swift 绑定（入库并由 --check 校验零漂移）
    └── TableRayApp/
        ├── Package.swift                # Swift 6.0 严格并发，依赖 TableRayBridge，声明 Resources/ (Bundle.module)
        ├── Sources/TableRayApp/
        │   ├── Resources/
        │   │   └── Localizable.xcstrings # 中英文品牌标语与 M0 欢迎/关于文案（严格对齐 DESIGN.md §1）
        │   ├── App/
        │   │   ├── AppEnvironment.swift  # 三渠道路径、Keychain Service 名解析（绝不硬编码）
        │   │   ├── RootShellView.swift   # M0 最小原生主窗口（展示 TableRayArtwork、中英文标语、引擎版本与当前渠道）
        │   │   └── AboutWindowView.swift # 原生关于窗口（验证浅色/深色外观下 TableRayArtwork 自动切换）
        │   ├── DesignSystem/
        │   │   └── AppAssets.swift       # 唯一 Bundle.main 资产读取入口 + SF Symbol 回退
        │   └── Services/
        │       └── EngineClient.swift    # 唯一 import TableRayBridge 的适配层（封装拉取式长轮询与批次解码）
        └── Tests/TableRayAppTests/
            ├── AppAssetsTests.swift      # 验证无主包图标时回退安全且不崩溃
            ├── ChannelIsolationTests.swift # 验证 Debug/Beta/Release 渠道目录与 Keychain Service 互不冲突
            └── EngineClientTests.swift   # 验证拉取式批次解码、TypedValue 哨兵区分与 S2 性能基准入口
```

> **重要工程说明**：`TableRayBridge` 的静态二进制 `TableRayCoreFFI.xcframework` 体积较大，不应直接提交到 Git 历史；Git 仅跟踪只读的 `Generated/*.swift`、`Generated/*.h`、`Generated/module.modulemap` 与 `bindings/manifest.sha256`（或 `gen-bindings.sh --check` 实时重生成对比）。这样既保证绑定接口变更在 PR diff 中一目了然、防手改漂移，又保持仓库体积轻巧。

#### 3.3.2 `scripts/gen-bindings.sh` 工作流

- **常规模式（macOS）**：
  1. `cargo build --manifest-path engine/Cargo.toml -p tableray-ffi --target aarch64-apple-darwin`（支持 `--release`）；
  2. 通过 `uniffi-bindgen generate --library <libtableray_ffi.dylib> --language swift --out-dir <tmp>` 生成最新 Swift 绑定与 C header；
  3. 用 `xcodebuild -create-xcframework` 组装 `Packages/TableRayBridge/Binaries/TableRayCoreFFI.xcframework`；
  4. 覆盖写入 `Packages/TableRayBridge/Sources/TableRayBridge/Generated/` 并附只读文件头注释 `// AUTO-GENERATED BY scripts/gen-bindings.sh — DO NOT EDIT.`。
- **校验模式（`--check`，macOS 与 Linux 均可支持绑定文本校验）**：
  1. 在临时目录基于当前编译产物重新运行 `uniffi-bindgen generate --library <cdylib/so/dylib> --language swift`；
  2. 对生成的 `.swift`、`.h`、`module.modulemap` 与仓库中 `Packages/TableRayBridge/Sources/TableRayBridge/Generated/` 执行 `diff -ruN`；
  3. 发现任何差异立即非零退出并提示执行 `./scripts/gen-bindings.sh` 重新生成。

---

### 3.4 子方案 D：双库本地 Docker 基座、统一脚本与双轨 CI

#### 3.4.1 本地双库夹具与容器编排（`fixtures/m0/` + `scripts/dev-dbs.sh`）

- **镜像版本严格锁定**：`mysql:8.4.4` 与 `postgres:17.2`（与 `.agents/setup.sh` 及 `dev-landing.md §2.4` 完全一致）。
- **端口分配**（仅绑定 `127.0.0.1`，绝不对局域网暴露）：
  - MySQL 8.4.4：`127.0.0.1:13306`（可通过 `TABLERAY_TEST_MYSQL_PORT` 覆盖）
  - PostgreSQL 17.2：`127.0.0.1:15432`（可通过 `TABLERAY_TEST_PG_PORT` 覆盖）
- **动态自签名 TLS 测试证书生成**（`fixtures/m0/gen-certs.sh`，产物落在被 `.gitignore` 忽略的 `fixtures/.generated/certs/`）：
  - `ca.crt` / `ca.key`：测试根 CA；
  - `server.crt` / `server.key`：含 SAN `DNS:localhost, IP:127.0.0.1` 的合法服务端证书；
  - `server-wrong-host.crt` / `server-wrong-host.key`：由同一 CA 签发但 SAN 仅为 `DNS:wrong-host.tableray.invalid`（用于精确验证 `VerifyFull` 必须失败而 `VerifyCA` 必须通过！）；
  - `untrusted.crt`：独立未知 CA 签发证书（用于验证 `VerifyCA` 必须失败而 `RequiredNoVerify` 必须通过）。
- **双库初始化夹具**（`fixtures/m0/mysql-init.sql`、`fixtures/m0/postgres-init.sql`）：
  - 创建合成库 `tableray_m0`（PostgreSQL 下额外建 `public` 与 `audit` 两个 Schema，验证三层命名空间）；
  - 创建全边界数据类型测试表 `type_matrix`：
    - MySQL 8.4：`BIGINT SIGNED`、`BIGINT UNSIGNED`、`DECIMAL(30,6)`、`VARCHAR`（含 `NULL`、空串 `''`、中文、表情符号）、`DATETIME(6)`、`TIMESTAMP(6)`、`JSON`、`LONGBLOB`（含非法 UTF-8 字节 `0xFF00FE`）、`MEDIUMTEXT`（含 `> 4 KiB` 与 `8 MiB` 样本，可由测试按需插入）、空表 `empty_table`；
    - PostgreSQL 17：`BIGINT`、`NUMERIC(30,6)`、`TEXT`（含 `NULL`、空串 `''`、中文）、`TIMESTAMP(6) WITHOUT TIME ZONE`、`TIMESTAMPTZ(6)`、`BYTEA`、`UUID`、`JSONB`、自定义枚举 `CREATE TYPE order_status_enum AS ENUM ('pending', 'paid', 'cancelled')` 与自定义域/复合类型（专门用于验证未知 OID 原始字节保真）、空表 `empty_table`；
  - 创建两个测试账号：`tableray_rw`（常规读写）与 `tableray_ro`（仅 `SELECT` 权限，验证权限边界与只读场景）。
- **隔离清理**：每个集成测试用例创建/写入的数据均带唯一 `run_tag`（如 `m0_<ulid>`），测试结束（含失败时 `Drop` / teardown）按 `run_tag` 清理；`./scripts/dev-dbs.sh down` 彻底销毁容器与临时卷。

#### 3.4.2 统一脚本入口设计（`scripts/`）

所有脚本统一 `#!/usr/bin/env bash`、`set -euo pipefail` 并 `source "$(dirname "$0")/lib.sh"`；禁止伪造绿灯：

| 脚本 | 职责与核心检查项 | 平台行为与缺失条件处理 |
|---|---|---|
| `scripts/lib.sh` | 公共日志函数（`info`/`warn`/`fail`）、仓库根目录定位、OS/ARCH 检测、命令存在性检查 | 通用 |
| `scripts/doctor.sh` | 检测芯片架构、OS 版本、Xcode 与 Swift 版本、Rust/Cargo/`rustfmt`/`clippy`/`cargo-deny` 版本、Docker 状态与双库镜像、`icon/` 关键文件完整性；在 macOS 上给出 `S1` 主图标方案初步建议（Xcode 26+ 优先 `TableRay.icon`，否则提示验证兜底 `Classic.xcassets`） | 缺失必选工具以非零退出并列出安装指引；Linux 下明确标注「macOS / Xcode 项为非适用（未验证）」 |
| `scripts/dev-dbs.sh` | 支持 `up` / `down` / `status` / `reset`：生成 TLS 测试证书、拉起 `mysql:8.4.4` 与 `postgres:17.2` 容器、等待健康检查就绪并导入 `fixtures/m0/*.sql` | Docker 不可用时立即非零退出，绝不静默跳过 |
| `scripts/gen-bindings.sh` | 默认编译 `tableray-ffi` 并刷新 `Packages/TableRayBridge/` 绑定与 XCFramework；`--check` 仅验证绑定零漂移 | `--check` 支持 Linux & macOS；XCFramework 打包仅限 macOS，非 macOS 调用非 `--check` 模式明确报平台不支持并退出 |
| `scripts/check-boundaries.sh` | 校验 Rust Crate DAG、外部禁入依赖（如 `openssl-sys`、`domain` 禁 `tokio`）、Swift 模块导入边界与 `icon/` 资产红线 | 全平台强制运行 |
| `scripts/check.sh` | **唯一权威验收脚本**：依次执行 `cargo fmt --check` → `cargo clippy --workspace --all-targets -- -D warnings` → `cargo deny check` → `check-boundaries.sh` → `gen-bindings.sh --check` → `cargo test --workspace`；在 macOS 上继续执行 `swiftformat --lint` → `swiftlint --strict` → `swift test`（`TableRayApp`） | 支持 `--engine-only`（供 `engine-linux` CI 显式调用）；默认在非 macOS 运行时完成全部引擎检查后明确提示 macOS Swift 检查「未在当前 Linux 环境执行」 |
| `scripts/test-dbs.sh` | 支持 `--all`（默认）/ `--mysql` / `--pg`：检查目标容器或 CI `services:` 可达性，运行 `tableray-acceptance` 双库集成测试（M0 覆盖 `S3a` 与 `S3b` 全量用例） | 数据库未就绪直接非零退出 |
| `scripts/build-macos.sh` | 支持 Debug（默认）与 `--release`：校验绑定同步后调用 `xcodebuild` 构建 `apps/macos/TableRay.xcodeproj`（scheme `TableRay`） | 非 macOS 直接非零退出 |

#### 3.4.3 双轨 CI 流水线（`.github/workflows/ci.yml`）

严格落地 `dev-landing.md §10.3`：

| Job | Runner | 附加服务 | 执行步骤 |
|---|---|---|---|
| `engine-linux` | `ubuntu-latest` | GitHub `services`: `mysql:8.4.4` + `postgres:17.2`（配合健康检查与 `fixtures/m0/` 初始化） | 安装 `rust-toolchain` + `cargo-deny` → `./scripts/check.sh --engine-only` → `./scripts/test-dbs.sh`（覆盖 `S3a`、`S3b` 核心与精度/取消/只读会话验证；TLS 证书用例在容器开启 TLS 或通过 `dev-dbs.sh` 容器编排执行） |
| `macos-app` | `macos-15`（Apple Silicon） | 无（纯本机编译与包单测，最低成本） | 安装 `rust-toolchain` + `swiftformat` + `swiftlint` → `./scripts/gen-bindings.sh --check` → `./scripts/check.sh` → `./scripts/build-macos.sh` |

---

### 3.5 子方案 E：M0 必过 5 项技术验证尖刺详细实验设计

> 每项尖刺均须严格按照 `docs/agents/verification.md` 留存实测命令、原始指标与选型结论，并落盘为 `docs/adr/0005`～`0009`。

#### 尖刺 S1：主图标双外观方案判定（`docs/adr/0005-app-icon-toolchain-selection.md`）

- **运行环境**：Apple Silicon macOS 15+ 实机（需实际 Xcode 与 Finder / Dock 环境）。
- **验证内容**：
  1. 将 `icon/TableRay.icon/` 独立于 `.xcassets` 挂入 `TableRay.xcodeproj` 主 target，设置 `ASSETCATALOG_COMPILER_APPICON_NAME = TableRay`，同时挂载 `icon/TableRayUI.xcassets`；
  2. 执行 `./scripts/build-macos.sh` 检查编译是否零警告零报错，检查产物 `TableRay.app/Contents/Resources/` 中的图标资源；
  3. 在系统「外观」分别切换 **浅色 / 深色 / 自动**，实测 Finder、Dock、应用切换器（`⌘Tab`）、关于窗口与欢迎页的 `TableRayArtwork` 展示；验证 16 / 32 px 尺寸下三层数据行的两道留白清晰可辨。
- **通过标准**：编译零报错，Finder 与 Dock 随系统外观自动正确切换，且无需任何运行时 Dock 覆写代码。
- **失败回退预案**：若本机 Xcode 版本（如 Xcode 16.x）不支持编译 `.icon` 格式或外观不切换，则将主 target 移除 `icon/TableRay.icon/`、改挂载 `icon/Classic.xcassets/`（择 `AppIconLight` 为默认构建图标），并在 `App/TableRayDockAppearance.swift`（唯一持久根视图豁免文件）中实现运行时 Dock 图标按系统外观切换 `TableRayDockLight` / `TableRayDockDark`；在 ADR 中记录确切 Xcode 版本限制及后续升级切回条件。

#### 尖刺 S2：UniFFI 宽表批次传输与拉取式长轮询基准（`docs/adr/0006-uniffi-batch-encoding-and-polling.md`）

- **运行环境**：Rust 侧基准可在 Linux 先行验证；跨 FFI 到 Swift 解码实测必须在 Apple Silicon macOS 15+（Release 优化构建下）完成。
- **验证内容**：
  1. 在 `tableray-runtime` 构造确定性合成流：`100,000 行 × 20 列`，覆盖全部 `TypedValue` 变体（含 `Null`、`EmptyString`、`UInt64`、`Decimal`、`Temporal`、中文 `Text`、以及 `> 4 KiB` 触发 `Unloaded` 预览的列）；
  2. 通过 `tableray-ffi` 暴露拉取式长轮询 `async next_events(run_id, last_seq)` 与 `read_batch(result_id, cursor, max_rows=512, max_bytes=1_048_576)`；
  3. Swift 侧 `EngineClient` 通过单 `Task` 消费事件并拉取首批（512 行）与全量 10 万行（约 196 批），连续运行 20 轮，分段统计：
     - `T_rust_encode`：Rust 侧组批耗时；
     - `T_ffi_decode`：跨 UniFFI 边界进入 Swift 强类型视图模型就绪耗时；
     - `RSS_delta`：连续 20 轮消费后进程物理内存增量与 Instruments Leaks 检查。
- **通过标准**（对齐 `dev-landing.md §13.2`）：
  - 首批（512 行 × 20 列）跨 FFI 解码至 Swift 可用 `P95 ≤ 40 ms`（为 UI 布局留足 `150 ms` 首屏预算）；
  - 全量 10 万行拉取在途内存受控（遵循 `max_inflight_batches = 2`），20 轮后无内存持续增长或 `Arc` 泄漏；
  - `Task.cancel()` 中断长轮询后立即干净退出，无后台空转。
- **失败回退预案**：按 [ADR-0003](adr/0003-uniffi-pull-event-stream-and-opaque-batch-payload.md)，保持 `EngineClient` 对外强类型 Swift 接口不变，将 `read_batch` 内部载荷从结构化 UniFFI `Record` 切换为紧凑二进制帧（`Vec<u8>` / `Data` + 长度前缀 tag-value 编码），在 Swift `EngineClient` 内直接按偏移解码并复测至 `P95 ≤ 40 ms`。

#### 尖刺 S3a：MySQL 8.4.4 驱动与协议契约实测（`docs/adr/0007-mysql-8-4-driver-and-tls-verification.md`）

- **运行环境**：Linux 或 macOS + Docker `mysql:8.4.4`（可直接在 `engine-linux` CI 跑通）。
- **验证用例矩阵**（全部写入 `tableray-acceptance`）：
  1. **认证与连通**：`caching_sha2_password` 在 TLS 与本地非 TLS 下的握手连通性；错误凭据、不可达主机准确映射为 `Auth` / `Network` 分类错误。
  2. **四档 `tls_policy`（共用 `tableray-transport` `rustls`）**：
     - `VerifyFull` + 合法 CA + 正确主机名 → 通过；
     - `VerifyFull` + 合法 CA + 错误主机名（`server-wrong-host.crt`）→ **必须阻断（零降级）**；
     - `VerifyCA` + 合法 CA + 错误主机名 → 通过；
     - `VerifyCA` + 未知自签名证书（`untrusted.crt`）→ **必须阻断（零降级）**；
     - `RequiredNoVerify` + 未知自签名证书 → 通过（确认仍加密）；
     - `Disabled` + 服务端关闭 TLS 场景 → 通过，服务端强制 `require_secure_transport=ON` 时明确报错不静默改档。
  3. **`TypedValue` 零损解码与零行/多结果集**：读取 `type_matrix` 验证 `BIGINT UNSIGNED` 最大值 `18446744073709551615`、`DECIMAL(30,6)` 尾零、`NULL` vs `''`、`DATETIME(6)` 原始字面值、`LONGBLOB` 非法 UTF-8 字节；验证空表 `empty_table` 返回完整列头且 0 行；验证存储过程或双语句返回多结果集及第二结果集报错保留第一结果。
  4. **防竞态取消（`KILL QUERY`）**：会话 A 绑定 `CONNECTION_ID()` 与 `session_gen` 执行 `SELECT SLEEP(10)`，独立 `Control` 会话核对连接号后发送 `KILL QUERY <pid>`，验证会话 A 收到中断错误、协议流彻底排空后可立即复用执行下一条 `SELECT 1`，且并行会话 B 不受任何影响（连续 20 轮压测零误杀）。
  5. **`ReadOnlyGuard` 服务端纵深只读**：握手后执行 `SET SESSION transaction_read_only = ON` 并回读 `@@SESSION.transaction_read_only == 1`，随后尝试执行写语句被 MySQL 服务端直接拒绝（错误码 `1792` / `ER_CANT_EXECUTE_IN_READ_ONLY_TRANSACTION`）。
- **通过标准**：5 类矩阵 100% 通过，零静默降级、零精度失真、零取消残留。
- **失败回退预案**：若 `mysql_async 0.34.x` 在特定 TLS 校验或自定义二进制协议行解码存在缺陷，记录最小复现并在 `tableray-mysql` 补写驱动适配层或锁定上游补丁版本，闭环后方可进入 M1。

#### 尖刺 S3b：PostgreSQL 17.2 驱动与协议契约实测（`docs/adr/0008-postgres-17-driver-and-extended-query.md`）

- **运行环境**：Linux 或 macOS + Docker `postgres:17.2`（可直接在 `engine-linux` CI 跑通）。
- **验证用例矩阵**（全部写入 `tableray-acceptance`）：
  1. **认证与四档 `tls_policy`**：`SCRAM-SHA-256` 认证通过；与 S3a 完全对称的四档 `tls_policy` 正反例（共用同一 `tableray-transport` `ServerCertVerifier`，验证双驱动 TLS 行为 100% 同构且零静默降级）。
  2. **Extended Query 流式 `RowStream` 与动态类型/未知 OID 零损解码**：
     - 读取 `type_matrix` 验证 `BIGINT`、`NUMERIC(30,6)`（不借 `f64`）、`TIMESTAMP(6)` 原始字面值、`TIMESTAMPTZ(6)` 带会话时区、`BYTEA`、`UUID`、`JSONB`、`NULL` vs `''`；
     - 读取自定义枚举 `order_status_enum` 与自定义复合类型列，验证通过 `Row::columns()` + 自定义 `FromSql` 原始字节提取器零崩溃解码为 `TypedValue::Unknown { raw_bytes, dialect_type }`；
     - 验证 `empty_table` 零行返回完整列元数据；验证 `public` 与 `audit` 双 Schema 同名表携带独立 `ObjectIdentity.schema`。
  3. **协议级取消（`CancelToken` + `pg_cancel_backend`）**：会话 A 执行 `SELECT pg_sleep(10)`，通过 `client.cancel_token().cancel_query(tls)` 经同等 TLS 通道取消（并验证备选独立 `Control` 会话 `pg_cancel_backend(pid)`），确认返回 `57014` (`query_canceled`)、会话 A 恢复可执行 `SELECT 1`，并行会话 B 零受扰（连续 20 轮）。
  4. **`ReadyForQuery` 事务中止态（`InTransactionAborted`）**：在 `Query` 会话执行 `BEGIN; SELECT 1/0;` 后，确认驱动/状态机准确感知进入 `InTransactionAborted`（后续语句返回 `25P02` `in_failed_sql_transaction`），执行 `ROLLBACK` 后准确回到 `AutoCommit` 并恢复正常查询。
  5. **`ReadOnlyGuard` 服务端纵深只读**：握手后执行 `SET SESSION CHARACTERISTICS AS TRANSACTION READ ONLY` 并回读 `SHOW default_transaction_read_only == "on"`，随后尝试执行写语句被 PostgreSQL 服务端拒绝（SQLSTATE `25006` `read_only_sql_transaction`）。
- **通过标准**：5 类矩阵 100% 通过，所有标准查询走 Extended Query 协议，未知 OID 零崩溃，事务中止态与取消状态精确无误。
- **失败回退预案**：若 `tokio-postgres` 对某些特殊 OID 二进制编码或 `ReadyForQuery` 状态字节暴露不足，在 `tableray-postgres` 内补充自定义原始 `RawBytesValue` 解码器或通过轻量事务状态探针 + `SQLSTATE 25P02` 双重校验闭环，记录于 ADR。

#### 尖刺 S4：AppKit `NSTableView` 200 列 × 10 万行滚动基准（`docs/adr/0009-nstableview-wide-grid-performance.md`）

- **运行环境**：Apple Silicon macOS 15+ 实机（Release 构建，外接或内建 60 Hz+ 显示器，配合 Instruments Time Profiler / Core Animation FPS 采样）。
- **验证内容**：
  1. 在 `TableRayApp` 内部构建一个仅在 Debug/Benchmark 模式可打开的隔离基准窗口（或独立 SwiftPM Benchmark Harness，不污染正式菜单），使用 `NSTableView`（View-based + 视图复用 + `monospacedDigit` 排版）；
  2. 绑定 `100,000 行 × 200 列` 合成网格数据，其中第 5、50、150 列包含 `8 MiB` 长值（按契约以 `Unloaded { byte_len: 8_388_608, preview: "已省略 (8.0 MiB · 点击加载)" }` 呈现，严禁在表格渲染路径触碰全量 8 MiB 字符串）；
  3. 自动驱动纵向与横向连续滚动 `30 s`（60 Hz 目标），采集每帧主线程耗时分布（`P50 / P95 / P99 / Max`）、峰值物理内存与首屏从数据就绪到首帧渲染完成的耗时。
- **通过标准**（对齐 `blueprint.md §12.2` & `dev-landing.md §13.2`）：
  - 60 Hz 连续滚动 `30 s` 主线程帧耗时 `P95 ≤ 20 ms`；
  - 全程零次 `> 100 ms` 主线程停顿；
  - 横向滚动跨越 200 列流畅无明显卡顿；
  - 叠加 `S2` 首批跨 FFI 耗时后，首屏总延迟满足 `≤ 150 ms` 预算。
- **失败回退预案**：
  1. 第一级优化：启用 `NSTableView` 严格列/行视图复用池、关闭动态行高自动重算（固定舒适 `28 pt` / 紧凑 `23 pt`）、横向仅渲染可视列范围（虚拟列裁剪）并禁用离屏单元格富文本排版；
  2. 第二级兜底：若第一级优化后 `P95` 仍超 `20 ms` 或存在 `> 100 ms` 停顿，则在 `ADR-0009` 中正式立项「局部自绘网格主体（CoreText / Metal-backed `NSView`）+ 保留 AppKit 滚轴与表头」方案，并在 M1 前确定界面实现边界。

---

## 4. 分步实施计划（开发卡拆解）

按 `AGENTS.md`「每次聚焦单张开发卡或单个技术尖刺」原则，将 M0 拆分为 **9 张微任务卡**，总参考工时 `23～35 h`：

| 卡号 | 对应蓝图/尖刺 | 核心交付物 | 前置依赖 | 可执行环境 | 参考工时 | 验收证据 |
|---|---|---|---|---|---:|---|
| **M0-01** | `D00a` 工具链与守卫配置 | `rust-toolchain.toml`、`engine/deny.toml`、`.gitignore` 补全、`.swiftformat`、`.swiftlint.yml`（4 条 `DESIGN.md` 自定义规则）、`scripts/lib.sh`、`scripts/doctor.sh` | 无 | Linux / macOS | 2～3 h | `./scripts/doctor.sh` 真实输出当前环境版本与缺项，不伪造结果 |
| **M0-02** | `D00b` Rust 7-Crate 骨架与边界守卫 | `engine/Cargo.toml` + 7 crate 最小骨架、`tableray-domain` 领域契约与 `TypedValue`/`ObjectIdentity` 单测、`scripts/check-boundaries.sh` | M0-01 | Linux / macOS | 3～5 h | `cargo test --workspace`、`clippy -D warnings`、`cargo deny check`、`check-boundaries.sh` 全绿 |
| **M0-03** | `D00c` 双库 Docker 基座与共用 `rustls` | `fixtures/m0/`（TLS 证书脚本 + MySQL 8.4 / PG 17 合成初始化 SQL）、`scripts/dev-dbs.sh`、`scripts/test-dbs.sh`、`tableray-transport` 四档 `ServerCertVerifier` 与单测 | M0-02 | Linux + Docker / macOS + Docker | 3～5 h | `./scripts/dev-dbs.sh up` 成功拉起双库并导入夹具，`tableray-transport` 单测全绿 |
| **M0-04** | **`S3a`** MySQL 8.4.4 驱动尖刺 | `tableray-mysql` 最小驱动与 `TypedValue` 解码、`tableray-acceptance` MySQL 5 类测试矩阵、沉淀 `docs/adr/0007-*.md` | M0-03 | Linux + Docker / macOS + Docker | 3～5 h | `./scripts/test-dbs.sh --mysql` 全量通过（含四档 TLS 零降级、`KILL QUERY` 20 轮、只读会话） |
| **M0-05** | **`S3b`** PostgreSQL 17.2 驱动尖刺 | `tableray-postgres` 最小驱动（Extended Query + 未知 OID + `CancelToken` + `InTransactionAborted`）、`tableray-acceptance` PG 5 类测试矩阵、沉淀 `docs/adr/0008-*.md` | M0-03 | Linux + Docker / macOS + Docker | 3～5 h | `./scripts/test-dbs.sh --pg` 全量通过（含四档 TLS 零降级、未知 OID、`InTransactionAborted`、取消 20 轮） |
| **M0-06** | `D00d` + **`S1`** macOS 薄壳与主图标尖刺 | `apps/macos/TableRay.xcodeproj`、`TableRayShell/`（三渠道 `.xcconfig`）、`Packages/TableRayApp/`（`Localizable.xcstrings`、`AppAssets.swift`、最小原生主窗/关于窗、`TableRayAppTests`）、接入 `icon/` 并实测 **S1** → `docs/adr/0005-*.md` | M0-01 | Apple Silicon macOS 15+ | 3～5 h | `xcodebuild` 干净构建、可启动原生窗口、明暗外观截图、渠道隔离与资产单测通过、`S1` 结论入 ADR |
| **M0-07** | `D00e` + **`S2`** UniFFI 绑定与宽表批次尖刺 | `tableray-ffi` `uniffi` 导出、`scripts/gen-bindings.sh`（含 `--check`）、`Packages/TableRayBridge/`、`EngineClient.swift`、实测 **S2** `10 万行 × 20 列` 批次延迟与内存 → `docs/adr/0006-*.md` | M0-02, M0-06 | Linux（Rust/bindgen 校验）+ macOS 实机（Swift 端实测） | 2～4 h | `gen-bindings.sh --check` 零漂移，`S2` 首批跨 FFI `P95 ≤ 40 ms`、20 轮无泄漏 |
| **M0-08** | **`S4`** `NSTableView` 200 列滚动尖刺 | 隔离基准视图跑通 `200 列 × 10 万行 + 8 MiB Unloaded` 连续 30 s 60 Hz 滚动采样 → `docs/adr/0009-*.md` | M0-06 | Apple Silicon macOS 15+ | 2～4 h | `P95 ≤ 20 ms`、无 `> 100 ms` 掉帧，数据与截图入 ADR（不达标则执行回退预案并复测） |
| **M0-09** | `D00f` 统一门禁、双轨 CI 与 M0 收口 | `scripts/check.sh`、`scripts/build-macos.sh`、`.github/workflows/ci.yml`（`engine-linux` + `macos-app`）、`docs/ops/third-party-licenses.md`、`docs/acceptance/D00.md`、更新本文件台账 | M0-04, M0-05, M0-07, M0-08 | Linux + macOS + GitHub Actions | 2～3 h | 本地 `./scripts/check.sh` 与 `./scripts/test-dbs.sh` 全绿，双轨 CI 首跑全绿，`D00` 验收归档 |

### 4.1 跨平台推进节奏建议

- **第一波（当前 Linux 远程环境即可 100% 实测落地）**：依次推进 `M0-01 → M0-02 → M0-03 → M0-04 (S3a) → M0-05 (S3b)`，并提前编写 `M0-07` 的 Rust 侧 `tableray-ffi` 与 `gen-bindings.sh --check` 及 `M0-09` 的 `engine-linux` CI 轨道。这样在不占用 macOS 实机时间的情况下，先将整个 Rust 双库核心骨架、TLS 四档校验、精度解码、取消与只读护栏彻底跑通并由自动化测试钉死。
- **第二波（Apple Silicon macOS 15+ 实机落地）**：拉取同一分支，运行 `./scripts/doctor.sh` 实测本机 Xcode 版本，依次完成 `M0-06 (S1) → M0-07 (S2 实机计时) → M0-08 (S4 滚动采样) → M0-09 (macos-app 构建与全量门禁)`。
- **诚实交付红线**：在第一波仅运行于 Linux 环境时，所有依赖 macOS/Xcode/AppKit 的项目（`S1`、`S2` Swift 端耗时、`S4`、`build-macos.sh`）在台账中必须明确标为「`未验证（待 macOS 实机）`」，绝不提前标记 M0 完成。

---

## 5. M0 准出门禁（进入 M1 的 Go / No-Go 清单）

进入 M1（`D01–D06`）前，以下全部条目须为**真实通过**，任一未过即阻断进入 M1：

1. **构建与单测零失败**：
   - [ ] `./scripts/doctor.sh` 在 macOS 15+ Apple Silicon 实机输出完整工具链版本记录；
   - [ ] `./scripts/check.sh` 一次运行全绿（`rustfmt`、`clippy -D warnings`、`cargo-deny`、`check-boundaries.sh`、`gen-bindings.sh --check`、`cargo test --workspace`、`swiftformat --lint`、`swiftlint --strict`、`swift test`）；
   - [ ] `./scripts/build-macos.sh` 干净构建产出可启动的 `TableRay.app`（原生空窗口可正常启动、显示中英文标语与 `TableRayArtwork`，浅色/深色外观正确）；
   - [ ] 三渠道隔离验证通过：`Debug` / `Beta` / `Release` 具备不同 Bundle ID、Keychain Service 与 `Application Support` 目录名。
2. **双库真实集成与契约闭环**：
   - [ ] `./scripts/dev-dbs.sh up && ./scripts/test-dbs.sh` 对 `mysql:8.4.4` 与 `postgres:17.2` 全量通过；
   - [ ] 双库四档 `tls_policy`（`VerifyFull` / `VerifyCA` / `RequiredNoVerify` / `Disabled`）正反例 100% 通过、零静默降级；
   - [ ] 双库 `ReadOnlyGuard` 服务端只读会话拒绝写操作、双库取消 20 轮零误杀、PostgreSQL 未知 OID 零崩溃且 `InTransactionAborted` 精确识别。
3. **5 项 M0 核心尖刺全部定案入库**：
   - [ ] `S1` 主图标方案已实机验证并落盘 `docs/adr/0005-*.md`；
   - [ ] `S2` UniFFI 宽表批次 `P95 ≤ 40 ms`（或已切换紧凑二进制帧达标）并落盘 `docs/adr/0006-*.md`；
   - [ ] `S3a` MySQL 8.4.4 驱动实测通过并落盘 `docs/adr/0007-*.md`；
   - [ ] `S3b` PostgreSQL 17.2 驱动实测通过并落盘 `docs/adr/0008-*.md`；
   - [ ] `S4` `NSTableView` 200 列滚动 `P95 ≤ 20 ms` 且无 `> 100 ms` 卡顿（或已定案自绘回退）并落盘 `docs/adr/0009-*.md`。
4. **CI、合规与文档闭环**：
   - [ ] `.github/workflows/ci.yml` 双轨（`engine-linux` + `macos-app`）全部绿灯；
   - [ ] `docs/ops/third-party-licenses.md` 初版建立且 `cargo-deny` 零 GPL/AGPL 引入；
   - [ ] `docs/acceptance/D00.md` 验收记录归档完整，无真实凭据、无个人库信息、无 `TableRay-Light-Dark/` 引用。

---

## 6. M0 关键风险与缓解预案

| 风险 | 触发信号 | M0 内应对动作 |
|---|---|---|
| `uniffi 0.28.x` 在 Rust `1.101.0` / Edition 2024 或 Swift `6.0` 严格并发下产生编译警告或 `Sendable` 冲突 | `M0-07` 生成代码在 Swift 6 模式下报并发错误 | 在 `M0-07` 锁定兼容补丁版（或评估 `uniffi 0.29.x` 并同步更新 `dev-landing.md §2.2`），在 `TableRayBridge` 包配置最小显式 `@preconcurrency` 隔离，绝不放宽 `TableRayApp` 的 Swift 6 严格并发模式 |
| `mysql_async 0.34.x` 与 `tokio-postgres-rustls 0.13.x` 依赖不同主版本的 `rustls`（例如 `0.22` vs `0.23`）导致 `tableray-transport` 无法共用同一个 `ClientConfig` | `M0-03` / `M0-04` 编译报 `rustls` 类型不匹配 | 在 `M0-03` 落地前先用 `cargo tree -p rustls` 核对双驱动依赖的 `rustls` 主版本；必要时在 `dev-landing.md §2.2` 同步锁定相互兼容的驱动补丁版本（如 `mysql_async 0.35+`），确保 `tableray-transport` 只有单一 `rustls` 版本 |
| CI `ubuntu-latest` 的 GitHub `services:` 容器默认未启用自定义 TLS 证书，导致 `S3a/S3b` 的 `VerifyFull`/`VerifyCA` 负例在 `services:` 模式难直接跑通 | `M0-09` CI 联调 TLS 用例失败 | `engine-linux` 轨道内直接使用 `scripts/dev-dbs.sh up`（`ubuntu-latest` 自带 Docker daemon）挂载 `fixtures/.generated/certs/` 启动带自定义证书的双库容器，或在 `services:` 之外单独跑 TLS 测试阶段，确保本地与 CI 测试语义 100% 一致 |
| 缺少 macOS 实机导致 `S1/S2/S4` 暂挂 | 仅在 Linux 环境推进完 `M0-01`～`M0-05` | 在第 7 节台账如实标为「待 macOS 实机验证」，不越级开发 M1 UI，等实机完成 `M0-06`～`M0-08` 后再开启 M1 |
| `TableRay.xcodeproj` 在无 Xcode 环境下难以手工维护 `.pbxproj` | Linux 环境尝试创建 `.xcodeproj` 易出 UUID/签名格式错误 | `TableRay.xcodeproj` 的首次创建与 `icon/` 挂载留待 `M0-06` 在 macOS 实机用 Xcode 完成（`TableRayApp` 的纯 Swift 逻辑与 `Package.swift` 可先行定义清晰接口），确保工程文件 100% 合规 |

---

## 7. M0 执行追踪台账（每轮交付后原位更新）

> 本节用于落实 `AGENTS.md`「每轮完成后在当前阶段计划文档（`plan-*.md`）更新完成状态、实测证据与阻断项」要求。

### 7.1 开发卡状态表

| 卡号 | 任务名称 | 状态 | 完成日期 | 关键产出 / ADR | 实测命令与结果摘要 | 阻断项 / 备注 |
|---|---|---|---|---|---|---|
| `M0-01` | 工具链锁定与 `doctor.sh` | `已完成` | `2026-12-26` | `rust-toolchain.toml`、`engine/deny.toml`、`.swiftformat`、`.swiftlint.yml`、`scripts/lib.sh`、`scripts/doctor.sh`（commit `4e01639`） | `./scripts/doctor.sh` 0 blocking issues（Linux 引擎环境就绪，macOS/Xcode 标 N/A） | 无 |
| `M0-02` | Rust 7-Crate 骨架与边界守卫 | `已完成` | `2026-12-26` | `engine/` 7-crate 骨架、`tableray-domain` 契约与单测、`scripts/check-boundaries.sh`（commit `88c3ade`） | `fmt` / `clippy -D warnings` / `cargo test` / `cargo-deny` / `check-boundaries.sh` 全绿 | 无 |
| `M0-03` | 双库 Docker 基座与共用 `rustls` | `已完成` | `2026-12-26` | `fixtures/m0/*`、`scripts/dev-dbs.sh`、`scripts/test-dbs.sh`、`tableray-transport` 四档 `rustls`（commit `d9c73a8`） | `./scripts/dev-dbs.sh up` 启动 `mysql:8.4.4` + `postgres:17.2` TLS 容器成功，`cargo-deny` 与单测全绿 | 无 |
| `M0-04` | `S3a` MySQL 8.4.4 驱动尖刺 | `已完成` | `2026-12-26` | `tableray-mysql`、`mysql_starttls.rs`、`mysql_s3a.rs`、[ADR-0007](adr/0007-mysql-8-4-driver-and-tls-verification.md)（commit `06ed116`） | `./scripts/test-dbs.sh --mysql` 5/5 矩阵全部通过（`1.08s`，含四档 TLS 6 组正反例、精度/多结果集部分失败、`KILL QUERY` 20 轮、`ReadOnlyGuard` 1792） | 无（已同步 `dev-landing.md` 锁定 `mysql_async 0.36.x`） |
| `M0-05` | `S3b` PostgreSQL 17.2 驱动尖刺 | `已完成` | `2026-12-26` | `tableray-postgres`、`postgres_s3b.rs`、[ADR-0008](adr/0008-postgres-17-driver-and-extended-query.md)（commit `988788d`） | `./scripts/test-dbs.sh --pg` 5/5 矩阵全部通过（`2.71s`，含四档 TLS 6 组、Extended Query + 未知 OID、`CancelToken` 20 轮 + `pg_cancel_backend`、`InTransactionAborted 25P02`、`ReadOnlyGuard 25006`） | `RUSTSEC-2026-0385`（`ctutils 0.4.2`）受 `rustc 1.85.0` MSRV 约束，已在 `engine/deny.toml` 与 `ADR-0008` 显式登记追踪 |
| `M0-06` | `D00d` + `S1` macOS 薄壳与主图标尖刺 | `未验证（待 macOS 实机）` | — | 拟落 `apps/macos/TableRay.xcodeproj`、`TableRayApp`、`docs/adr/0005-*.md` | — | **阻断**：当前环境为 Linux x86_64，需 Apple Silicon macOS 15+ 与 Xcode 实机创建 `.xcodeproj` 并实测 `icon/TableRay.icon` |
| `M0-07` | `D00e` + `S2` UniFFI 绑定与宽表批次尖刺 | `部分完成（Rust/绑定已完成；Swift 实机待验）` | `2026-12-26` | `tableray-ffi` UniFFI v1、`SyntheticStreamRegistry`、`scripts/gen-bindings.sh`、`Packages/TableRayBridge/`、`s2_bench.rs`（commit `2fcb324`） | `./scripts/gen-bindings.sh --check` 零漂移；`--suite s2-rust` Release 首批 Rust 侧 `P50=0.98ms / P95=1.37ms`（20 轮） | **阻断**：需 macOS 实机编译 `TableRayCoreFFI.xcframework` 并实测 Swift 侧跨 FFI 解码 `P95 ≤ 40ms` 与零泄漏，随后落盘 `docs/adr/0006-*.md` |
| `M0-08` | `S4` `NSTableView` 200 列滚动尖刺 | `未验证（待 macOS 实机）` | — | 拟落 `docs/adr/0009-*.md` | — | **阻断**：需 Apple Silicon macOS 15+ 实机运行 AppKit `NSTableView` 60 Hz 30 s 滚动采样 |
| `M0-09` | 统一 `check.sh`、双轨 CI 与 `D00` 收口 | `部分完成（Linux 轨道完成；macOS 轨道待验）` | `2026-12-26` | `scripts/check.sh`、`scripts/build-macos.sh`、`.github/workflows/ci.yml`、[third-party-licenses.md](ops/third-party-licenses.md)、[D00.md](acceptance/D00.md) | `./scripts/check.sh`（引擎全绿）与 `./scripts/test-dbs.sh --all` 全绿 | 待 macOS 实机跑通完整 `check.sh`、`build-macos.sh` 及 `macos-app` CI 轨道 |

### 7.2 实测环境与指标汇总

- **Linux 引擎验证环境（历史基线）**：`Linux x86_64`（Ubuntu 24.04 DevBox），`rustc 1.85.0`（Edition 2024），`cargo 1.85.0`，`cargo-deny 0.22.3`，`Docker 29.10.0`（`mysql:8.4.4` + `postgres:17.2`）。
- **Rust `1.101.0` 升级复验环境（`2026-12-26`）**：Apple Silicon `arm64`（macOS `26.2`），`rustc 1.101.0 (4fe83d837 2026-12-22)`，`cargo 1.101.0`；已实测通过 `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`./scripts/check-boundaries.sh`、`./scripts/gen-bindings.sh --check`（顺带修复 macOS Bash 3.2 空数组展开兼容性）、`cargo test --workspace`（14/14 通过）；`cargo deny check`（本机未安装 `cargo-deny`）与双库容器集成（`./scripts/test-dbs.sh`）在 `1.101.0` 上**未验证**。
- **macOS 实机 UI/Xcode 验证环境**：`未验证（待补齐 cargo-deny 及 M0-06～M0-09 后填写完整 ./scripts/doctor.sh 与构建结果）`。
- **尖刺实测关键指标**：
  - `S1` 主图标方案：`未验证（待 macOS 实机）`
  - `S2` 首批跨 FFI 耗时（目标 `P95 ≤ 40 ms`）：Rust 侧组批实测 **`P50 = 0.98 ms / P95 = 1.37 ms / Max = 2.42 ms`**（Release，20 轮，196 批/轮）；Swift 跨 FFI 解码 `未验证（待 macOS 实机）`
  - `S3a` MySQL 8.4.4 矩阵通过率：**`5/5 (100%)`**（`1.08s`，见 [ADR-0007](adr/0007-mysql-8-4-driver-and-tls-verification.md)）
  - `S3b` PostgreSQL 17.2 矩阵通过率：**`5/5 (100%)`**（`2.71s`，见 [ADR-0008](adr/0008-postgres-17-driver-and-extended-query.md)）
  - `S4` `NSTableView` 60 Hz 30 s 滚动帧耗时（目标 `P95 ≤ 20 ms`，最大停顿 `≤ 100 ms`）：`未验证（待 macOS 实机）`

### 7.3 当前阻断项与风险记录

1. **M0 准出唯一环境阻断项**：本轮在 Linux x86_64 环境已将全部 Rust 引擎、双库 Docker 集成（`S3a`、`S3b`）、UniFFI Swift 绑定生成与漂移守卫、双轨 CI 及 `S2` Rust 侧基准 100% 跑通；进入 M1 前必须在 **Apple Silicon macOS 15+ 实机**依次补齐 `M0-06 (S1)` → `M0-07 Swift 端 (S2)` → `M0-08 (S4)` → `M0-09 (build-macos.sh)` 并落盘 `ADR-0005` / `ADR-0006` / `ADR-0009`。
2. **工具链追踪项**：已于 `2026-12-26` 将项目锁定 Rust 工具链由 `1.85.0` 升级至 `1.101.0`（同步清理 Cargo 1.101 `unused_workspace_dependencies` 与 Clippy 1.101 `collapsible_if` 告警）；原受 `rustc 1.85.0` 约束的 `ctutils 0.4.2`（`RUSTSEC-2026-0385`）与 `mysql_async 0.36.2` 现已解除 MSRV 限制，留待后续专门依赖升级卡更新 `Cargo.lock` 并移除 `engine/deny.toml` 豁免。
