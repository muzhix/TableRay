# TableRay 技术落地方案（dev-landing.md）

> 基于 `blueprint.md` V1.2 与 `DESIGN.md` V1.1 的可执行工程架构、双引擎技术栈锁定、模块边界守卫、`M0` 技术验证与分阶段实施计划

| 元信息 | 内容 |
|---|---|
| **文档版本** | `Dev Landing V1.2` |
| **编制日期** | `2026-12-26`（同步工程压力评审 Q1–Q12 定型：新增 `tableray-transport`、UniFFI 长轮询与可换批次载荷、薄 `.xcodeproj` + SwiftPM 业务包与资源边界、PG Extended Query、强类型方言扩展枚举、真实 TCP 故障注入代理、OpenSSH `SSH_ASKPASS`、渠道环境硬隔离、Linux/macOS 双轨 CI 与 Just-In-Time 尖刺准入） |
| **权威层级** | `blueprint.md > DESIGN.md > dev-landing.md > plan-*.md > code` |
| **依据文档** | [blueprint.md](file:///Users/hanbd/Code/project-tableray/TableRay/blueprint.md)（V1.2） · [DESIGN.md](file:///Users/hanbd/Code/project-tableray/TableRay/DESIGN.md)（V1.1） · [GLOSSARY.md](file:///Users/hanbd/Code/project-tableray/TableRay/GLOSSARY.md) · [ADR-0001](file:///Users/hanbd/Code/project-tableray/TableRay/docs/adr/0001-row-level-loaded-column-conflict-verification.md) · [ADR-0002](file:///Users/hanbd/Code/project-tableray/TableRay/docs/adr/0002-verification-items-and-object-write-gating.md) · [ADR-0003](file:///Users/hanbd/Code/project-tableray/TableRay/docs/adr/0003-uniffi-pull-event-stream-and-opaque-batch-payload.md) · [ADR-0004](file:///Users/hanbd/Code/project-tableray/TableRay/docs/adr/0004-thin-xcodeproj-with-local-swiftpm-app-package.md) |
| **工程参考来源** | [需求.md](file:///Users/hanbd/Code/project-tableray/TableRay/需求.md)（v3 工程布局与开发卡） · [icon/](file:///Users/hanbd/Code/project-tableray/TableRay/icon)（已提取的正式图标资产） |
| **文档状态** | `已定型` |

> 本文档不重复定义产品语义与视觉规范；所有业务规则以 `蓝图 §x.y` 为准，所有界面与图标规范以 `DESIGN.md §x.y` 为准。

---

## 1. 落地目标与边界

### 1.1 落地目标

以「一位开发者长期维护 + AI 辅助研发」为现实投入约束，按 `M0 → M6` 交付 **TableRay 1.0（macOS 15+ Apple Silicon 原生客户端 + 独立 Rust 核心引擎 + MySQL 8.4 与 PostgreSQL 17 双引擎首发适配）**，完整通过 `蓝图 §14` 的 `T01–T06` 双库端到端验收及第 12 章性能/耐久性基线。

### 1.2 首期范围（1.0）

| 做（1.0 必交付） | 不做（首期明确排除 / 后置） |
|---|---|
| Apple Silicon（`arm64`）macOS 15.0+ 原生应用，独立静态链接 Rust 核心引擎 | Intel（`x86_64`）通用包、Windows / Linux 桌面客户端 |
| **MySQL 8.4** 与 **PostgreSQL 17** 固定补丁版本双引擎驱动与方言适配（含 PG `database.schema.table` 三层命名空间、TLS 四档、OpenSSH 隧道） | MySQL 8.0 / MariaDB、PostgreSQL 14–16 旧版验证、SQLite、Redis、时序库驱动 |
| `T01–T04`、`T06` 双库完整日常开发闭环 + `T05` 同方言同版本结构比较与迁移脚本导出 | 跨异构方言结构比较（MySQL ↔ PG）、跨环境结构一键直写、T07 跨库数据同步、ER 建模、原生备份还原封装 |
| 单进程无本地常驻服务、离线启动、本地 SQLite 单写、Keychain 凭据隔离 | 本地 HTTP 守护进程、云账号/云同步、团队协作、数据看板与通用报表 |
| 独立无界面验收二进制（`tableray-acceptance`）验证双引擎与 UI 完全解耦 | 面向终端用户分发的独立 `tableray-cli` 与 `tableray-mcp`（保留同契约扩展位） |
| 编译期双驱动与方言注册、UniFFI 自动生成 Swift 绑定 | 运行时动态插件 ABI、第三方扩展商店 |
| Developer ID 签名、公证、`.dmg` 独立分发与手动更新 | App Store 沙盒版、首版自动更新框架（Sparkle 待安装恢复验证通过后评估） |

### 1.3 技术边界

1. **进程形态边界**：桌面端与 Rust 核心引擎采用**进程内静态库（XCFramework）集成**，不启动本地监听端口或常驻后台进程（SSH 隧道除外，仅按需绑定 `127.0.0.1` 临时高端口并随会话租约销毁）。
2. **Swift / Rust 职责与系统安全边界**（对齐 `蓝图 §1.1`）：
   - Swift 侧只承接窗口、焦点、快捷键、`NSTableView`/`NSTextView` 渲染、Keychain 读写、系统文件面板（`NSOpenPanel`/`NSSavePanel`）授权与 `NSStatusItem`；禁止主线程阻塞 I/O、禁止逐单元格跨 FFI、禁止由显示文本反推写入 SQL。
   - Rust 侧是连接真实状态、原始 `TypedValue`、取消代次、事务状态、变更计划、待核实项与本地 SQLite 的**唯一真源与唯一写入方**；严禁导入 AppKit、链接 Apple `Security.framework` 或依赖任何 UI 对象；握手接收的 `EphemeralCredential` 使用 `zeroize` 在握手结束或出错时立即擦除内存。
3. **资产与运行环境隔离边界**：
   - macOS 主 target 仅引用仓库根 `icon/` 下的正式资产（`DESIGN.md §2.2`），严禁引用 `.gitignore` 中的临时包 `TableRay-Light-Dark/`；
   - `Debug` / `Beta` / `Release` 三套渠道从 `M0` 起严格隔离 Bundle ID 后缀、Keychain Service 名与 `Application Support` 数据目录，核心引擎显式接收 `data_dir` 参数（无界面测试强制指向临时目录）。
4. **测试数据红线**：所有自动化测试、性能基准与开发验证仅对接本机 Docker 临时 MySQL 8.4 / PostgreSQL 17 容器及 `fixtures/` 合成数据，严禁读取个人 Keychain 或个人业务库。

### 1.4 非功能目标

| 指标 | 目标（对齐 `蓝图 §12.2`） | 验收阶段 |
|---|---|---|
| 无连接冷启动至可操作 | 中位数 $\le 1.5\text{ s}$，空闲物理内存 $\le 180\text{ MiB}$ | `M1` 基线采样，`M6` 发布门禁 |
| $10\text{ 万行} \times 20\text{ 列}$ 首屏可交互 | 引擎首批可读至首屏可交互 $P95 \le 150\text{ ms}$ | `M0 (S2/S4)` 验证，`M1` 端到端实测 |
| $60\text{ Hz}$ 连续滚动 $30\text{ s}$ | $P95$ 帧耗时 $\le 20\text{ ms}$，无 $> 100\text{ ms}$ 主线程停顿 | `M0 (S4)` 验证，`M6` 回归 |
| $200\text{ 列} + 8\text{ MiB}$ 长值 | 横向导航可用，展开不阻塞输入，不误写预览 | `M1` 原型，`M3` 编辑回归 |
| $100\text{ 万行}$ 流式导出（$256\text{ B/行}$） | 增量物理内存峰值 $\le 128\text{ MiB}$，行数与边界值全一致 | `M1` 基准样例，`M3` 正式门禁 |
| $100$ 轮并发取消与会话关闭 | 零误取消、零遗留控制任务、连接与句柄完全回落 | `M1` 压测，`M6` 耐久回归 |
| 正确性与安全零缺陷门禁 | 数据误写、精度损失、凭据泄漏、未知提交自动重试四项均为 `0` | `M3` 起逐阶段阻断发布 |

---

## 2. 技术选型

### 2.1 总览

```mermaid
flowchart LR
    subgraph App["macOS 原生壳层 (薄 .xcodeproj + TableRayApp SwiftPM 包)"]
        UI["SwiftUI + Observation 工作区"]
        AK["AppKit (NSTableView / NSOutlineView / NSTextView)"]
        Menu["NSStatusItem 菜单栏控制器"]
        Svc["Swift AppServices (EngineClient / CommandRegistry / Keychain)"]
    end

    subgraph Bridge["进程内 FFI 边界 (拉取式长轮询 + 批次传输)"]
        UniFFI["TableRayBridge (UniFFI 生成 Swift 绑定 + XCFramework)"]
    end

    subgraph Engine["Rust 核心引擎 (Edition 2024)"]
        FFI["tableray-ffi (组装与异步桥接)"]
        RT["tableray-runtime (会话 / 计划 / 差异 / 导出 / 任务 / SQLite)"]
        DOM["tableray-domain (OPEN · 类型 / 身份 / 能力 / SPI / 错误)"]
        TR["tableray-transport (rustls 四档校验 + OpenSSH 隧道)"]
        MYSQL["tableray-mysql (mysql_async + MySQL 8.4 方言)"]
        PG["tableray-postgres (tokio-postgres + PostgreSQL 17 方言)"]
    end

    subgraph External["系统与外部依赖"]
        KC["Apple Keychain Services"]
        SQLite["本地 SQLite 3 (WAL 单写)"]
        SSH["系统 OpenSSH 隧道 (按需)"]
        DB["MySQL 8.4 / PostgreSQL 17 实例"]
    end

    UI --> Svc
    AK --> Svc
    Menu --> Svc
    Svc --> KC
    Svc --> UniFFI
    UniFFI --> FFI
    FFI --> RT
    FFI --> MYSQL
    FFI --> PG
    RT --> DOM
    MYSQL --> TR
    MYSQL --> DOM
    PG --> TR
    PG --> DOM
    TR --> DOM
    RT --> SQLite
    TR --> SSH
    MYSQL --> DB
    PG --> DB
    SSH --> DB
```

### 2.2 核心引擎与驱动选型（Rust）

| 类别 | 选型与锁定版本 | 选用原因与约束 |
|---|---|---|
| 工具链与版本 | **Rust `1.101.0`（Edition 2024）**，`rust-toolchain.toml` 锁定 | 稳定支持异步 trait、严格借用检查与现代标准库；全员/CI 零漂移 |
| 异步运行时 | **`tokio` `1.43.x`**（`rt-multi-thread`, `net`, `time`, `sync`, `fs`） | 成熟的多线程异步调度与背压通道（`mpsc` 有界队列） |
| FFI 绑定 | **`uniffi` `0.28.x`**（proc-macro 模式 + `uniffi-bindgen`） | 自动生成类型安全 Swift 6 绑定与 `Sendable` 契约，支持 `async` 回调，省去手写 C ABI 内存风险；仅当 `S2` 实测证明序列化成主瓶颈时才对热点批次引入局部字节缓冲 |
| MySQL 驱动 | **`mysql_async` `0.36.x`**（`minimal-rust` + `rustls-tls` + `ring` + `tls12`） | 纯 Rust TLS 校验（共用 `rustls 0.23` 精确落地四档 `tls_policy` 并支持 `disable_built_in_roots`；`S3a` 已在 `0.36.x` 实测通过并锁定，`0.37.x` 待后续按需评估升级），原生支持流式 `QueryResult` 与多结果集；`S3a` 实测 MySQL 8.4 认证、取消与精度 |
| PostgreSQL 驱动 | **`tokio-postgres` `0.7.x`** + **`tokio-postgres-rustls` `0.13.x`**（共用 `rustls` `0.23.x`） | 细粒度控制流式 `RowStream`、动态未知 OID 原始字节解码、协议级 `CancelToken`、事务中止态（`InTransactionAborted`）与共用四档 `rustls` 校验；`S3b` 实测 PostgreSQL 17 全特性 |
| 本地状态库 | **`rusqlite` `0.44.x`**（`bundled` SQLite `3.54+`，修复 `RUSTSEC-2026-0459` / CVE-2026-119375） | 零外部系统 SQLite 版本差异，同步短事务由专用阻塞线程池/单写通道托管，易于管控 WAL 与 `PRAGMA user_version` |
| SQL 词法与切分 | 自研确定性双引擎词法切分器（MySQL 8.4 + PostgreSQL 17）+ **`sqlparser` `0.53.x`**（辅助只读解析） | 严格处理引号、反斜杠、PostgreSQL 美元引号（`$$...$$`）与嵌套块注释及多字节 UTF-8 偏移，不可确认边界时停拆提示选区（`蓝图 §5.2`） |
| 序列化与文件交换 | **`csv` `1.3.x`** + **`serde` `1.0.x`** + **`serde_json` `1.0.x`** | 严格支持 RFC 4180 原始无损交换、自定义 `NULL` 哨兵与电子表格防注入转义层（`蓝图 §8.1`） |
| 精度与 ID | **`rust_decimal` `1.36.x`** / 原始字符串保真 + **`ulid` `1.1.x`** | `DECIMAL` / `UInt64` 零精度损失；带前缀可排序主键（如 `plan_01J...`） |
| 错误、日志与安全擦除 | **`thiserror` `2.0.x`** + **`tracing` `0.1.x`** + **`zeroize` `1.8.x`** | 结构化错误归一化为 `EngineError`；白名单脱敏日志；握手凭据内存用后立即清零 |

### 2.3 桌面原生壳层选型（macOS / Swift）

| 类别 | 选型与锁定版本 | 选用原因与约束 |
|---|---|---|
| 目标系统与语言 | **macOS `15.0+`（Apple Silicon `arm64`）**，**Swift `6.0`** 严格并发模式 | 享受最新 SwiftUI / Observation 与编译期数据竞争检查；Xcode `16.2+`（若支持双外观 `.icon` 则采用 Xcode `26+`，由 `S1` 判定） |
| 界面框架 | **SwiftUI + `Observation`** 承载窗口壳层、检查器、表单与比较工作区 | 声明式状态驱动、原生系统语义色与辅助功能集成成本低 |
| 高密度控件 | **AppKit `NSTableView`**（数据网格）、**`NSOutlineView`**（对象树）、**`NSTextView`（TextKit 2）**（SQL 编辑器） | 原生支持数十万行视图复用、多列拖拽、矩形选择与完美中文输入法（IME）；仅在 `S4` 实测 200 列出现瓶颈后才考虑局部自绘主体 |
| 语法高亮 | **Tree-sitter**（`tree-sitter-sql` 候选语法，经 SwiftPM 接入） | 增量语法树解析，后台运行且语法失效时降级纯文本不阻塞编辑（`S6` 验证） |
| 安全与系统集成 | **Apple Security Keychain Services**、`NSStatusItem`、`NSOpenPanel`/`NSSavePanel` | 系统级凭据加密存储与原生菜单栏模板着色（`DESIGN.md §7`） |

### 2.4 本地与测试基础设施

| 类别 | 选型与锁定版本 | 选用原因 |
|---|---|---|
| 集成测试库 | **Docker / OrbStack** 运行固定镜像 **`mysql:8.4.4`** 与 **`postgres:17.2`** | 固定双引擎补丁版本、秒级启停、零污染本机环境、按运行标记清理 |
| SSH 隧道 | **macOS 系统 OpenSSH（`/usr/bin/ssh`）**（`S5` 验证） | 原生兼容用户 `~/.ssh/config`、`ssh-agent`、硬件密钥与 `known_hosts` 主机密钥校验；若生命周期控制受阻再评估纯 Rust `russh` |
| 构建与打包 | **Cargo** + **XcodeBuild / SwiftPM** + `codesign` / `notarytool` / `hdiutil` | 标准 macOS 独立分发链，支持无界面 CLI 构建与 CI 复现 |

### 2.5 工程工具链与守卫

| 工具 | 用途 | 门禁位置 |
|---|---|---|
| `rustfmt` + `cargo clippy -- -D warnings` | Rust 格式化、静态缺陷与禁用 API 检查 | `scripts/check.sh`（CI 阻断） |
| `cargo-deny` | 依赖许可证合规（阻断 GPL/AGPL）与 RustSec 漏洞审计 | `scripts/check.sh`（CI 阻断） |
| `swiftformat` + `swiftlint` | Swift 格式化 + 自定义设计守卫规则（落实 `DESIGN.md`） | `scripts/check.sh`（CI 阻断） |
| `scripts/check-boundaries.sh` | 基于 `cargo metadata` 验证 Rust crate 依赖 DAG 零越权/零循环 | `scripts/check.sh`（CI 阻断） |
| `scripts/gen-bindings.sh --check` | 校验 UniFFI 生成 Swift 绑定与源码完全同步、禁止手改 | `scripts/check.sh`（CI 阻断） |

### 2.6 关键取舍

| 备选方案 | 结论 | 原因 |
|---|---|---|
| 手写 C ABI 桥接 vs **UniFFI 自动生成（拉取式长轮询 + 可换载荷）** | **采纳 UniFFI + 长轮询（[ADR-0003](file:///Users/hanbd/Code/project-tableray/TableRay/docs/adr/0003-uniffi-pull-event-stream-and-opaque-batch-payload.md)）** | 消除回调循环引用与线程抖动；批次载荷封装在 `EngineClient` 后，若 `S2` 超预算可无缝切换紧凑二进制帧 |
| 全量源码入 `.xcodeproj` / `XcodeGen` vs **薄 `.xcodeproj` + SwiftPM 业务包** | **采纳薄壳 + SwiftPM 包（[ADR-0004](file:///Users/hanbd/Code/project-tableray/TableRay/docs/adr/0004-thin-xcodeproj-with-local-swiftpm-app-package.md)）** | 无需外部构建工具，消除 `.pbxproj` 冲突，且非 UI 单元测试可经 `swift test` 秒级运行 |
| 本地常驻 HTTP / gRPC 守护进程 vs **进程内静态库** | **采纳进程内静态库** | 消除本地端口暴露、保活僵尸进程与认证复杂度，冷启动更快（`蓝图 §13`） |
| 纯 SwiftUI `Table` / 自绘网格 vs **AppKit `NSTableView`** | **采纳 `NSTableView`** | SwiftUI `Table` 在 200 列/大数据集/矩形选择/IME 精细控制上能力不足；先借 `NSTableView` 稳定交付，`S4` 实测再定是否自绘主体 |
| CoreData / SwiftData 存配置 vs **Rust 管理 SQLite 单写** | **采纳 Rust SQLite 单写** | 引擎需脱离 UI 运行无界面测试与未来 CLI；单一写入方避免双端锁库与状态漂移 |
| 纯 Rust `russh` 首发 vs **系统 OpenSSH 隧道** | **首发验证 OpenSSH（`S5`）** | 零成本兼容开发者既有的 `ssh-agent`、代理跳板与 FIDO/硬件密钥；若进程管控不达标再切换 `russh` |
| `mysql_async` `native-tls` vs **`rustls-tls`** | **采纳统一 `rustls`** | 四档 `tls_policy`（尤其是 `VerifyCA` 与自定义 CA 证书链）在 `rustls` 中可由 MySQL 与 PostgreSQL 双驱动共用同一 `ServerCertVerifier`，零宿主机 OpenSSL 差异 |
| `sqlx` 统一抽象 vs **`mysql_async` + `tokio-postgres` 独立驱动** | **采纳独立底层驱动** | 通用 ORM/查询库偏向编译期已知模型，而数据库客户端核心难点是动态任意列、未知 OID/坏编码零损读取、原生 `CancelToken` / `KILL QUERY` 与协议级流控，直接使用底层异步驱动控制力更彻底 |

---

## 3. 运行时拓扑

TableRay 为单机单进程桌面应用，不存在后端微服务集群；运行时边界聚焦于**进程内隔离**与**出站数据库通道隔离**。

```mermaid
flowchart TB
    subgraph Host["用户 macOS 主机 (Apple Silicon)"]
        subgraph Process["TableRay.app 单进程"]
            Main["MainActor (SwiftUI / AppKit / MenuBar)"]
            Bridge["UniFFI 边界 (批次记录 / 事件流)"]
            Tokio["Tokio 多线程运行时 (Rust 核心引擎)"]
            Writer["本地 SQLite 单写通道 (WAL)"]
            Main <--> Bridge
            Bridge <--> Tokio
            Tokio --> Writer
        end

        Keychain["macOS Keychain (仅存密钥/口令)"]
        Disk["本地文件系统 (SQLite / 临时导出文件 0600 / 用户 SQL)"]
        Tunnel["OpenSSH 子进程 (按 ConnectionProfile 复用, 仅绑定 127.0.0.1:随机端口)"]

        Main -.->|按需取临时凭据| Keychain
        Writer --> Disk
        Tokio --> Disk
    end

    subgraph Net["受控出站连接 (按用途物理隔离)"]
        S1["Browse / Metadata 会话 (TLS / ReadOnlyGuard 设只读)"]
        S2["Query 会话 (每 SQL 标签独立, 串行)"]
        S3["Apply 会话 (短事务锁定复核 / 单表 DDL)"]
        S4["Control 会话 (MySQL KILL QUERY / PG CancelToken & pg_cancel_backend)"]
    end

    DB["目标 MySQL 8.4 / PostgreSQL 17 实例"]

    Tokio --> S1
    Tokio --> S2
    Tokio --> S3
    Tokio --> S4
    S1 & S2 & S3 & S4 -->|TLS VerifyFull 直连| DB
    S1 & S2 & S3 & S4 -.->|或经本地回环隧道| Tunnel
    Tunnel -.->|SSH 主机密钥校验| DB
```

- **端口暴露策略**：TableRay 主进程**不监听任何 TCP/UDP 端口**。当连接启用 SSH 隧道时，仅在 `127.0.0.1` 绑定内核分配的临时高端口，按 `ConnectionProfile` 引用计数复用，所有关联会话关闭或主进程退出时通过进程组清理终止子进程。
- **文件系统权限**：本地 SQLite 库文件、备份文件及流式导出临时目录统一设置 `0700` 目录权限与 `0600` 文件权限，防止同机其他用户读取。

---

## 4. 仓库目录结构

```text
TableRay/
├── blueprint.md                          # 顶层产品与架构权威蓝图 (V1.2)
├── DESIGN.md                             # 视觉、品牌、图标与交互权威规范 (V1.1)
├── dev-landing.md                        # 本文件：技术落地方案 (V1.2)
├── GLOSSARY.md                           # 统一领域词汇表
├── AGENTS.md                             # M0 建立：AI 协作红线、权威顺序与脚本入口
├── .github/
│   └── workflows/
│       ├── ci.yml                        # PR 双轨 CI：engine-linux（8.4 + 17 快轨集成与故障注入）+ macos-app（构建+单测）
│       ├── multi-version-matrix.yml      # Nightly / 手动 / 发版前全版本矩阵（MySQL 5.7/8.0/8.4/9.1、MariaDB 11.4、PG 12–18）
│       └── release.yml                   # Tag / 手动触发：Release 构建并发布可供下载的 DMG
├── rust-toolchain.toml                   # 锁定 Rust 版本与组件
├── .swiftformat                          # Swift 格式化规则
├── .swiftlint.yml                        # Swift 静态检查 + DESIGN.md 自定义设计守卫
├── icon/                                 # 正式图标资产（仅挂载于 TableRay.xcodeproj 主 target / Bundle.main）
│   ├── TableRay.icon/                    # 首选双外观图标（Xcode 26+）
│   ├── Classic.xcassets/                 # 兼容双套应用图标
│   ├── TableRayUI.xcassets/              # TableRayArtwork + 18pt 菜单栏三态模板 + Dock 备选图
│   └── Mark/                             # README / 文档矢量标志
├── apps/
│   └── macos/
│       ├── TableRay.xcodeproj/           # 薄应用壳工程（App 入口、签名/Entitlements、icon/ 主包引用）
│       ├── TableRayShell/                # 极薄入口文件（TableRayApp.swift、Info.plist、三渠道 xcconfig）
│       └── Packages/
│           ├── TableRayBridge/           # 本地 SwiftPM 包：UniFFI 自动生成绑定与 XCFramework（只读生成物）
│           └── TableRayApp/              # 本地 SwiftPM 业务包：99% Swift 业务源码、Localizable.xcstrings 与 swift test 单测
├── engine/
│   ├── Cargo.toml                        # Rust Workspace 根配置
│   ├── Cargo.lock                        # 锁版本（入库）
│   ├── deny.toml                         # cargo-deny 许可证与安全审计规则
│   └── crates/
│       ├── domain/                       # tableray-domain（OPEN：纯无 I/O 领域类型、身份、能力、方言扩展枚举与 SPI）
│       ├── transport/                    # tableray-transport（CLOSED：共用 rustls 四档校验器 + OpenSSH 隧道租约管理）
│       ├── runtime/                      # tableray-runtime（CLOSED：会话、计划、差异、导出、任务、SQLite）
│       ├── mysql/                        # tableray-mysql（CLOSED：MySQL 8.4 驱动与方言）
│       ├── postgres/                     # tableray-postgres（CLOSED：PostgreSQL 17 驱动与方言）
│       ├── ffi/                          # tableray-ffi（组装层：双驱动注入 + UniFFI 导出接口）
│       └── acceptance/                   # tableray-acceptance（无界面双库验收套件 + 本地 TCP 协议帧故障注入代理）
├── bindings/                             # UniFFI 绑定配置与生成校验元数据
├── fixtures/                             # 合成数据、MySQL 8.4 与 PostgreSQL 17 初始化脚本、双库结构快照与预期差异样例
├── scripts/                              # 统一开发与 CI 脚本（均 set -euo pipefail，共享 lib.sh）
│   ├── lib.sh
│   ├── doctor.sh                         # 环境与工具链体检
│   ├── dev-dbs.sh                        # 启停本地 Docker MySQL 8.4 + PostgreSQL 17 测试容器
│   ├── gen-bindings.sh                   # 构建 Rust 静态库并生成 Swift UniFFI 绑定
│   ├── check-boundaries.sh               # 校验 Rust crate DAG 与 Swift 模块导入红线
│   ├── check.sh                          # 唯一权威验收脚本（本地与 CI 完全一致）
│   ├── build-macos.sh                    # 编译打包 TableRay.app（支持 --auto-rust / --skip-rust）
│   ├── dev-macos.sh                      # 本地快速增量构建、重启与 --watch 文件监听热重启
│   ├── test-dbs.sh                       # 运行 PR 快轨 MySQL 8.4 + PostgreSQL 17 集成与故障注入测试（支持 --mysql / --pg）
│   ├── test-dbs-matrix.sh                # 逐容器运行多版本 Docker 验收矩阵（MySQL 5.7/8.0/8.4/9.1、MariaDB 11.4、PG 12–18）
│   ├── bench-results.sh                  # 宽表/百万行导出性能与内存采样基准
│   ├── bump_version.sh                   # 一键同步调整 Rust workspace、Cargo.lock 与 macOS Info.plist 版本号
│   └── package-dmg.sh                    # 构建 Release TableRay.app 并打包 TableRay-<版本>-macOS.dmg
└── docs/
    ├── architecture/                     # 桌面 UI 与核心引擎架构图、白皮书版及生图提示词
    ├── adr/                              # 架构决策记录（0001+, M0 S1–S6 结论均落此）
    ├── acceptance/                       # 按 T01–T06 留存的评审记录、截图索引与实测数据
    ├── agents/                           # 细分领域 Agent 指南（由 AGENTS.md 指向）
    └── ops/                              # 签名、公证、迁移救援与发布清单
```

---

## 5. 核心引擎（Rust）工程结构

### 5.1 模块划分与依赖规则

```mermaid
flowchart TB
    FFI["tableray-ffi (组装层 / UniFFI 边界)"]
    ACC["tableray-acceptance (无界面双库验收 + TCP 故障代理)"]
    RT["tableray-runtime (核心用例与持久化)"]
    MYSQL["tableray-mysql (MySQL 8.4 驱动与方言)"]
    PG["tableray-postgres (PostgreSQL 17 驱动与方言)"]
    TR["tableray-transport (rustls 四档校验 + OpenSSH 隧道)"]
    DOM["tableray-domain (OPEN · 领域契约与 SPI)"]

    FFI --> RT
    FFI --> MYSQL
    FFI --> PG
    FFI --> DOM
    ACC --> RT
    ACC --> MYSQL
    ACC --> PG
    ACC --> DOM
    RT --> DOM
    MYSQL --> TR
    MYSQL --> DOM
    PG --> TR
    PG --> DOM
    TR --> DOM
```

| Crate | 边界类型 | 职责 | 对应蓝图 |
|---|---|---|---|
| `tableray-domain` | `OPEN` | 纯无 I/O 领域模型：`EngineKind`、`ServerVersion`、`ServerFlavor`、`SupportTier`、`EngineFeatureFlags`、`ObjectIdentity`（含可选 `schema`）、`SafetyProfile`、`CapabilityMatrix`、`TypedValue`、`SchemaSnapshot`（通用骨架 + 强类型方言扩展枚举）、`SchemaDiff`、`ChangePlan`、`VerificationItem`、`EngineError`、`EngineRegistration` 及 5 个纯无 I/O 方言 SPI（`DialectSyntax` / `DialectDdlPlanner` / `DialectNormalizer` / `DialectSqlEmitter` / `DialectSqlDumpEmitter`）+ `DatabaseDriver` / `TunnelProvider` SPI trait（`ADR-0014`） | `蓝图 §4–§8, §11, 附录 B` |
| `tableray-transport` | `CLOSED` | 窄职责基础设施层：双驱动共用 `rustls` 四档 `ServerCertVerifier` 与 OpenSSH 隧道租约管理（`BatchMode` / `SSH_ASKPASS`、主机密钥校验与进程组清理） | `蓝图 §4.2, §12.4` |
| `tableray-runtime` | `CLOSED` | 全部核心业务编排（零具体引擎分支）：连接修订管理、会话与代次调度、背压分块缓冲、防竞态取消状态机、整行锁定复核（`ADR-0001`）、写入口零往返 `CapabilityMatrix` 硬门控（`ADR-0014`）、通用单表 DDL 风险分级与计划组装、确定性差异与迁移脚本编排、流式导出/导入、统一任务与待核实项持久化（`ADR-0002`） | `蓝图 §4–§10, §12` |
| `tableray-mysql` | `CLOSED` | 实现 `tableray-domain` 的 MySQL 多版本驱动（`5.7 / 8.0 / 8.4 / 9.x` + 非官方变体安全识别）与全部 5 个 MySQL 方言 SPI：`mysql_async` 封装、版本化 `information_schema` 与系统变量路由（`tx_read_only` / `transaction_read_only`、`server_uuid` / `server_id`）、MySQL 语法/DDL/规范化/迁移/转储实现、`KILL QUERY` 控制与 `ReadOnlyGuard` 下发 | `蓝图 §4.2, §5.3, §7.2` |
| `tableray-postgres` | `CLOSED` | 实现 `tableray-domain` 的 PostgreSQL 多版本驱动（`12–18` + 非官方变体安全降级回退）与全部 5 个 PG 方言 SPI：`tokio-postgres`（Extended Query 优先）、基于 `server_version_num` 的版本化 `pg_catalog` 路由（含 PG 18 虚拟生成列 `attgenerated = 'v'` 识别与 `information_schema` 只读回退）、PG 语法/DDL/规范化/迁移/转储实现、`CancelToken` / `pg_cancel_backend` 控制、`InTransactionAborted` 追踪与 `CHARACTERISTICS AS TRANSACTION READ ONLY` 下发 | `蓝图 §4.2, §5.2–§5.3, §7.2` |
| `tableray-ffi` | 组装层 | 唯一同时可见 `runtime`、`mysql` 与 `postgres` 的运行期组装点：编译期注册双引擎驱动，暴露拉取式长轮询与批次 UniFFI 接口（`ADR-0003`） | `蓝图 §3, §11` |
| `tableray-acceptance` | 测试组装层 | 脱离 AppKit/Keychain 直接驱动 `runtime + mysql + postgres`，内嵌本地真实 TCP 协议帧故障注入代理，按 `T01–T06` 跑通双库契约、断线复现与离线快照一致性测试 | `蓝图 §6, §7.2, §14` |

**强制依赖守卫（CI 阻断）**：
- `tableray-runtime` **严禁**依赖 `tableray-mysql`、`tableray-postgres` 或 `tableray-transport`；`tableray-mysql` 与 `tableray-postgres` 彼此**严禁**互相依赖。
- `tableray-domain` **严禁**引入网络、异步运行时（`tokio`）、`rustls`、文件系统或 SQLite 驱动，保持纯确定性可单测。
- 跨 crate 调用只能通过各 crate 根 `lib.rs` 暴露的公开门面与 DTO，内部子模块统一 `pub(crate)`。
- `scripts/check-boundaries.sh` 在 `scripts/check.sh` 中解析 `cargo metadata --no-deps`，自动断言上述有向无环图（DAG）与禁入依赖列表，并静态扫描 `engine/crates/runtime/src/` 非测试代码阻断任何 `EngineKind::[A-Z]*` 硬编码分支（`ADR-0014` / `ADR-0015`），违规即失败。阶段二新增嵌入式与独立协议驱动 crate（`tableray-sqlite` 默认启用；`tableray-duckdb` / `tableray-libsql` / `tableray-clickhouse` / `tableray-mssql` 通过独立 Cargo feature 按需装配）均受同等 `CLOSED` 边界与 `cargo-deny` 守卫。

### 5.2 `tableray-runtime` 包结构（按业务域分包）

```text
engine/crates/runtime/src/
├── lib.rs                  # 公开 CoreEngineFacade 与顶层初始化配置
├── connection/             # 连接配置修订管理、SafetyProfile 判定、无密码导出
├── session/                # SessionRegistry、代次追踪、语句切分、取消状态机、活动事务护栏
├── grid/                   # BrowseSpec 分页、长值二次拉取、RowChangePlan 锁定复核（ADR-0001）
├── schema/                 # Snapshot 采集编排、差异引擎、候选改名、MigrationPlan 与脚本生成
├── transfer/               # 流式 CSV/JSON 导出（原子更名）、全量预检与分批遇错即停导入
├── task/                   # TaskJob 调度、ExecutionReceipt 与 VerificationItem 分级门控（ADR-0002）
└── storage/                # 本地 SQLite 单写执行器、不可变迁移器、升级前自动备份与降级拒写
```

### 5.3 模块内部约定与日志规范

- **异步与锁边界**：绝不在持有 `std::sync::Mutex` 或读写锁跨越 `.await` 点；会话状态与结果队列通过有界 `tokio::sync::mpsc` / 独占 actor 任务管理，避免死锁。
- **结构化脱敏日志**：使用 `tracing` 宏记录固定白名单字段（`connection_id`, `config_revision`, `session_gen`, `run_id`, `task_id`, `verification_id`, `phase`, `duration_ms`, `row_count`, `error_category`）；**严禁记录原始 SQL 字面量参数、结果行值、凭据或主机私有密钥**。

### 5.4 核心引擎初始化配置结构

```toml
# 引擎内置默认值（由宿主页传入数据目录与可选覆盖，禁止放任何密钥）
[runtime]
data_dir = "~/Library/Application Support/TableRay"
temp_cache_quota_mib = 256

[streaming]
batch_max_rows = 512
batch_max_bytes = 1048576        # 1 MiB
max_inflight_batches = 2         # 蓝图 §12.1 背压上限
result_cache_cap_rows = 10000    # 超出即标 Truncated

[editing]
max_rows_per_commit_batch = 200  # 蓝图 §6.2 单批上限

[import]
default_batch_rows = 500         # 蓝图 §8.2 分批遇错即停默认批次
```

### 5.5 本地 SQLite 存储与不可变迁移约定

对齐 `蓝图 §10` 的 9 张表（含 `verification_items`）：
- **主键格式**：带语义前缀的 ULID 字符串（`conn_`、`ws_`、`snap_`、`plan_`、`task_`、`rcpt_`、`verif_`、`hist_`），具备全局唯一与时间字典序。
- **时间与 JSON**：所有落库时间戳统一 UTC ISO-8601（`RFC 3339`）；半结构化契约体（`tls_policy_json`、`steps_json`、`scope_target_json` 等）存为 UTF-8 JSON 列并带版本字段 `schema_v`。
- **单写与 WAL**：打开连接即启用 `PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;`；所有写操作收敛至 `storage` 模块内的单一写通道。
- **不可变迁移与升级保护**：
  - 迁移脚本位于 `engine/crates/runtime/migrations/`，按 `V001__init.sql` ～ `V007__polymorphic_connection_endpoint.sql` 顺序内嵌编译；**已发布迁移文件视为不可变，严禁原地修改，变更必须追加新版本号**。其中 `V006` 采用事务外暂关 `PRAGMA foreign_keys = OFF` + SQLite 12 步安全重建 + 事务内 `PRAGMA foreign_key_check` 断言 0 行 + 恢复 `ON` 的流程，将 `connection_profiles`、`schema_snapshots`、`saved_queries` 的 `dialect` 列统一更名为 `engine_kind` 并改用开放非空 `CHECK`（`ADR-0014`）；`V007` 沿用同等安全重建流程，将 `connection_profiles` 的连接端点唯一收口为 `endpoint_kind` + `endpoint_json` + `endpoint_summary`（`ADR-0015`），原地无损转换存量 TCP 配置。
  - 启动检查 `PRAGMA user_version`：若库版本 `> 当前程序支持版本`，**拒绝写入并明确提示降级不兼容**；若库版本 `< 当前版本`，先原子拷贝 `tableray.db.bak-v<old>-<ts>` 再在事务内执行增量迁移并记录 `format_migrations`。

---

## 6. 桌面壳层（macOS / Swift）工程结构

### 6.1 薄壳工程与资源 Bundle 归属（[ADR-0004](file:///Users/hanbd/Code/project-tableray/TableRay/docs/adr/0004-thin-xcodeproj-with-local-swiftpm-app-package.md)）

- **薄 `.xcodeproj` + SwiftPM 业务包**：`apps/macos/TableRay.xcodeproj` 仅作为应用打包壳层（承载 `TableRayApp` 入口、Entitlements、三渠道 `.xcconfig` 与 `icon/` 资产引用）；99% Swift 业务代码与非 UI 单元测试全部置于本地 SwiftPM 包 `apps/macos/Packages/TableRayApp/`，新增文件零 `.pbxproj` 改动且支持命令行 `swift test` 秒级运行。
- **资源归属强边界**：
  - **`Bundle.main`（独占 `icon/`）**：`icon/TableRay.icon`（或 `S1` 选定的 `icon/Classic.xcassets`）与 `icon/TableRayUI.xcassets` 仅挂载于 `TableRay.xcodeproj` 主 target，统一经 `DesignSystem/AppAssets.swift` 通过 `Bundle.main` 读取并附 SF Symbol 回退，严禁在 SwiftPM 代码中通过 `Bundle.module` 查找应用图标或菜单栏模板；
  - **`Bundle.module`（独占 `TableRayApp`）**：中英文 `Localizable.xcstrings` 文案资源与包内测试夹具归属 `TableRayApp` SwiftPM 包。
- **状态控制器与 Dock 外观**：菜单栏状态管理封装在 `MenuBar/StatusBarController.swift`（由 `TableRayAppDelegate` 单例持有，严格按 `DESIGN.md §7` 过滤非工作窗口并执行零泄露菜单文案）。仅在使用 `Classic.xcassets` 方案时才启用唯一根视图的运行时 Dock 外观切换。

### 6.2 `TableRayApp` 按特性分层的目录树

```text
apps/macos/Packages/TableRayApp/
├── Package.swift
├── Sources/TableRayApp/
│   ├── Resources/                # Localizable.xcstrings（Bundle.module）
│   ├── App/                      # AppRuntime（共享唯一 EngineClient/Keychain 与活跃工作窗口注册表）、多 Scene 窗口拓扑（单例连接中心 + 多工作窗口）、Dock/关闭保护
│   ├── DesignSystem/             # AppAssets（Bundle.main 封装）、语义色 Token、排版样式、三元徽标、标准空态/错误态
│   ├── Services/                 # EngineClient（封装 UniFFI 长轮询与批次解码）、KeychainStore、CommandRegistry、WorkspaceStore
│   ├── ConnectionCenter/         # 单例连接中心启动器（0 连接欢迎态 / 日常列表与搜索态）、模态 Sheet 配置表单（四档 TLS）、高危删除二次确认与无密码导入导出
│   ├── Workspace/                # 单连接工作窗口、标题栏、渐进工具栏、同窗单表唯一标签调度、⌘K 快速打开面板
│   ├── ObjectBrowser/            # AppKit NSOutlineView 封装、当前库/Schema 加载与延迟展开、对象右键菜单
│   ├── DataGrid/                 # AppKit NSTableView 封装、虚拟分页、编辑草稿高亮、右侧行检查器、三值冲突审查面板
│   ├── SqlEditor/                # AppKit NSTextView (TextKit 2) + Tree-sitter 后台高亮、选区/当前语句/脚本运行、多结果集
│   ├── SchemaDesigner/           # 单表结构 / 索引 / DDL 视图、结构化多列索引选择器、白名单增列增索引草稿、底部非模态 DDL 预览抽屉、高风险 PlanOnly 一键发送 SQL 标签
│   ├── SchemaCompare/            # 专用跨环境比较文档、顶部方向锁定与反转重置、整库/Schema 差异树、候选改名裁决、脚本导出
│   ├── TransferTasks/            # 导出范围/CSV 模式面板、CSV 全量预检与映射导入向导、任务中心与待核实核验弹窗
│   └── MenuBar/                  # 唯一 NSStatusItem 控制器（idle/busy/attention 三态、零敏感信息菜单）
└── Tests/TableRayAppTests/       # 非 UI 单元测试（命令总线、焦点状态机、批次解码、文案与门控逻辑，swift test 直跑）
```

### 6.3 状态分层与统一命令总线

- **真源分离**：`WorkspaceStore` 等 `@Observable` 仅保存 UI 瞬态（当前焦点、选中单元格、分栏宽度、展开态）；一切连接、事务、编辑提交计划、任务与待核实状态以 Rust 引擎推送/查询为准。
- **单一 `CommandRegistry`**：每项命令定义 `{ id, title, shortcut, isEnabled(context), disabledReason(context), perform(context) }`，同时绑定到 macOS 主菜单、工具栏、上下文菜单与 `⌘K` 搜索，保证任意入口行为与禁用提示 100% 一致（`DESIGN.md §6.1`）。

### 6.4 UniFFI 绑定生成工作流

```bash
./scripts/gen-bindings.sh           # 编译 tableray-ffi arm64 静态库 + 生成 Swift 绑定到 Packages/TableRayBridge/
./scripts/gen-bindings.sh --check   # CI 模式：重新生成到临时目录并与仓库内生成物 diff，有漂移直接失败
```

- `Packages/TableRayBridge/Sources/TableRayBridge/Generated/` 目录全部标记只读生成物，**严禁手工修改**。

### 6.5 `DESIGN.md` 自动化设计守卫（SwiftLint 自定义规则）

在 `.swiftlint.yml` 中将 `DESIGN.md` 关键红线编码为 CI 阻断规则：
- `no_raw_color_literals`：禁止业务视图使用 `Color(red:...)`、`Color(hex:...)`、`NSColor(calibratedRed:...)`（仅 `DesignSystem/` 白名单可例外）。
- `no_cmd_s_for_db_commit`：禁止将 `.keyboardShortcut("s", modifiers: .command)` 绑定至任何提交/应用命令。
- `no_direct_dock_icon_override`：除唯一根视图外观模块外，禁止调用 `NSApp.applicationIconImage`。
- `no_sensitive_menubar_interpolation`：禁止 `MenuBar/` 内菜单标题引用 `host`、`database`、`sql`、`credential` 等属性。

---

## 7. 独立无界面验收与后续扩展入口

`engine/crates/acceptance/` 作为独立可执行测试包，直接链接 `tableray-runtime`、`tableray-mysql` 与 `tableray-postgres`（不依赖 Xcode、AppKit 或 macOS Keychain），承担三项职责：
1. **双引擎独立性证明**：按 `T01–T06` 编号运行 MySQL 8.4 与 PostgreSQL 17 完整端到端业务与故障注入验收，在无 GUI 环境下即可独立跑通；
2. **计划一致性基线**：加载 `fixtures/` 中的双引擎序列化 `SchemaSnapshot`，校验无界面入口与桌面端产出的规范化差异、风险与 SQL 字节级一致（`蓝图 §7.2`）；
3. **1.x 扩展前身**：后续产生独立交付需求时，`tableray-cli` 与受控 `tableray-mcp` 直接沿用该包的组装方式与服务契约，无需重写核心逻辑。

---

## 8. 关键技术实现要点

### 8.1 `TypedValue` 零损解码与 UniFFI 拉取式边界（[ADR-0003](file:///Users/hanbd/Code/project-tableray/TableRay/docs/adr/0003-uniffi-pull-event-stream-and-opaque-batch-payload.md)）

- 双驱动直接从各自协议行解码为 `TypedValue`（`蓝图 §5.1`），绝不先转通用字符串再回解析：MySQL 的 `DECIMAL`/`DATETIME`/`BLOB` 与 PostgreSQL 的 `NUMERIC`/`TIMESTAMPTZ`/`TIMESTAMP`/`BYTEA`/`UUID`/`JSONB`/未知 OID 原始字节均保持零损；PostgreSQL 通过 `Row::columns()` 识别未知自定义 OID 并以原始字节封装为 `TypedValue::Unknown`。
- 事件流统一采用 Swift 单 `Task` 拉取式长轮询 `async next_events(run_id, last_seq)`，零回调循环引用且天然联动 `Task.cancel` 与进度合并。
- `read_batch` 按「`512 行` 或 `1 MiB` 先到者」一次性交付批次记录；底层载荷封装于 `EngineClient` 之后，按 `S2` 实测决定采用结构化 UniFFI 记录或紧凑二进制帧，上层 ViewModel 零感知。单值超过预览阈值（默认 `4 KiB`）时下发 `Unloaded { byte_len, preview }`，展开检查器或复制时再调用 `fetch_cell_full_value` 拉取全值。

### 8.2 短事务整行锁定复核（落地 `ADR-0001`）

1. `prepare_row_changes` 校验主键完整（MySQL InnoDB / PostgreSQL 普通表，不含外部表/分区父表）、非生成列、无 `ReadOnlyGuard` 拦截、无同表 `Object` 级 `VerificationItem` 阻塞，且行数 $\le 200$，按主键字典序排序后冻结为不可变 `RowChangePlan`。
2. `apply_row_changes` 在独立 `Apply` 会话开启短事务，先向本地 SQLite 写入 `task_jobs(status='running')`，再对每行依次执行 `SELECT <loaded_non_gen_cols> FROM <qualified_table> WHERE <pk> FOR UPDATE`（MySQL 用反引号限定 `db.tbl`，PostgreSQL 用双引号限定 `"schema"."tbl"`）。
3. 在引擎内逐列按 `TypedValue` 原始语义比对原值与回读值（跳过未修改的 `Unloaded` 列）；任一行不匹配或目标行缺失（`RowAlreadyDeleted`）立即 `ROLLBACK` 并直接以回读值返回 `ConflictRecord` 列表。
4. 全部匹配后，对修改行仅执行 `UPDATE <qualified_table> SET <changed_cols_only> WHERE <pk>`，对删除行执行 `DELETE FROM <qualified_table> WHERE <pk>`，随后 `COMMIT` 并记录 `execution_receipts`；若在发送 `COMMIT` 后断线无应答，立即持久化 `Object` 级 `VerificationItem`。

### 8.3 防竞态取消状态机与 PG 事务中止态

1. 每个 `SessionHandle` 持有单调递增 `session_gen` 与物理后端连接标识（MySQL `SELECT CONNECTION_ID()`；PostgreSQL `pg_backend_pid()` + 协议 `CancelToken`）。
2. `cancel_run(run_id)` 立即将当前运行标为 `CancelRequested` 并置位会话派发锁（阻止该会话接受新查询）。
3. 按方言下发取消指令：MySQL 经独立 `Control` 会话核对实例与 `session_gen` 后发 `KILL QUERY <pid>`；PostgreSQL 优先经 `tokio_postgres::CancelToken::cancel_query`（携带 `(backend_pid, secret_key)` 经同等 TLS/SSH 通道下发）或经独立 `Control` 会话核对 `pg_backend_pid()` 后调用 `pg_cancel_backend(pid)`；代理环境无法验证目标身份时阻断控制取消（`蓝图 §5.3`）。
4. 仅当原 `QueryRun` 收到终态且底层协议流彻底排空后解除派发锁；若排空异常，直接销毁并重建新代次连接，旧代次迟到事件全部丢弃。
5. **PostgreSQL 执行协议与事务中止态**：所有手写查询、选区与 `ScriptRun` 经双引擎词法切分器拆为单条语句后，默认全走 **Extended Query 协议**（确保二进制/OID 精确解码与流式背压），仅对驱动白名单内不支持 Extended Query 的特殊管理指令降级 Simple Query 并明示类型限制；通过协议 `ReadyForQuery` 事务状态字节（`I` / `T` / `E`）精确同步四态 `TransactionState`（含 `InTransactionAborted`）。

### 8.4 统一 `VerificationItem` 写前落盘与分级门控（落地 `ADR-0002`）

- 写前落盘顺序：`落盘待执行意图 → 发送服务端提交 → 收到明确结果落盘回执 | 断线无应答落盘 verification_items(status='open')`。
- 门控检查点内聚在 `tableray-runtime` 统一入口：`apply_row_changes` / `apply_ddl_plan` / `start_import` 在执行前查询 `verification_items`——命中 `Object(target)` 直接返回拦截错误；命中 `Database(conn, db)` 要求入参携带本次显式 `acknowledged_db_verifications` 令牌，否则返回需二次确认错误。
- `probe_verification(verification_id)` 使用只读 `Metadata`/`Browse` 会话按 `expected_summary_json` 回读当前数据库状态，生成直观的“预期 vs 实际”比对结果供用户确认消警。

### 8.5 双引擎强类型结构快照与确定性比较（[ADR-0012](docs/adr/0012-schema-compare-spi-and-plan-only-boundary.md)）

- **统一骨架 + 强类型方言扩展枚举**：`tableray-domain` 中的 `TableSchemaSnapshot` / `ColumnSchemaSpec` / `IndexSchemaSpec` 与整库容器 `DatabaseSchemaSnapshot` 持有通用结构字段，方言特有属性通过强类型枚举（`DialectTableMeta::MySql(...) | Postgres(...)`、`DialectColumnMeta::MySql(...) | Postgres(...)`）建模，禁止退化为弱类型 `HashMap<String, String>`；T04（单表原位 `SingleTableDdlPlan`）与 T05（跨环境 `SchemaDiff → MigrationPlan`）共享快照模型与方言 SQL 原语；T05 的通用差异树、候选改名与确定性排序由 `tableray-runtime` 统一编排，规范化等价判断与迁移 SQL 生成通过 `DialectNormalizer` / `DialectSqlEmitter` SPI 委托给各驱动 crate。
- **MySQL 8.4**：批量固定 7 条查询采集 `information_schema`（`SCHEMATA`/`TABLES`/`COLUMNS`/`STATISTICS`/`KEY_COLUMN_USAGE`+`REFERENTIAL_CONSTRAINTS`/`TABLE_CONSTRAINTS`+`CHECK_CONSTRAINTS`/`TRIGGERS`），零 N+1 往返；保留完整 `COLUMN_TYPE` 与索引列顺序/前缀长度/可见性；剥离 `AUTO_INCREMENT` 当前值与列序差异、折叠表默认排序规则与整数显示宽度；已有表 PK 变更、`CHECK` 约束、生成列、`FULLTEXT`/`SPATIAL` 索引、外键、触发器、分区与表达式索引入 `UnsupportedOrUncovered`。
- **PostgreSQL 17**：批量固定 8 条查询联合 `pg_catalog` 与 `format_type()` / `pg_get_indexdef()` 精确还原列类型、精度、可空、默认值、Identity/Generated、外键、注释与完整索引属性；剥离序列当前值（`last_value`）与列序差异、折叠等价类型别名与 `search_path` 限定；已有表 PK 变更、`CHECK` 约束、生成列、外键、触发器、RLS 策略、分区、部分/表达式索引、扩展与函数入 `UnsupportedOrUncovered`。
- 两引擎均通过 `PlanBindingMode::OfflineSnapshots` 保证离线黄金快照经桌面端与无界面入口产出字节级一致；跨异构方言及跨主次版本（非 MySQL `8.4.x ↔ 8.4.x` 或 PG `17.x ↔ 17.x`）在 `diff_snapshots` 入口即明确拒绝；任一端为 `Protected` / `ReadOnlyGuard` 时快照与迁移计划不自动落盘 SQLite。

### 8.6 流式导出原子落盘与 CSV 分批导入

- **导出（[ADR-0013](docs/adr/0013-dialect-sql-dump-and-export-codecs.md)）**：双引擎结果流均经有界通道（`in_flight = 2`）流式编码直写目标目录内的 `.tableray-export-<ulid>.tmp`（`0600`），写完 `sync_all()` 后原子 `rename` 覆盖目标路径；取消或磁盘满时 `remove_file` 清理临时文件，已有目标文件零损毁。CSV/文本支持 RFC 4180 原始无损与电子表格安全转义、自定义分隔符、`UTF-8 BOM`、`CRLF/LF` 与二进制 `Hex/Base64`；JSON 支持数组/NDJSON、Pretty Print 与大数字符串保真；SQL 脚本导出经 `DialectSqlDumpEmitter` SPI 覆盖 MySQL 8.4 与 PostgreSQL 17 单表/多表仅结构/仅数据/结构与数据转储、只读可重复读一致性快照与未覆盖对象诚实清单；选区导出存在 `Unloaded` 长值时先经 `Browse` 会话按 `RowIdentity` 回读全值；网格 `Copy As`（SQL `INSERT`/`UPDATE`、TSV、CSV、JSON、Markdown）统一由引擎层序列化。
- **导入**：阶段一全量流式预检 CSV 列数/非空/类型并汇总问题行；阶段二按每批 500 行参数化写入独立事务提交（`InsertOnly` 用标准 `INSERT`，`InsertIgnore` 在 MySQL 用 `INSERT IGNORE`、在 PostgreSQL 用 `INSERT ... ON CONFLICT DO NOTHING`），强制禁止服务端本地文件读取（MySQL `LOAD DATA LOCAL` / PostgreSQL 服务端 `COPY ... FROM` 路径）；任一批服务端报错即回滚该批、停止后续批次，并将失败批与剩余未读行导出为续传 CSV。

### 8.7 共用 TLS 四档、OpenSSH 隧道、凭据零残留与 `ReadOnlyGuard`

- **共用 TLS 校验（`tableray-transport`）**：`mysql_async` 与 `tokio-postgres-rustls` 共用同一基于 `rustls` 的自定义 `ServerCertVerifier` 精确落地 `VerifyFull` / `VerifyCA` / `RequiredNoVerify` / `Disabled` 四档，任何校验失败直接阻断，绝无静默降级。
- **OpenSSH 隧道认证契约（`tableray-transport`）**：
  - 无口令私钥或 `ssh-agent`：启用 `BatchMode=yes` 免交互连接；
  - Keychain 托管的私钥口令或 SSH 密码：不传 `BatchMode=yes`，改用 `SSH_ASKPASS` + `SSH_ASKPASS_REQUIRE=force`（macOS 15 自带 OpenSSH 8.4+），经受控一次性匿名管道/短期句柄向 `ssh` 提供口令，**严禁将任何密码/口令写入命令行参数、持久环境变量或磁盘文件**；
  - 交互式 2FA / Keyboard-Interactive：1.0 不做终端交互转发，检测到时明确报错引导使用 `ssh-agent` 或外部跳板；
  - 全部模式强制 `StrictHostKeyChecking=yes`、`ExitOnForwardFailure=yes`、`ServerAliveInterval=15`，主机密钥变更立即阻断，按 `(connection_id, config_revision)` 引用计数复用并绑定进程组清理。
- **凭据与文件跨语言边界**：Swift `KeychainStore` 按需取密钥后以 `EphemeralCredential` 传入单次握手，Rust 侧经 `zeroize` 在握手结束或报错时立即擦除内存；导入/导出路径一律由 Swift `NSOpenPanel`/`NSSavePanel` 授权后传入 Rust 执行。
- **`ReadOnlyGuard` 纵深防御**：当 `SafetyProfile == ReadOnlyGuard` 时，`Browse` 与 `Query` 会话握手后立即按方言下发只读会话指令（MySQL `SET SESSION transaction_read_only = ON`；PostgreSQL `SET SESSION CHARACTERISTICS AS TRANSACTION READ ONLY`）并校验返回，同时引擎侧拒绝一切写接口调用。

---

## 9. 跨语言契约与错误映射约定

| 维度 | 约定 |
|---|---|
| **契约版本** | UniFFI 命名空间 `tableray_ffi_v1`，所有跨语言 DTO 使用不可变值语义 `Record` / `Enum` |
| **增量事件流** | `next_events(run_id, last_seq)` 支持进度事件合并、终态事件幂等重取，携带 `(session_gen, run_id, seq)` 三元组防乱序与过期更新 |
| **乐观并发令牌** | 写计划接口强制校验 `config_revision` 与 `snapshot_revision`，任一不匹配返回 `EngineError(Conflict)` 并触发视图刷新 |
| **错误结构** | 统一返回 `EngineError { category, server_code, sqlstate, phase, known_effect, safe_to_retry, next_action, ui_detail, diagnostic_detail }`，UI 提示与诊断导出使用独立净化规则 |
| **错误分类映射** | `Network` / `Auth` / `Permission` / `Syntax` / `Constraint` / `Conflict`（含 `RowAlreadyDeleted`） / `Cancelled` / `Protocol` / `UnknownCommit`（触发 `VerificationItem`） / `Internal` |
| **时间戳格式** | 引擎与 Swift 边界所有元数据时间戳统一 UTC ISO-8601 字符串；数据库业务时间单元格通过 `TypedValue::Temporal` 保持原始字面值与精度 |

---

## 10. 开发环境与统一命令

### 10.1 工具链要求

| 工具 | 锁定/最低版本 | 说明 |
|---|---|---|
| macOS | `15.0+`（Apple Silicon） | 运行、签名与 UI 实机验证环境 |
| Xcode / Swift | Xcode `16.2+`（双外观 `.icon` 需 `26+`），Swift `6.0` | 由 `scripts/doctor.sh` 检测并输出主图标方案建议 |
| Rust / Cargo | `1.101.0`（`rust-toolchain.toml` 锁定） | 附带 `rustfmt`、`clippy`、`aarch64-apple-darwin` target |
| Docker / OrbStack | 任意稳定版 + 镜像 `mysql:8.4.4` & `postgres:17.2` | 仅用于 `test-dbs.sh` 与基准测试 |
| 质量工具 | `cargo-deny`、`swiftformat`、`swiftlint` | 由 `scripts/doctor.sh` 校验版本 |

### 10.2 统一脚本入口（`scripts/`）

所有脚本统一 `set -euo pipefail` 并引入 `scripts/lib.sh`；缺少前置条件时明确非零退出，严禁以伪造成功输出替代运行：

```bash
./scripts/doctor.sh            # 核对芯片、macOS、Xcode、Swift、Rust、Docker 与 icon/ 资产完整性
./scripts/dev-dbs.sh up        # 启动本机固定 mysql:8.4.4 + postgres:17.2 容器并导入 fixtures/ 合成双环境数据
./scripts/dev-dbs.sh down      # 销毁本机临时测试容器
./scripts/gen-bindings.sh      # 编译 Rust 静态库并重新生成 Swift UniFFI 绑定
./scripts/check.sh             # 【唯一权威验收】格式 + clippy + cargo-deny + 边界 DAG + 绑定零漂移 + Rust 单测 + SwiftLint + Swift 单测
./scripts/build-macos.sh       # 构建 TableRay.app（支持 --debug / --beta / --release / --auto-rust / --skip-rust）
./scripts/dev-macos.sh         # 本地快速 Debug 增量构建并重启 TableRay.app（支持 --watch 监听自动重编重启）
./scripts/test-dbs.sh          # 运行 PR 快轨真实 MySQL 8.4 + PostgreSQL 17 集成测试、并发冲突与断线故障注入（支持 --mysql / --pg）
./scripts/test-dbs-matrix.sh   # 逐容器运行多版本 Docker 验收矩阵（MySQL 5.7/8.0/8.4/9.1、MariaDB 11.4、PG 12–18）
./scripts/bench-results.sh     # 运行 200 列宽表与 100 万行流式导出性能/内存采样
./scripts/bump_version.sh      # 一键同步调整整个项目的版本号（支持 show / --check / major / minor / patch / build / X.Y.Z[-pre]）
./scripts/package-dmg.sh       # 构建 Release TableRay.app 并打包 TableRay-<版本>-macOS.dmg（支持 --unsigned / --skip-build）
```

### 10.3 CI 双轨流水线（`.github/workflows/ci.yml`）

利用核心引擎 100% 脱离 Apple 平台 API 的特性，CI 拆分为两条并行轨道，以最低 Runner 成本在每次 PR 上跑满双库集成与 macOS 原生构建：

| CI 轨道 | 运行环境 | 必过检查 |
|---|---|---|
| **`engine-linux`** | `ubuntu-latest` + 原生 GitHub `services:`（`mysql:8.4.4` & `postgres:17.2`） | `rustfmt`、`clippy -D warnings`、`cargo-deny`、`check-boundaries.sh`、Rust 单测、完整 `tableray-acceptance` 双库集成与真实 TCP 断线故障注入 |
| **`macos-app`** | `macos-15`（Apple Silicon） | `gen-bindings.sh --check`、`gen-bindings.sh` 组装 gitignore 的 `TableRayCoreFFI.xcframework`、`swiftformat`、`swiftlint`、`swift test`（`TableRayApp` 包秒级单测）、`build-macos.sh` |
| **`multi-version-matrix`**（Nightly / 手动 / 发版前） | `ubuntu-latest` + `strategy.matrix` 多版本容器 | 经 `scripts/test-dbs-matrix.sh` 与 `tableray-acceptance --suite me1` 覆盖 MySQL `5.7 / 8.0 / 8.4 / 9.1`、MariaDB `11.4`、PG `12 / 14 / 16 / 17 / 18` 及全部 Tier 1 代表性 `TCP RST` 故障注入 |

### 10.4 Release DMG 流水线（`.github/workflows/release.yml`）

推送符合 `x.x.x` 或 `vx.x.x` 的 tag，或在 GitHub Actions 手动发起并指定已存在的同格式 tag 时，在 `macos-15` 上执行：

1. 校验 tag 格式，并确认其核心版本与 `engine/Cargo.toml` / `Info.plist` 一致；
2. 运行 `./scripts/gen-bindings.sh` 组装 `TableRayCoreFFI.xcframework`，再跑 `./scripts/check.sh` 质量门禁；
3. 调用 `./scripts/package-dmg.sh` 生成 `TableRay-<版本>-macOS.dmg`；
4. 将 DMG 作为 GitHub Release 资产发布，并同步上传 workflow artifact 供下载。

Developer ID 签名与公证仍按第 11 节作为 `M6` 发布门禁；在证书与公证凭据接入前，Release 流水线产出未签名 DMG，并在 Release 说明中标明。

---

## 11. 构建、签名与发布方案

- **三渠道运行环境硬隔离（从 M0 生效）**：
  - `Debug`、`Beta`、`Release` 通过三份 `.xcconfig` 强制使用各自独立的 **Bundle ID 后缀**（如 `.debug` / `.beta` / 正式 ID）、**Keychain Service 名**与 **`Application Support` 数据目录**（如 `TableRay-Debug` / `TableRay-Beta` / `TableRay`），确保开发者本机并行自用与调试零串库；
  - 核心引擎初始化显式接收 `data_dir` 参数，无界面验收与单测一律指向临时目录。
- **Debug vs Release**：
  - Debug 构建采用增量 Cargo `dev` 静态库快速联调；
  - Release 构建使用 `cargo build --release --target aarch64-apple-darwin`（开启 `lto = "thin"`、`codegen-units = 1`、剥离调试符号单独归档 dSYM），经 `xcodebuild archive` 生成 `TableRay.app`。
- **签名、公证与打包**：
  - 发布前在 `docs/ops/release-checklist.md` 固定唯一 `Bundle ID`、Keychain Access Group 与应用数据目录名；
  - 开启 Hardened Runtime，使用 Apple Developer ID Application 证书签名，经 `xcrun notarytool submit --wait` 公证并 `stapler staple`，打包为 `TableRay-<版本>-macOS.dmg`；
  - GitHub 发布入口为 `.github/workflows/release.yml`：推送 `x.x.x` / `vx.x.x` tag，或手动 `workflow_dispatch` 并指定已存在的同格式 tag；产物文件名固定为 `TableRay-<版本>-macOS.dmg`。
- **渠道与升级演练**：
  - 区分 Stable / Beta 渠道；1.0 初期采用手动下载更新，避免未演练完善的自动更新引发安装损坏；
  - 每次发版前在全新 macOS 标准用户下完整演练：首次启动 → 旧版 SQLite 样本自动备份升级 → 降级旧程序拒写新库 → 无密码连接清单迁出与恢复。

---

## 12. 测试策略

| 测试层级 | 覆盖目标 | 工具与运行入口 | CI 门禁 |
|---|---|---|---|
| **Rust 单元测试** | `TypedValue` 精度、SQL 词法切分、差异规范化、计划生成、CSV 往返、SQLite 迁移 | `cargo test --workspace`（`scripts/check.sh`） | 每次提交必过 |
| **架构与设计边界测试** | Rust crate DAG 零循环/零越权、SwiftLint `DESIGN.md` 守卫、UniFFI 生成零漂移、`cargo-deny` 许可审计 | `scripts/check-boundaries.sh` + `scripts/check.sh` | 每次提交必过 |
| **真实双库集成测试** | MySQL 8.4 与 PostgreSQL 17 四档 TLS、只读账号、多结果集、零行、精度往返、PG `InTransactionAborted`、`ReadOnlyGuard` 服务端只读会话 | `tableray-acceptance` + Docker `mysql:8.4.4` / `postgres:17.2`（`scripts/test-dbs.sh`） | PR / 合并前必过 |
| **并发与故障注入测试** | 双库整行锁定复核冲突、`RowAlreadyDeleted`、发送 `COMMIT` 前/中/回包前真实 `TCP RST` 断线、`VerificationItem` 门控与重启恢复、双库 100 轮并发取消 | 内嵌于 `tableray-acceptance` 的本地真实 TCP 协议帧代理（`127.0.0.1:0` → Docker MySQL/PG，生产驱动零测试钩子，`scripts/test-dbs.sh` / `engine-linux` CI） | M3 起发版阻断 |
| **离线一致性验证** | 同一 `SchemaSnapshot`（MySQL 与 PostgreSQL 双套黄金样本）经桌面端调用链与无界面入口产出一致的 `SchemaDiff` 与迁移 SQL | `fixtures/snapshots/` 黄金样本比对 | M5 起发版阻断 |
| **桌面端 UI 与交互测试** | 键盘路径 `⌘K / Space / Esc`、IME 选词防误触、同窗唯一标签、关闭草稿/事务保护、菜单栏三态与零泄露、宽窄窗明暗截图 | XCTest / XCUITest + `docs/acceptance/Txx.md` 人工复核 | M1 起逐里程碑 |
| **性能与内存基准** | 冷启动、10 万行首屏、60 Hz 滚动、200 列+8 MiB 长值、100 万行流式导出内存峰值 | `scripts/bench-results.sh` + Instruments 采样 | M1 基线，M6 发布门禁 |

---

## 13. 分阶段落地计划

### 13.1 总览

| 阶段 | 对应蓝图与开发卡 | 内容概要 | 参考有效工时（双引擎） | 依赖 |
|---|---|---|---:|---|
| **M0 · 工程骨架与核心尖刺** | 前置（含 `D00`） | 仓库骨架（含 `transport` + `mysql` + `postgres` + 薄壳/`TableRayApp`）、三渠道隔离、`AGENTS.md`、`icon/` 接入、`scripts/check.sh`、双轨 CI 与 **M0 必过尖刺 `S1 / S2 / S3a / S3b / S4`** | 20～35 h | 无 |
| **M1 · 原型验证（0.0）** | `蓝图 M1`（`D01–D06`） | 原生双环境查表原型、菜单栏三态、MySQL 8.4 + PostgreSQL 17 真实只读流式读取与取消、无界面双库验收、宽表/百万行导出基准 | 45～80 h | M0 |
| **M2 · 只读自用（0.1）** | `蓝图 M2`（`S6` + `T01`, `T03`） | **先过 `S6`（TextKit 2 + Tree-sitter）**；连接中心、对象树延迟加载（含 PG 三层 Schema）、稳定键分页、独立会话 SQL 执行与多结果集、PG 事务中止态、只读自用一周 | 90～150 h | M1 |
| **M3 · 编辑与导出（0.3）** | `蓝图 M3`（`D07`, `T02`, `T06`） | 双库整行锁定复核编辑、三值冲突、真实 TCP 代理断线故障注入、`VerificationItem` 分级门控、CSV/JSON 流式原子导出与任务中心 | 125～220 h | M2 |
| **M4 · 开发主力（0.6）** | `蓝图 M4`（`S5` + `T04`） | **先过 `S5`（OpenSSH + `SSH_ASKPASS`）**；双库单表白名单 DDL 执行与发送 SQL、CSV 预检分批导入、四档 TLS 与 SSH 隧道、脚本运行、基础补全、关闭保护 | 150～265 h | M3 |
| **M5 · 跨环境审查（0.9）** | `蓝图 M5`（`T05`） | 同方言库级/Schema 级与单表结构比较（MySQL + PG 强类型规范化器）、候选改名裁决、迁移包导出、离线一致性、可访问性与 5 人内测 | 120～210 h | M4 |
| **M6 · 稳定发布（1.0）** | `蓝图 M6` | 签名公证、`.dmg` 打包、升级/降级/无密码迁出恢复演练、双引擎全量性能/耐久回归与发布清单 | 80～155 h | M5 |

### 13.2 工程骨架与 Just-In-Time 技术验证尖刺（`S1–S6`）

#### M0 工程交付
- 初始化 `engine/` Rust Workspace（`domain`、`transport`、`runtime`、`mysql`、`postgres`、`ffi`、`acceptance` 最小骨架）与薄 `apps/macos/TableRay.xcodeproj` + `Packages/TableRayApp` / `TableRayBridge` 可启动原生空窗口（三渠道 Bundle ID / 数据目录隔离自 M0 生效）；
- 接入 `icon/TableRayUI.xcassets`（欢迎页/关于窗 `TableRayArtwork` + 菜单栏三态模板，经 `AppAssets.swift` 从 `Bundle.main` 读取）及 `S1` 判定的主图标方案；
- 创建 `AGENTS.md`（固化文档权威顺序 `blueprint.md > DESIGN.md > dev-landing.md > plan-*.md > code`、红线规则与脚本入口）与 `docs/agents/` 指针；
- 落地 `scripts/doctor.sh`、`scripts/dev-dbs.sh`、`scripts/gen-bindings.sh`、`scripts/check-boundaries.sh`、`scripts/check.sh`、`scripts/build-macos.sh` 及 `.github/workflows/ci.yml` 双轨 CI。

#### 技术验证尖刺（按 Just-In-Time 准入分级，每项结论必落 `docs/adr/`）

| 编号 | 准入时机 | 验证内容 | 通过标准 | 失败回退预案 |
|---|---|---|---|---|
| **S1** | **M0（进 M1 前）** | 本机 Xcode 工具链对 `icon/TableRay.icon` 双外观图标编译与系统默认/深色/自动切换实测 | 编译零报错，Finder 与 Dock 随系统外观正确切换且无运行时 Dock 覆写 | 记录工具链版本限制，切换为 `icon/Classic.xcassets` + 唯一根视图 `TableRayDockAppearance` |
| **S2** | **M0（进 M1 前）** | UniFFI 批量传输 `10 万行 × 20 列` `TypedValue` 批次（`512 行 / 1 MiB`）的延迟与内存开销 | 首批跨 FFI 解码至可用 `P95 ≤ 40 ms`（为 UI 布局留足 `150 ms` 预算），无内存泄漏 | 按 `ADR-0003` 将 `read_batch` 内部载荷切为紧凑二进制帧 + Swift 解码，上层零改动 |
| **S3a** | **M0（进 M1 前）** | `mysql_async` + `tableray-transport (rustls)` 对 `mysql:8.4.4` 的 `caching_sha2_password`、多结果集、精度类型、`KILL QUERY` 取消与 `SET SESSION transaction_read_only = ON` 实测 | 全部特性按契约通过，四档 `tls_policy` 行为精确且无静默降级 | 锁补丁或补写驱动协议适配层，进入 M1 前闭环 |
| **S3b** | **M0（进 M1 前）** | `tokio-postgres` + `tableray-transport (rustls)` 对 `postgres:17.2` 的 `SCRAM-SHA-256`、Extended Query 流式 `RowStream`、`NUMERIC`/`TIMESTAMPTZ`/`BYTEA`/未知 OID、`CancelToken` 取消、`InTransactionAborted` 与 `SET SESSION CHARACTERISTICS AS TRANSACTION READ ONLY` 实测 | 全部特性按契约通过，四档 `tls_policy` 共用 `rustls` 校验零降级，取消无残留 | 补齐自定义二进制/文本 OID 解码器或独立 `Control` 会话 `pg_cancel_backend`，进入 M1 前闭环 |
| **S4** | **M0（进 M1 前）** | AppKit `NSTableView` 在 `200 列 × 10 万行` + 含 `8 MiB` 长值预览下连续 30 s 滚动帧率与内存 | 60 Hz 滚动 `P95 ≤ 20 ms`、无 `> 100 ms` 掉帧，横向滚动流畅 | 启动虚拟列裁剪优化；仍不达标则在 ADR 中立项局部自绘网格主体 |
| **S6** | **进 M2 前** | TextKit 2 `NSTextView` + 中文输入法 + 后台 Tree-sitter 高亮在 10,000 行 SQL 下的编辑流畅度与撤销栈 | 输入法选词零错乱，连续输入无主线程卡顿，语法异常时平滑降级纯文本 | 超大文件阈值以上自动关闭全量 Tree-sitter 仅高亮可视窗 |
| **S5** | **进 M4 前** | `tableray-transport` 系统 `/usr/bin/ssh` 隧道生命周期管理、`SSH_ASKPASS` + `SSH_ASKPASS_REQUIRE=force` 托管口令传递、`StrictHostKeyChecking=yes` 主机密钥阻断与进程组回收 | 主机密钥篡改 100% 阻断，重复开关 50 次无孤儿 `ssh` 进程且无凭据落盘/入参 | 改选纯 Rust `russh` 承接隧道层（保留 `TunnelProvider` SPI 不变） |

### 13.3 M1–M6 工程拆解（摘要）

- **M1（0.0 原型）**：引擎落地 `TypedValue`、MySQL 8.4 与 PostgreSQL 17 只读流式 `QueryRun`、防竞态 `cancel_run`、百万行导出基准样例与 `tableray-acceptance` 双库首条链路；桌面端落地双环境合成查表、`⌘K`、`Space` 检查器、焦点恢复与 `MenuBar/StatusBarController`；产出 `D06` 复盘决策。
- **M2（0.1 只读自用）**：引擎落地本地 SQLite `V001` 迁移、`ConnectionProfile` 修订管理、`SafetyProfile`、双引擎 `ObjectIdentity`（含 PG `database → schema → table` 三层延迟采集）、稳定键分页、双引擎 SQL 词法切分（含 PG `$$`）与多结果集、PG `InTransactionAborted` 追踪；桌面端落地连接中心、对象树、表浏览与 SQL 标签；通过双库 `T01`/`T03` 验收。
- **M3（0.3 编辑与导出）**：**先跑通双库无界面并发与断线故障注入（`D07`）再接 UI**；引擎落地 `ADR-0001` 双库整行锁定复核、`ADR-0002` `verification_items` 与分级写入门控、RFC 4180 / 电子表格 CSV 与 JSON 流式原子导出；桌面端落地暂存编辑、三值冲突审查、任务中心与待核实核验闭环；通过双库 `T02`/`T06` 导出验收。
- **M4（0.6 开发主力）**：引擎落地双库单表白名单 DDL 执行与快照漂移复检、CSV 全量预检与分批遇错即停导入（`InsertOnly` / `InsertIgnore` + 导出剩余行）、`ScriptRun` 逐条三段报告、共用四档 TLS 与 OpenSSH 隧道；桌面端落地结构设计器（含高风险一键发 SQL 与方言 DDL 事务告知）、导入向导、基础补全、同窗单表唯一标签与关闭草稿/事务保护；通过双库 `T04`/`T06` 导入验收。
- **M5（0.9 跨环境审查）**：引擎落地 `T05` 同方言整库/Schema 级与单表结构比较（MySQL 8.4 与 PostgreSQL 17 各自规范化器）、候选改名分组、迁移包导出与双库离线一致性测试；桌面端落地专用比较工作区（方向锁定/反转重置/元数据过滤）、完整可访问性与窄窗适配；完成 5 人安全理解测试与旧版 SQLite 升级迁移演练。
- **M6（1.0 稳定发布）**：完成签名公证、`.dmg` 打包、干净账户安装与无密码清单恢复、双引擎全量性能/百轮取消耐久回归与 10 开发日 / 30 任务 $\ge 80\%$ 独立完成率实测。
- **后续（1.x+ 技术预留）**：通过 `tableray-domain` SPI 无侵入新增 `tableray-sqlite` / MySQL 8.0 / MariaDB / Redis / 时序库、跨环境分步受控同步、T07 分块数据归并同步、XLSX 编解码器、以及直接复用 `tableray-runtime` 的 `tableray-cli` 与项目级受控 `tableray-mcp`。

---

## 14. 风险与应对

| 风险类别 | 具体风险 | 影响 | 应对措施 |
|---|---|---|---|
| **工具链兼容** | 目标 Mac Xcode 版本暂不支持 `icon/TableRay.icon` 双外观格式 | 主图标构建失败或外观不切换 | `M0 (S1)` 首个验证；不兼容时零成本切入 `icon/Classic.xcassets` 方案并记录 ADR |
| **跨语言性能** | 200 列宽表经 UniFFI 转换出现拷贝瓶颈导致首屏超 `150 ms` | 破坏 TablePlus 级流畅体验 | 坚持批次级传输 + 超长值 `Unloaded` 懒加载；`M0 (S2)` 实测，必要时热点批次换扁平字节缓冲 |
| **并发与取消竞态** | `KILL QUERY` / `pg_cancel_backend` 命中重连后的同连接号或代理路由错位导致误杀 | 生产/测试库误中断他人查询 | 严格校验实例身份与 `session_gen`（PG 优先使用协议 `CancelToken`）；冻结派发直至协议清理完毕；代理不可验时阻断控制取消（`蓝图 §5.3`） |
| **双引擎范围膨胀** | 1.0 同步支持 MySQL 8.4 与 PostgreSQL 17 使驱动、规范化与回归成本上升约 25–35% | 拖慢单人交付节奏或稀释其中一库质量 | 严格锁死双库单一补丁基线（`mysql:8.4.4` + `postgres:17.2`），由 `tableray-acceptance` 共用同一套参数化契约测试跑通双库；若工期吃紧，优先收缩 PG 高级类型原位编辑（降级只读），绝不降级并发与待核实安全门禁 |
| **未知提交二次误写** | 断线后用户误判失败而重新点击提交，造成重复写入或数据损坏 | 严重数据事故（发布阻断项） | 落盘 `VerificationItem` + `Object` 级硬阻断 / `Database` 级二次确认 + 同 `plan_id` 幂等拒重（`ADR-0002`） |
| **SSH 僵尸进程与密钥变更** | 异常崩溃残留 `ssh` 隧道进程，或内网重装主机引发中间人风险 | 端口泄漏或安全漏洞 | 进程组绑定清理 + `StrictHostKeyChecking=yes` 阻断；`M0 (S5)` 压测不通过即转纯 Rust `russh` |
| **开源许可证合规** | 静态链接进商业/独立分发包的 Rust crate、SwiftPM 依赖、字体或 Tree-sitter 语法含 **GPL / AGPL** 传染性许可 | 阻断独立买断/闭源商业分发 | 在 `engine/deny.toml` 显式设置许可白名单（仅允许 `MIT`、`Apache-2.0`、`BSD-2/3-Clause`、`ISC`、`Zlib`、`Unicode-3.0`、`MPL-2.0` 审慎评估），`scripts/check.sh` 强制阻断任何 GPL/AGPL 引入；同步维护 `docs/ops/third-party-licenses.md` |

---

## 15. 开发规范

1. **文档权威顺序**：始终遵循 `blueprint.md > DESIGN.md > dev-landing.md > plan-*.md > code`。任何改变产品语义的改动**必须先按 Sync 模式更新 `blueprint.md`（与必要 ADR/Glossary）**，再同步 `DESIGN.md` / `dev-landing.md` 与代码。
2. **分支与提交**：主干 `main` 始终可构建通过 `./scripts/check.sh`；按单张开发卡拉取短生命周期特性分支，采用 Conventional Commits（`feat(grid): ...`、`fix(session): ...`、`docs(adr): ...`）。
3. **单一验收入口**：本地自检与 CI 统一调用 `./scripts/check.sh`；禁止跳过 lint、边界校验或删除失败样本换取绿灯。
4. **迁移不可变**：`engine/crates/runtime/migrations/` 下已合入的 SQL 文件永不修改，仅追加新版本；结构变更同步验证旧版样本升级与降级拒写。
5. **生成物与凭据红线**：严禁手改 `TableRayBridge/Generated/`；严禁把真实凭据、个人数据库地址、真实业务截图或 `TableRay-Light-Dark/` 原包提交入库。
6. **变更评审顺序**：每次评审优先排查五类阻断问题——① 数据误写/覆盖 ② 数值与编码精度损失 ③ 凭据/菜单栏敏感信息泄漏 ④ 主线程阻塞 I/O 或逐格 FFI ⑤ 未知提交被自动重放或取消状态伪报。

---

## 附录 A：蓝图概念与代码对照

| 蓝图概念（见 `GLOSSARY.md`） | 本地 SQLite 表 | 核心引擎模块（Rust） | 桌面壳层模块（Swift） |
|---|---|---|---|
| **连接配置 / 环境标签 / 安全护栏档位 / TLS·SSH** | `connection_profiles` | `domain::connection` · `runtime::connection` · `transport::tls` / `ssh` | `TableRayApp/ConnectionCenter/` · `DesignSystem/` |
| **目标身份 / 模式命名空间 / 能力矩阵** | 嵌入 `schema_snapshots` / `change_plans` / `verification_items` | `domain::identity` · `domain::capability` · `mysql::capabilities` · `postgres::capabilities` | `TableRayApp/Workspace/` · `ObjectBrowser/` · `Services/CommandRegistry` |
| **会话 / 会话代次 / 查询执行 / 脚本执行** | `query_history`（按 `SafetyProfile` 门控） | `runtime::session` · `mysql::session` / `cancel` · `postgres::session` / `cancel` | `TableRayApp/SqlEditor/` · `Workspace/` |
| **类型化值 / 浏览与分页** | 内存有界批次缓冲（不落盘） | `domain::value` · `runtime::grid::browse` · `mysql::decode` · `postgres::decode` | `TableRayApp/DataGrid/`（`NSTableView` + 行检查器） |
| **编辑草稿 / 行变更计划 / 三值冲突** | `change_plans`（草稿仅内存） | `runtime::grid::draft` · `runtime::grid::apply` | `TableRayApp/DataGrid/`（暂存角标 + 审查/冲突面板） |
| **结构快照 / 候选改名 / 迁移计划** | `schema_snapshots` · `change_plans` | `domain::schema` · `runtime::schema` · `mysql::metadata` / `normalizer` · `postgres::metadata` / `normalizer` | `TableRayApp/SchemaDesigner/` · `SchemaCompare/` |
| **后台任务 / 执行回执** | `task_jobs` · `execution_receipts` | `runtime::transfer` · `runtime::task` | `TableRayApp/TransferTasks/` |
| **待核实项（Object / Database 门控）** | `verification_items` | `domain::verification` · `runtime::task::verification` | `TableRayApp/TransferTasks/` · `Workspace/` · `MenuBar/` |
| **工作区布局 / 命令注册 / 菜单栏入口** | `workspace_layouts` · `format_migrations` | `runtime::storage` | `TableRayApp/Workspace/` · `Services/` · `MenuBar/` · `DesignSystem/AppAssets` |
