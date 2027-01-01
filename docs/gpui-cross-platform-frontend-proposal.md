# TableRay GPUI 跨平台前端评估与分期 1:1 复刻技术方案

> 保留现有 `apps/macos`（SwiftUI + AppKit）原生前端实现，新增基于 **GPUI** 的跨平台桌面前端，直连 Rust 核心引擎并实现与现有 macOS 端 1:1 功能、交互与视觉语义复刻。
> **平台交付策略：一期仅聚焦 macOS（单端打穿 + 架构预留跨平台接缝） → 二期扩展 Linux → 三期扩展 Windows。**

| 元信息 | 内容 |
|---|---|
| **文档编号** | `RFC / Technical Proposal · GPUI Cross-Platform Frontend` |
| **文档版本** | `V1.1`（调整为三期平台递进路线：一期 macOS → 二期 Linux → 三期 Windows） |
| **编制日期** | `2027-01-01` |
| **权威层级对齐** | 遵循 `blueprint.md > DESIGN.md > dev-landing.md > plan-*.md > code`（立项批准后同步修订上游文档并立项新 ADR） |
| **依据基线** | `blueprint.md` (V1.2) · `DESIGN.md` (V1.2) · `dev-landing.md` (V1.2) · `GLOSSARY.md` · `AGENTS.md` · `docs/plan-m4.md` · 仓库 `main` 当前实测代码 |
| **文档状态** | `评审稿（未改动现有代码与上游基准文档）` |

---

## 1. 执行摘要（Executive Summary）

### 1.1 综合结论与分期策略价值

**结论：采用「一期 macOS 单端打穿 → 二期 Linux → 三期 Windows」的分期路线是最优工程解。**

将平台扩展解耦为三期，带来了四项关键收益：
1. **一期零改动核心引擎（`engine/` 0 侵入）**：实测审计表明，现有 `engine/` 在 macOS 与 Linux 上已原生可用，主要跨平台缺口集中在 Windows（`tableray-transport/src/ssh.rs` 的 POSIX 进程组/FIFO 及 `tableray-runtime` 的 Windows ACL/原子覆盖）。将 Windows 排在三期后，**一期无需修改 `engine/` 任何代码**，彻底避免扰动当前稳定交付线。
2. **优先落在 GPUI 最成熟的平台上**：macOS 是 GPUI（Zed 首发平台）打磨最完善的后端（Metal + CoreText + `NSTextInputClient` + 原生菜单/Dock 菜单），且开发者可在本机直接与 `apps/macos`（SwiftUI/AppKit）并排逐像素、逐交互 1:1 校验。
3. **一期大幅降险减负，同时通过硬接缝避免二/三期返工**：一期集中全部精力完成 12 大业务模块 1:1 复刻与宽表虚拟网格攻坚，但在架构层面强制落地 5 条跨平台抽象红线（内嵌 SVG 图标、`secondary` 逻辑修饰键、`PlatformServices` trait 隔离、零平台依赖的状态层、标题栏/菜单槽位预留），确保二期 Linux 与三期 Windows 只需增量补齐平台适配层与少量引擎加固，无需重写任何业务视图。
4. **二期 Linux 成本远低于三期 Windows**：Linux 复用现有 POSIX OpenSSH 隧道与 `0700`/`0600` 文件权限，二期只需聚焦 Wayland/X11、Fcitx5/IBus、Secret Service 与 AppIndicator 托盘；最重的 Windows 引擎改造与 Win32 IME/Job Object/DACL 放在三期独立攻坚，风险完全可控。

### 1.2 三期全景评估总览

| 阶段 | 目标平台 | 引擎改动 | 核心聚焦与攻坚点 | 参考工时（单人+AI） | 风险等级 |
|---|---|---|---|---:|---|
| **一期（Phase 1）** | **macOS**（Apple Silicon `arm64`） | **无（0 改动）** | 独立 Workspace、Tokio↔GPUI 桥接、DesignSystem 4 外观×4 高程、定制宽表虚拟网格、12 大业务模块 1:1 复刻（对齐 M0–M4）、跨平台抽象接缝固化 | **314～440 h**（核心 MVP 约 210～290 h） | 中低 |
| **二期（Phase 2）** | **Linux**（`x86_64` / `arm64`） | 极微（仅确认 Linux 容器与 SSH 回归） | Wayland 优先 / X11 回退、Fcitx5/IBus IME、`xdg-desktop-portal` 外观与高对比度、Secret Service + 无 keyring 降级、StatusNotifierItem 托盘、`Ctrl` 键位与客户端标题栏菜单、`.AppImage`/`.deb` 打包 | **65～95 h** | 中 |
| **三期（Phase 3）** | **Windows**（`x86_64` / `arm64`） | **定向改造**（`ssh_windows.rs` + `platform_fs.rs`） | Win32 Job Object + Named Pipe `SSH_ASKPASS`、Windows 当前用户 DACL 与 `MoveFileExW` 原子替换、DirectX 11 / Per-Monitor V2 DPI、微软拼音 `WM_IME`、Windows Credential Manager、Win32 托盘、`.msi`/`.exe` 与签名 | **95～135 h** | 中高 |
| **三期合计** | **macOS + Linux + Windows** | — | — | **474～670 h**（分阶段投入，每期独立可交付） | — |

---

## 2. 现有代码库现状基线盘点

### 2.1 Rust 核心引擎（`engine/`，Edition 2024，Rust `1.101.0`）

| Crate | 文件数 | 代码行数 | 边界层级 | macOS（一期） | Linux（二期） | Windows（三期） |
|---|---:|---:|---|---|---|---|
| `tableray-domain` | 16 | 3,727 | `OPEN`（零 I/O） | 就绪 | 就绪 | 就绪 |
| `tableray-transport` | 4 | 1,756 | `CLOSED` | 就绪（`S5` 已过） | 就绪（POSIX FIFO/pgid） | **需三期改造**（Job Object + Named Pipe） |
| `tableray-runtime` | 22 | 16,281 | `CLOSED` | 就绪 | 就绪 | **需三期改造**（DACL + `MoveFileExW`） |
| `tableray-mysql` | 6 | 3,014 | `CLOSED` | 就绪 | 就绪 | 就绪 |
| `tableray-postgres` | 6 | 3,629 | `CLOSED` | 就绪 | 就绪 | 就绪 |
| `tableray-ffi` | 6 | 4,628 | UniFFI 组装层 | 仅服务 `apps/macos`，GPUI 跳过 | 同左 | 同左 |
| `tableray-acceptance` | 10 | 4,859 | 无界面验收 | 就绪 | 就绪 | 三期补 Windows CI 验收 |
| **合计** | **70** | **37,894** | — | **一期 0 改动** | **二期近似 0 改动** | **三期定向改造** |

### 2.2 macOS 前端待 1:1 复刻范围（`apps/macos/Packages/TableRayApp/`）

当前已交付至 `M4`，共 **160 个业务 `.swift` 文件 / 35,280 行**（外加 18 个测试文件与薄壳 `TableRayShell`）：

| 目录模块 | 文件数 | Swift 行数 | 关键承载内容 | 在 GPUI 一期的处理方式 |
|---|---:|---:|---|---|
| `Services/` | 38 | 9,072 | `EngineClient*` + FFI 映射（~3,500 行）、`ConnectedWorkspaceController*`、`TabDocumentModels`、`CommandRegistry`、`KeychainStore` | **省去 ~3,500 行 FFI 映射**；控制器、命令总线与 Tab 状态机迁入零平台依赖的 `tableray-gpui-state`；Keychain 经 `SecretStore` trait 接入 macOS Keychain |
| `Workspace/` | 25 | 5,891 | 工作区骨架、顶栏、TabBar、三段式侧栏（对象/查询/历史）、分页底栏、筛选抽屉、`⌘K` 快速打开、关闭保护汇总 | 1:1 复刻布局、三断点折叠与全部快捷键语义 |
| `SchemaDesigner/` | 27 | 5,567 | 7 列结构网格、索引网格、右侧列属性检查器、表属性弹窗、新建表弹窗、只读 DDL 气泡、原位分层风险 DDL 预览 Popover | 1:1 复刻高密度电子表格编辑与分层风险原位直执 |
| `DataGrid/` | 21 | 4,491 | `NSTableView` 宽表虚拟网格、内联编辑、行号沟槽徽标、TSV 粘贴分析、底部非模态 SQL 预览抽屉、三值并发冲突弹窗、整行检查器、`EditDraftStore`、`TypedValueFormatter` | 核心攻坚模块：双维虚拟 `DataGridView` + 纯 Rust `EditDraft` 状态机 + 全套弹窗抽屉 |
| `SqlEditor/` | 14 | 2,895 | TextKit 2 编辑器、行号沟槽、双引擎词法高亮、本地元数据补全引擎与浮窗、多结果集切换、`ScriptRun` 三段报告视图 | 封装 `gpui-base` 绳索编辑器 + 移植双引擎词法扫描与元数据补全 |
| `ConnectionCenter/` | 9 | 2,704 | 0 连接欢迎页、分组侧栏、连接卡片启动器、新建/编辑连接 Sheet、四档 TLS 与 SSH 隧道配置卡、无密码清单导入导出 | 1:1 复刻双态启动器、表单校验与三元标签 |
| `TransferTasks/` | 6 | 1,584 | CSV/JSON 导出 Sheet、CSV 全文件预检与导入向导 Sheet、任务中心与回执详情、待核实项只读探测与消警弹窗 | 1:1 复刻并经 `FileDialogProvider` 接入原生文件面板 |
| `DesignSystem/` | 8 | 1,241 | 四层表面高程动态令牌、分级语义透明度、WCAG AA 对比度按钮对、SQL 单源色板、三元横幅、品牌图标封装 | 1:1 映射为 `tableray-gpui-theme` + 内嵌 SVG 图标注册表（替代 SF Symbols） |
| `App/` | 7 | 1,183 | 单中心+多工作窗口生命周期、`ChannelEnvironment` 隔离、`AppPreferencesStore`、`AppearanceController`、整窗关闭拦截 | 映射为 GPUI 多窗口管理 + 渠道配置持久化 + 关闭拦截 |
| `ObjectBrowser/` | 2 | 482 | `NSOutlineView` 懒加载对象树（MySQL 2 层 / PG 3 层）+ 右键菜单 | 定制虚拟化 Tree + 右键菜单 |
| `Settings/` | 2 | 315 | 外观预览卡、菜单栏策略、窗口行为、网格密度与字号偏好 | 1:1 复刻单例设置窗口 |
| `MenuBar/` | 1 | 255 | 最小化菜单栏状态机（`Attention > Busy > Idle`）与零泄露菜单 | 抽象 `TrayBackend` trait（一期实现 macOS 菜单栏 18 pt 模板图） |
| **合计** | **160** | **35,280** | — | 预计一期净代码量约 **25,000～30,000 行 Rust** |

---

## 3. 技术选型与风险评估

### 3.1 GPUI 生态选型（截至 2026-12 最新现状）

1. **核心框架**：`gpui 0.3.0` + `gpui_platform`（2026-12-09 独立成仓 `github.com/zed-industries/gpui`，**Apache-2.0** 协议）。
   - 一期仅启用 macOS 必需特性（`gpui_platform/font-kit`），渲染走 Metal；
   - 二期在 `Cargo.toml` 条件编译中开启 Linux `wayland` + `x11`；
   - 三期开启 Windows 默认 Win32 + DirectX 11 + DirectWrite 后端。
   - **风险提示**：`gpui` 仍为 pre-1.0 且跟踪最新 stable Rust（仓库 `rust-toolchain.toml` 已在 `1.101.0` / Edition 2024），须在 `apps/gpui/Cargo.lock` 严格锁定版本。
2. **组件层混合架构（推荐）**：
   - **复用层**：选择性引入 `gpui-kit` / `gpui-base`（Apache-2.0，v0.12+），复用其成熟的绳索文本编辑内核（`InputState` / `TextareaState` / `EditorState`，含 IME `is_composing`、marked-text、行号沟槽、高亮注入）与 AccessKit 无障碍基础能力；所有第三方控件必须经由 TableRay 内部薄封装 crate `tableray-gpui-ui` 暴露，且样式 100% 覆写为 `DESIGN.md` 的 `SemanticTokens`。
   - **深度定制层**：核心 **宽表数据网格（`DataGridView`）**、**表结构/索引电子表格网格**、**懒加载对象树** 基于 GPUI 虚拟列表原语自主定制，确保 200 列+、行号沟槽三元符号、单元格草稿左侧边条、两段式内联编辑与 `↕` 热区展开等 TableRay 专属高密度体验做到像素级 1:1。

### 3.2 一期必须守住的 5 条「跨平台接缝红线」（防二/三期返工）

虽然一期只交付 macOS，但为了避免一期把代码写成“第二个 macOS 专有壳”，从第一行代码起即强制执行以下 5 条约束：

| 红线 | 一期（macOS）落地方式 | 为二期 Linux / 三期 Windows 带来的收益 |
|---|---|---|
| **1. 业务视图零 `#[cfg(target_os)]`** | 所有 OS 差异严格收口在 `tableray-gpui-platform` crate 的 trait 后面（`SecretStore`、`TrayBackend`、`ChannelPaths`、`SystemAppearanceMonitor`、`FileDialogProvider`），业务 crate 禁止出现任何平台宏 | 二/三期只需在 `platform` crate 新增 `linux.rs` / `windows.rs`，业务代码零修改 |
| **2. 图标零 SF Symbols** | 一期即建立内嵌 SVG 图标注册表（精选 MIT/ISC Lucide 图标 60–80 个 + 复用 `icon/Mark/TableRay-*.svg`），所有图标动态着色 | 三端图标 100% 像素一致，二/三期零图标替换工作量 |
| **3. 逻辑修饰键 `secondary`** | 所有 `Keystroke` 绑定与提示文本通过 `KeymapFormatter` 生成（`Primary` 在 macOS 显示 `⌘`，在 Linux/Windows 自动显示 `Ctrl`） | 杜绝硬编码 `⌘` 符号，二/三期快捷键自动本土化 |
| **4. 窗口铬层与菜单槽位解耦** | 窗口根容器 `WorkspaceChromeFrame` 抽象出「系统顶栏菜单（macOS）」与「客户端集成标题栏菜单（Linux/Windows）」两种布局槽位；一期激活 macOS 原生 `cx.set_menus` + 交通灯融合标题栏 | 二/三期直接切换 `ChromeMode::ClientSideDecorated`，无需改动工作区工具栏与主体布局 |
| **5. 零 GPU 纯 Rust 状态层** | `tableray-gpui-state` 仅依赖 `tableray-domain` 与标准库，承载 `TableEditDraft`、`SchemaDraft`、`CommandRegistry`、`SqlTokenizer`、`SqlCompletionEngine`、`PasteAnalyzer`、`CloseGuard` | 任何无 GPU 环境秒级跑完 100% 核心逻辑单测，与 `apps/macos` 18 套 Swift 测试对齐 |

### 3.3 许可证与依赖红线

- `apps/gpui` 配置独立 `apps/gpui/deny.toml`，继承 `engine/deny.toml` 全部严格约束：**仅允许商业友好宽松协议（MIT / Apache-2.0 / BSD / ISC / Zlib / Unicode-3.0），阻断 GPL / AGPL，继续硬阻断 `openssl-sys` 与 `native-tls`**。

---

## 4. 总体技术架构方案（零破坏共存）

### 4.1 仓库目录拓扑（独立 Workspace 隔离）

**核心原则**：不将 `apps/gpui` 并入 `engine/Cargo.toml`，保持 `engine/` 无图形库、无 GPU 依赖，完全不影响现有 `./scripts/check.sh` 与 `scripts/check-boundaries.sh`。

```text
TableRay/
├── blueprint.md / DESIGN.md / dev-landing.md / GLOSSARY.md
├── icon/                              # 双前端共享正式品牌资产源
│   ├── TableRay.icon/                 # macOS Swift 主图标
│   ├── TableRayUI.xcassets/           # macOS 应用内与菜单栏模板图（一期 GPUI 同源复用）
│   ├── Mark/                          # SVG 矢量标志（GPUI 三期通用）
│   └── desktop/                       # [二/三期新增] Linux .png / Windows .ico 及多分辨率托盘图
├── engine/                            # 共享 Rust 核心引擎（一期 0 改动；三期补 Windows SSH/ACL）
│   └── crates/{domain,transport,runtime,mysql,postgres,ffi,acceptance}
├── apps/
│   ├── macos/                         # [原样保留，零破坏] SwiftUI + AppKit 原生前端
│   └── gpui/                          # [新增] 独立 Cargo Workspace
│       ├── Cargo.toml
│       ├── deny.toml
│       ├── assets/
│       │   ├── icons/                 # 精选 Lucide SVG + 同步自 icon/Mark/ 的品牌 SVG
│       │   ├── fonts/                 # 内嵌保底开源等宽字体（二/三期 Linux/Win 字体回退保障）
│       │   └── locales/               # zh-CN / en 文案表（对齐 apps/macos Localizable.xcstrings）
│       ├── crates/
│       │   ├── state/                 # 零 GPU 纯 Rust 状态机与全部 ViewModel（可秒级单测）
│       │   ├── theme/                 # DESIGN.md V1.2 四层高程 + 四外观动态令牌 + SVG 图标索引
│       │   ├── platform/              # 平台抽象层：一期仅实现 macos.rs；二期加 linux.rs；三期加 windows.rs
│       │   ├── ui/                    # TableRay 内部 UI 原语层（定制宽表网格/树 + 薄封装 gpui-base）
│       │   └── app/                   # 二进制入口、Tokio 桥接、多窗口管理与 12 大 1:1 业务视图
│       └── packaging/
│           ├── macos/                 # [一期] Info.plist / .app / .dmg（独立 Bundle ID 与渠道隔离）
│           ├── linux/                 # [二期] .desktop / AppImage / .deb
│           └── windows/               # [三期] manifest / WiX(.msi) / NSIS(.exe)
└── scripts/
    ├── check.sh                       # 原样保留（Engine + Swift）
    ├── check-gpui.sh                  # [一期新增] GPUI fmt/clippy/deny/state单测/headless UI测试
    └── dev-gpui.sh                    # [一期新增] 本地快速构建启动 GPUI 客户端
```

### 4.2 架构分层与依赖关系

```mermaid
flowchart TB
    subgraph MacSwift["apps/macos (原样保留)"]
        SW["SwiftUI + AppKit"] --> BR["TableRayBridge (UniFFI)"] --> FFI["tableray-ffi"]
    end

    subgraph GPUI["apps/gpui (独立 Workspace · 一期 macOS / 二期 Linux / 三期 Windows)"]
        APP["tableray-gpui-app\n(多窗口 / 12大业务视图 / 引擎直连组装)"]
        UI["tableray-gpui-ui\n(定制双维虚拟网格 / 虚拟树 / 薄封装 gpui-base)"]
        TH["tableray-gpui-theme\n(DESIGN.md 四层高程 / 4外观 / SVG图标)"]
        ST["tableray-gpui-state\n(零GPU纯Rust状态机: Draft / SQL词法补全 / CommandRegistry / CloseGuard)"]
        PL["tableray-gpui-platform\n(Trait抽象: 一期 macos.rs | 二期 linux.rs | 三期 windows.rs\n+ Tokio↔GPUI 桥接)"]
    end

    subgraph ENG["engine/ (共享 Rust 核心引擎)"]
        RT["tableray-runtime (CoreEngineFacade)"]
        MY["tableray-mysql"]
        PG["tableray-postgres"]
        TR["tableray-transport (一期 macOS/Linux 已就绪; 三期补 Windows)"]
        DOM["tableray-domain (OPEN · 零I/O)"]
    end

    FFI --> RT & MY & PG
    APP --> UI & TH & ST & PL
    UI --> TH & ST
    APP --> RT & MY & PG & DOM
    ST --> DOM
    PL --> DOM
    RT --> DOM
    MY & PG --> TR & DOM
    TR --> DOM
```

### 4.3 Tokio 与 GPUI 双运行时桥接设计

`tableray-runtime`、`mysql_async` 与 `tokio-postgres` 强依赖 Tokio Reactor，不能直接在 GPUI 后台线程池 `.await`。由 `tableray-gpui-platform::async_bridge` 统一托管：
1. 进程启动时初始化唯一多线程 `tokio::runtime::Runtime`（线程名前缀 `tableray-io-*`）；
2. 提供 `TokioBridge::spawn_on_tokio(cx, fut)`：在 Tokio 池运行数据库/SQLite/文件流操作，通过 `oneshot` / `async_channel` 将强类型 `TypedBatch`、`RunEvent`、`TaskJobRecord` 零序列化拷贝推回 GPUI 前台协程并触发 `cx.notify()`；
3. GPUI 任务句柄被取消或窗口/标签关闭时，自动中止对应的流式拉取循环并通知引擎释放会话，杜绝后台句柄泄漏。

---

## 5. Design System 1:1 复刻规范（对齐 `DESIGN.md` V1.2）

### 5.1 四外观 × 四层表面高程（`tableray-gpui-theme`）

支持运行期**零重启实时切换**「跟随系统（默认）/ 浅色 / 深色」，并正交响应系统「提高对比度」（`Light` / `Dark` / `HighContrastLight` / `HighContrastDark` 四态完整解析）：

| 表面/令牌 | 用途 | Light | Dark | High-Contrast Light / Dark |
|---|---|---|---|---|
| **L0 · Canvas** | 数据/结构/索引网格、SQL 编辑器、只读 DDL 画布 | `#FFFFFF` | `#1E1E1E` | `#FFFFFF` / `#141414` |
| **L1 · Chrome** | 侧栏、标签底轨、表格底栏、工具栏 | `#F5F5F7` + `1px` 分隔线 | `#252527`（低于 L2） | `#EFEFF2` / `#1B1B1D` + 加实 `1px` 线 |
| **L2 · Elevated Card** | 连接卡片、激活标签/分段、检查器字段卡、历史卡 | `#FFFFFF` + `black 8%` 边 + `black 6%` 影 | **抬升灰 `#2E2E31`（约 `white 9%`）+ `white 12%` 内描边，零黑影** | 描边 `black 24%` / `white 28%` |
| **L3 · Floating Overlay** | SQL 补全浮窗、DDL Popover、自定义 Tooltip | `#FAFAFB` + `black 12%` 边 + `black 14%` 影 | `#303033` + `white 18%` 边 + `black 44%` 深影 | 描边 `35%` |
| **语义底色透明度曲线** | 网格增/改/删/冲突底纹、环境胶囊、横幅 | `8%–14%` | `14%–22%` | `22%–32%` |
| **网格列竖线** | 数据/结构/索引列分隔线 | `black 7%` | `white 10%` | `black 22%` / `white 24%` |
| **实心警示主按钮** | `🛡 审查并提交`（WCAG AA $\ge 4.5:1$） | 深琥珀 `#B35700` + `#FFFFFF` | 亮橙 `#FF9F0A` + `#0F0F0F` | 进一步提高对比度 |
| **交互强调色** | 视图激活、选区框、多结果集切换 | 独立 `interactive_accent`，严禁借用 `environment_dev` | 同左 | 描边 `85%–92%` |
| **SQL 单源色板** | SQL 编辑器 + DDL 气泡 + 变更 SQL 预览抽屉 | 7 类语义色单源共享，外观切换零延迟重绘 | 同左 | 同左 |

### 5.2 排版与字体策略（三期平滑演进）

- **一期（macOS）**：Chrome 无衬线使用系统字体（`SF Pro` / `PingFang SC`），技术数据与代码轨道使用 `SF Mono`（自动回退 `PingFang SC`），底部统计数字开启 OpenType `tnum` 等宽数字；网格字号（`11–14 pt`，默认 `12 pt`）、SQL 字号（`11–16 pt`，默认 `13 pt`、`1.45×` 行距）与三档行高（`23 / 26 / 28 pt`）全量支持即时偏好切换。
- **二期（Linux）**：Chrome 映射 `Inter / Noto Sans CJK SC`，等宽轨道映射 `JetBrains Mono`（内嵌保底）→ `Noto Sans CJK SC`。
- **三期（Windows）**：Chrome 映射 `Segoe UI / Microsoft YaHei UI`，等宽轨道映射 `Cascadia Mono / Consolas`（回退内嵌 `JetBrains Mono`）→ `Microsoft YaHei UI`。

---

## 6. 一期（macOS）12 大业务模块 1:1 复刻蓝图

一期完整对齐 `apps/macos` 当前 M0–M4 全部功能与交互细节：

1. **多窗口与全局生命周期（对标 `App/`）**：
   - 单例「连接中心」窗口 + 多实例「工作区」窗口（单连接优先聚焦、标题 `"{环境名} · {连接名}"`）+ 单例「设置」窗口；
   - macOS 原生顶栏菜单（`cx.set_menus`）与 Dock 右键菜单（`cx.set_dock_menu`）；
   - 整窗关闭（`on_window_should_close`）与应用退出（`on_app_quit`）全量汇总拦截（活动事务、`InTransactionAborted`、`EditDraft`、`SchemaDraft`、未保存 SQL、运行中 `ScriptRun`/`Import`）。
2. **连接中心（对标 `ConnectionCenter/`）**：
   - 0 连接欢迎页（动态 `TableRayArtwork` + 中英文标语 + 新建连接 + 导入无密码清单）与紧凑启动器双态切换，左下角设置齿轮物理位置守恒；
   - 新建/编辑连接模态弹窗：基础连接信息、环境标签三元配置、`SafetyProfile` 三档、四档 TLS 卡片（含自定义 CA `.pem` 选择与远程明文风险勾选）、OpenSSH 隧道配置卡、测试连接（展示能力矩阵）、无密码清单导入/导出；
   - 凭据通过 `SecretStore` 写入渠道隔离的 Apple Keychain（一期建议与 Swift 版采用独立 Service 名避免同机并发冲突，见 §10 决策 D1）。
3. **工作区骨架、顶栏、侧栏与快速打开（对标 `Workspace/` + `ObjectBrowser/`）**：
   - 顶栏上下文胶囊（`EnvironmentTag` 三元徽标 + 连接名 + 库/PG Schema 切换）、TLS/SSH 警示、渐进式停止/事务/任务中心/检查器开关；
   - 独立高对比状态横幅区（对象/库级 `VerificationItem` > 配置修订更新 > 断线重连 > 刷新留旧提示）；
   - 三段式可折叠侧栏（`对象` 懒加载虚拟树 + `查询` 收藏与最近文件 + `历史` 受 `SafetyProfile` 门控与内联展开，点击不自动执行）；
   - `UniqueTabRegistry`（同窗同 `ObjectIdentity` 唯一表标签，聚合 `数据 / 结构 / 索引` 与底栏 `[ DDL ]` 气泡）；
   - `⌘K` 全局快速打开（对象 + 命令，IME 组合态保护，后台刷新锁定键盘选中）与 `1440×900` / `1280×800` / `1024×700` 三断点响应式收折。
4. **宽表双维虚拟数据网格与受控行编辑（对标 `DataGrid/`）**：
   - 固定行号沟槽（仅在沟槽渲染 `+ / • / − / !`，数据值零污染）、可调列宽表头与多列排序、200 列+ 横纵双维虚拟化、`TypedValueFormatter` 哨兵精准渲染；
   - 原位单元格编辑 + 长值/JSON/二进制 `CellEditSheet`（支持未加载超长值按需拉取）、插入行与复制行、基于原始 `TypedValue` 的精确复制与 `TablePasteAnalyzer` 粘贴预览；
   - 零抖动底栏草稿动作槽（`撤销 / 放弃 / SQL 预览 / 提交修改`）+ 底部非模态 `TableChangePreviewDrawer`（双向定位 + 单项撤销）；
   - `EditReviewSheet`（`Protected` 输库名核对 + 库级待核实知情确认）、`ConflictResolutionSheet`（三值对比 + 已删行提示，默认聚焦「返回修改」）、右侧 `RowInspectorView`（`Space` 开关、`Esc` 退出焦点精准回原格）。
5. **表结构与索引设计器（对标 `SchemaDesigner/`）**：
   - 统一电子表格规范的 7 列结构主网格（`# / 列名 / 数据类型组合框 / 非空 Checkbox / 默认值 / 附加属性 / 注释`，支持两段式聚焦优先 + 右侧 `↕` 热区一步展开，无末尾操作列）；
   - 右侧列属性检查器（字符集/排序规则二级联动、继承表默认）；
   - 索引网格 + 列顺序选择器 Popover；
   - `TablePropertiesEditSheet`（表名、注释、引擎、默认字符集/排序规则、`CONVERT TO`、行格式、`AUTO_INCREMENT` + 实时 DDL 预览与原位分层执行）；
   - `CreateTableSheet`（新建简单表）；
   - 只读 `[ DDL ]` 气泡与原位分层风险 `DDL 预览` Popover（低风险+`Standard` 一键直执；中/高风险或 `Protected` 在 Popover 内核对确认后原位直执并重采刷新，无跨标签分流）。
6. **SQL 编辑器、补全与 `ScriptRun`（对标 `SqlEditor/`）**：
   - 基于 `gpui-base::EditorState` + 后台双引擎词法高亮（MySQL 8.4 / PG 17，$>512\text{ KiB}$ 视口降级、$>4\text{ MiB}$ 纯文本降级）；
   - 本地元数据基础补全浮窗（关键字 + 缓存 Schema/表/列 + 简单别名，严格受 `is_composing()` 门控）；
   - 选区/当前语句执行（`⌘↵`）、多结果集切换、结果截断标注、`ScriptRun` 三段报告视图（已执行/失败位置/未执行 + 一键跳失败行）、活动事务与 PG `InTransactionAborted` 一键回滚条、`⌘S` 仅本地保存。
7. **导入导出、任务中心与待核实门控（对标 `TransferTasks/`）**：
   - `ExportSheetView`（CSV/JSON、范围与样本预览、原生保存面板）、`ImportWizardSheet`（客户端全文件预检、列映射与 `NULL` 哨兵、`InsertOnly`/`InsertIgnore`、500 行分批执行与失败剩余行导出）、`TaskCenterView`（任务与持久化回执、运行中取消）、`VerificationProbeSheet`（只读探测比对与记录原因人工消警）。
8. **设置与最小化菜单栏（对标 `Settings/` + `MenuBar/`）**：
   - 设置窗口（三档外观预览卡、菜单栏策略、打开工作区自动隐藏连接中心、网格行高与字号）；
   - macOS 菜单栏 `TrayBackend`（基于 `tray-icon` + `muda` 或轻量 Cocoa 桥接，使用 `icon/TableRayUI.xcassets` 同源 18 pt 模板图、`Attention > Busy > Idle` 三态、严格零泄露文案）。

---

## 7. 三期分阶段实施路线图（详细里程碑与准出标准）

### 第一期（Phase 1）：macOS 单端 1:1 完整复刻（`P1-0` ～ `P1-6`）

> **目标**：不动 `engine/`、不动 `apps/macos/`，在 macOS（Apple Silicon）上交付一套与 Swift 版 1:1 对齐的 GPUI 客户端，同时把跨平台接缝固化到位。

#### 7.1 一期硬前置尖刺（`P1-0`，未通过不进入大规模业务开发）

| 尖刺 | 验证目标 | 实测通过门槛（Go / No-Go） | 预计工时 |
|---|---|---|---:|
| **SG1 · 独立 Workspace 与 Tokio 桥接** | 建立 `apps/gpui` Workspace，零 FFI 直连 `CoreEngineFacade`，验证 Tokio↔GPUI 桥接、`deny.toml` 与 `check-gpui.sh` | macOS 冷启动出窗口、异步查询 MySQL/PG 零 panic；`engine/` 零改动；`deny.toml` 零 GPL/OpenSSL | 10–14 h |
| **SG2 · macOS 中文 IME 与焦点守恒** | 使用 macOS 系统简体拼音实测单行输入、网格单元格编辑、SQL 编辑器与 `⌘K` 搜索框 | 组合态回车绝不误触发打开/执行；单元格编辑态空格输入空格；`Esc` 逐层退出焦点精准回原格 | 8–12 h |
| **SG3 · 宽表双维虚拟网格 Metal 基准** | 渲染合成 $10\text{ 万行} \times 20\text{ 列}$ 与 $200\text{ 列} + 8\text{ MiB}$ 长值 | 首屏可交互 $P95 \le 150\text{ ms}$；60Hz 连续滚动 30s $P95$ 帧耗时 $\le 16.6\text{ ms}$；无 $>100\text{ ms}$ 停顿 | 16–22 h |
| **SG4 · 托盘/Keychain/四外观实时切换** | 验证 macOS 18 pt 模板图菜单栏（`tray-icon`/`muda`）与 GPUI 主循环共存、Apple Keychain 隔离读写、跟随系统/浅/深/提高对比度实时切换 | 托盘点击恢复窗口不卡死；外观切换零重启无残留色；冷启动无深色白闪 | 10–14 h |

#### 7.2 一期业务交付阶段（`P1-1` ～ `P1-6`）

| 阶段 | 核心交付 | 准出验收门槛 | 参考工时 |
|---|---|---|---:|
| **P1-0 · 一期尖刺** | 完成 `SG1–SG4` + 落盘 `ADR-0012`（GPUI 独立 Workspace、跨平台接缝红线与组件混合策略） | 4 项尖刺全绿留证 | 44–62 h |
| **P1-1 · 主题、平台抽象与连接中心** | `tableray-gpui-theme`（4 外观×4 高程 + SVG 图标库）、`tableray-gpui-platform`（trait + `macos.rs`）、单例设置窗、最小化菜单栏、连接中心全链路（含 TLS/SSH/Keychain/导入导出） | 4 外观实时切换无违例；双库直连与 OpenSSH 隧道实测通过 | 50–68 h |
| **P1-2 · 工作区、对象树与只读查表** | 多工作窗口、顶栏/横幅、三段式侧栏、`UniqueTabRegistry`、`⌘K` 快速打开、定制双维虚拟 `DataGridView`（分页/排序/筛选/精确复制/行检查器） | 通过 `DESIGN.md §8.2 R1 · 查表` 对照评审（与 Swift 版并排截图验收） | 55–75 h |
| **P1-3 · 受控行编辑、冲突与待核实** | `TableEditDraft` 纯 Rust 状态机 + 全部单测、行内/长值编辑、插入/复制行、TSV 粘贴分析、零抖动底栏草稿槽、非模态 SQL 预览抽屉、`EditReviewSheet`、三值冲突弹窗、对象/库级 `VerificationItem` 探测与消警 | 通过 `R2 · 编辑` 验收；双库并发修改/已删行/断线待核实 0 误写 | 50–70 h |
| **P1-4 · 表结构、索引、表属性与新建表** | 7 列结构网格（两段式聚焦+`↕` 展开+数据类型组合框）、列属性检查器、索引网格与列选择器、`TablePropertiesEditSheet`、`CreateTableSheet`、只读 `[ DDL ]` 气泡与原位分层风险 `DDL 预览` Popover | 通过 `R3 · 结构` 验收；MySQL 8.4 / PG 17 原位 DDL 与漂移阻断全绿 | 50–70 h |
| **P1-5 · SQL 编辑器、ScriptRun 与导入导出** | SQL 绳索编辑器 + 后台双引擎高亮 + 元数据补全 + 多结果集 + `ScriptRun` 三段报告 + 事务/中止横幅；CSV/JSON 导出、CSV 全文件预检导入向导、任务中心、整窗与应用退出关闭保护 | `T01–T04`、`T06`、多语句脚本与整窗关闭保护全绿 | 45–65 h |
| **P1-6 · 一期 macOS 收口、回归与打包** | 与 `apps/macos` 双端对照视觉/交互全量巡检、VoiceOver AccessKit 抽检、冷启动/内存/30s 滚动性能归档、macOS `.app`/`.dmg` 打包与 CI 接入 | 冷启动 $\le 1.5\text{ s}$、空闲内存 $\le 180\text{ MiB}$、四项安全红线均为 0 | 20–30 h |
| **一期小计** | **macOS GPUI 1:1 完整版（对齐 M0–M4）** | — | **314～440 h**（核心 MVP 约 **210～290 h**） |

---

### 第二期（Phase 2）：Linux 端扩展（`P2-0` ～ `P2-3`，参考工时 `65～95 h`）

> **前提**：一期 macOS GPUI 已稳定运行，全部 12 大业务视图已零 `#[cfg(target_os)]` 解耦。`engine/` 沿用现有 POSIX 实现（OpenSSH 隧道与 `0700`/`0600` 权限在 Linux 天然兼容）。

| 阶段 | 核心交付内容 | 关键技术要点与准出门槛 | 参考工时 |
|---|---|---|---:|
| **P2-0 · Linux 平台尖刺** | 在 Ubuntu 24.04（Wayland + X11）实测 GPUI 渲染、Fcitx5/IBus 中文输入法、Wayland 弹窗定位（规避 `gpui#263` `primary_display()` / `display_id` 边界） | 确认 Wayland 优先 + X11 回退均正常启动；Fcitx5/IBus 拼音组合态无误触发、无尾字截断 | 16–24 h |
| **P2-1 · `platform/linux.rs` 平台层补齐** | ① `SecretStore` 接入 `keyring`（Secret Service D-Bus：`gnome-keyring`/`kwallet`），无守护进程时优雅降级「仅本次会话内存暂存 + 明确横幅提示」（严禁明文落盘）；<br>② `ChannelPaths` 遵循 XDG 规范（`${XDG_DATA_HOME:-~/.local/share}/tableray[-debug/-beta]`）；<br>③ `SystemAppearanceMonitor` 监听 `xdg-desktop-portal` 的 `color-scheme` 与 `contrast`；<br>④ `TrayBackend` 接入 StatusNotifierItem / `libayatana-appindicator3`（无托盘宿主时静默降级不崩溃） | 所有平台 trait 在 GNOME / KDE 下通过验证；无 keyring / 无托盘环境不崩溃、不降级安全红线 | 22–32 h |
| **P2-2 · 客户端标题栏菜单与键位适配** | 激活 `WorkspaceChromeFrame` 的客户端集成标题栏（窗口控制按钮 + 紧凑主菜单条）与 `Ctrl` 键位渲染；验证内嵌 `JetBrains Mono` + `Noto Sans CJK SC` 排版与四外观对比度 | 界面零 `⌘` 残留；`1440×900` / `1280×800` / `1024×700` 三断点布局无错位 | 15–22 h |
| **P2-3 · Linux 回归、AT-SPI 与打包分发** | Ubuntu 24.04 + Docker 双库全量回归（含 OpenSSH 隧道 50 次开关压测）；AT-SPI 无障碍抽检；CI 产出 `.AppImage` + `.deb` 安装包 | 全链路 `T01–T04`、`T06` 通过；干净桌面环境双击运行正常 | 12–17 h |

---

### 第三期（Phase 3）：Windows 端扩展（`P3-0` ～ `P3-4`，参考工时 `95～135 h`）

> **目标**：补齐 `engine/` 在 Windows 上的最后两块跨平台拼图（SSH 隧道与文件安全），并完成 Win32/DirectX 11 平台层适配与分发。

| 阶段 | 核心交付内容 | 关键技术要点与准出门槛 | 参考工时 |
|---|---|---|---:|
| **P3-0 · Windows 引擎与 IME 硬尖刺** | ① 验证 Windows 11 上 Win32 **Job Object**（`KILL_ON_JOB_CLOSE`）回收 `ssh.exe` 与 **Named Pipe + 内置 askpass** 零落盘投递口令；<br>② 实测 Windows 11 微软拼音 `WM_IME`（重点验证焦点切换时残留组合态 `gpui#218` 规避方案与 125%/150%/200% DPI 缩放下候选框位置）；<br>③ 落盘 `ADR-0013`（Windows SSH 隧道与 DACL 文件安全规范） | 50 次 SSH 隧道开关 `0` 孤儿 `ssh.exe`、`0` 磁盘明文残留；微软拼音无误触提交与残留预编辑串 | 24–34 h |
| **P3-1 · `engine/` Windows 跨平台加固** | ① `tableray-transport` 拆分 `ssh_unix.rs` + 新增 `ssh_windows.rs`（支持 `%SystemRoot%\System32\OpenSSH\ssh.exe`、Job Object、Named Pipe `SSH_ASKPASS`、`StrictHostKeyChecking=yes`）；<br>② `tableray-runtime` 新增 `platform_fs.rs`：Windows 当前用户 SID 独占 DACL 替代 `0700`/`0600`、`MoveFileExW(MOVEFILE_REPLACE_EXISTING \| MOVEFILE_WRITE_THROUGH)` 替代 POSIX `rename` 原子覆盖，文件被占用时返回明确 `EngineError` | `windows-latest` CI 上 `engine` 全量 `cargo test --workspace` 全绿；`apps/macos` 与 Linux 零回归 | 24–34 h |
| **P3-2 · `platform/windows.rs` 平台层补齐** | ① `SecretStore` 接入 Windows Credential Manager（含 2,560 B 凭据长度校验）；<br>② `ChannelPaths` 映射 `%LOCALAPPDATA%\TableRay[-Debug/-Beta]`；<br>③ `SystemAppearanceMonitor` 监听系统深浅色与 `SPI_GETHIGHCONTRAST` + `DwmSetWindowAttribute(DWMWA_USE_IMMERSIVE_DARK_MODE)` 无白闪标题栏；<br>④ Win32 系统托盘图标（随任务栏明暗切换）与最小化事件监听 | 高对比度主题与 4 外观实时联动；托盘恢复窗口与零泄露菜单通过验收 | 22–32 h |
| **P3-3 · Win32 窗口铬层与 DPI 适配** | 复用二期客户端集成标题栏（适配 Windows 右上角 `— □ ×` 原生习惯、Snap Layout 拖拽与 Per-Monitor V2 DPI 清单）；校验 `Segoe UI` + `Cascadia Mono` 中文混排基线 | 多显示器不同缩放比（如 100% + 150%）跨屏拖动无模糊、无布局错位 | 12–18 h |
| **P3-4 · Windows 回归、UIA 无障碍与打包** | Windows 11 双库端到端回归（含故障注入与大表 60fps 滚动）；NVDA / Inspect UI Automation 无障碍抽检；CI 产出 `.msi`（WiX）或 `.exe`（NSIS）+ 便携 `.zip`（预留 Authenticode 签名） | 冷启动、内存、滚动、SSH、导入导出全部达标 | 13–17 h |

---

## 8. 质量保障与分期 CI/CD 矩阵

### 8.1 四层测试策略
1. **纯状态层单测（`tableray-gpui-state`，一期即建）**：1:1 覆盖现有 18 套 Swift 单元测试的核心规则（`CommandRegistry`、`TableEditDraft`、`PasteAnalyzer`、`TypedValueFormatter`、`SqlTokenizer`、`SqlCompletionEngine`、`MenuBarVisibilityModel`、`WindowCloseGuardSummary`、`SchemaDraft`），保证跨语言状态机行为零偏差。
2. **GPUI Headless UI 测试（`gpui::TestAppContext`，一期即建）**：自动化校验焦点守恒、`Space` 检查器回原格、`Esc` 逐层退出、IME 组合态屏蔽快捷键、三断点折叠与关闭保护拦截。
3. **双库集成与故障注入（`tableray-acceptance`）**：沿用 `./scripts/test-dbs.sh`（Docker `mysql:8.4.4` / `postgres:17.2`），二期增跑 Linux 端到端，三期增跑 Windows 引擎与 SSH 测试。
4. **双端对照视觉评审（一期核心抓手）**：在 macOS 本机使用同一份合成数据集、同三档窗口尺寸（`1440×900` / `1280×800` / `1024×700`）与同四外观，将 `apps/macos` 与 `apps/gpui` 并排截图验收（`R1`–`R3`）。

### 8.2 CI 分期演进

| 期别 | 新增 CI Job | 产出物 |
|---|---|---|
| **一期（macOS）** | `macos-15`：`scripts/check-gpui.sh`（`cargo fmt` / `clippy -D warnings` / `cargo-deny` / `state` 单测 / headless UI 测试）+ 保留原 `scripts/check.sh` | macOS `arm64` `.app` + `.dmg` |
| **二期（Linux）** | `ubuntu-24.04`：安装 Wayland/X11/Vulkan/AppIndicator dev 包，执行 `check-gpui.sh` 与 Linux 打包 | Linux `.AppImage` + `.deb` |
| **三期（Windows）** | `windows-latest`：执行 `engine` 全量测试（含 `ssh_windows` / `platform_fs`）+ `apps/gpui` 构建与打包 | Windows `.msi` / `.exe` + `.zip` |

---

## 9. 双前端长期治理与防漂移机制

1. **文档权威守恒**：任何产品语义、状态机、快捷键或视觉规则调整，必须先改 `blueprint.md` / `DESIGN.md`，再同步下发 `apps/macos` 与 `apps/gpui` 任务卡。
2. **中期状态机单源化评估（M5 前）**：一期结束、准备进入 `M5`（跨环境结构比较与候选改名裁决）时，可评估将纯无 I/O 的比较视图模型、草稿规划与格式化逻辑下沉至 `engine/` 新增轻量共享 crate（如 `tableray-ui-core`），使未来新功能由 Rust 单源实现（GPUI 直调、Swift 经 UniFFI 消费），避免后续功能双倍编码。
3. **发布渠道与本机数据隔离**：一期 macOS GPUI 使用独立渠道标识（如 `app.tableray.TableRayGPUI[.debug/.beta]`、独立 `Application Support/TableRay-GPUI*` 目录与独立 Keychain Service），允许开发者与试用者在同一台 Mac 上同时打开 Swift 版与 GPUI 版做 1:1 对比测试而互不干扰。

---

## 10. 立项前待拍板清单（聚焦一期启动）

| 编号 | 决策项 | 推荐定案 |
|---|---|---|
| **D1** | **一期 macOS 数据目录 & Keychain 是否与现有 `apps/macos` 隔离** | **推荐独立隔离**（`TableRay-GPUI*` + 独立 Keychain Service），支持通过无密码 JSON 清单一键导入既有连接，确保同机并排运行对比测试零冲突 |
| **D2** | **一期 UI 组件策略** | **推荐混合策略**：常规表单/文本输入/SQL 编辑器内核/AccessKit 封装 `gpui-base` + `gpui-kit`；核心宽表数据网格、结构/索引网格与对象树基于 GPUI 虚拟原语深度定制 |
| **D3** | **一期交付节奏：全量 M0–M4 一次交付，还是分「MVP + 全量」两段** | **推荐两段递进**：先经 `P1-0 → P1-3 + P1-5(SQL)`（约 210–290 h）交付可用的 macOS GPUI 日常主力版（连接中心+查表+编辑+SQL），实机验证手感达标后再补齐 `P1-4`（结构设计器）与导入向导收口全量 1:1，随后启动二期 Linux |
| **D4** | **上游文档与 ADR 同步时机** | 在 `P1-0` 四项尖刺全部实测通过、确认 Go 之后，再按 `AGENTS.md` 权威顺序修订 `blueprint.md`、`DESIGN.md`、`dev-landing.md` 并正式落盘 `ADR-0012`（一期）与后续 `ADR-0013`（三期），未过尖刺前零污染现有权威基准 |
