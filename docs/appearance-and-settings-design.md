# TableRay 外观主题（跟随系统 / 浅色 / 深色）与设置体系设计方案

> 原生 macOS 外观切换架构（`NSApp.appearance` + 提高对比度正交兼容）· 连接中心左下角齿轮入口与全应用 `⌘,` 闭环 · 既有浅色界面切换深色后的全量颜色/高程/对比度协调方案

| 元信息 | 内容 |
|---|---|
| **文档路径** | `docs/appearance-and-settings-design.md` |
| **编制日期** | `2026-12-30`（同步 `175d27a`：`ModalSheetDesignSystem`、`SqlCompletionPopover`、`ScriptRunReportView`、断开与窗口生命周期及文件拆分） |
| **适用阶段** | `M4 收口 / M5 前体验完善（macOS 桌面壳层专项）` |
| **上游权威** | [blueprint.md](../blueprint.md)（V1.2） · [DESIGN.md](../DESIGN.md)（V1.2，已同步固化明暗视觉与设置规范） · [GLOSSARY.md](../GLOSSARY.md) · [dev-landing.md](../dev-landing.md) |
| **关联文档** | [connection-center-redesign.md](connection-center-redesign.md) · [workspace-ui-redesign.md](workspace-ui-redesign.md) · [ADR-0004](adr/0004-thin-xcodeproj-with-local-swiftpm-app-package.md) · [ADR-0005](adr/0005-app-icon-toolchain-selection.md) |
| **文档状态** | `V1.2 · T-01～T-06 与首轮深色实机截图精修（去左侧对象栏毛玻璃断层、收拢底栏色块与沉稳绿提交按钮、拉大标签/分段 L1-L2 阶差、导出无损说明改信息蓝、草稿行哨兵提亮及连接中心微调）均已落地，./scripts/check.sh 全量门禁通过；Dock 图标按 ADR-0005 维持系统托管` |

---

## 1. 背景与现状全量审计

当前 TableRay 主体功能（连接中心、多工作窗口、数据网格与行内编辑、SQL 编辑器与事务、单表结构/索引设计器与原位 DDL、导入导出与任务中心）均已成型，仓库 `icon/` 目录也已完备提供双外观主图标（`icon/TableRay.icon`）与双外观应用内品牌图形（`icon/TableRayUI.xcassets/TableRayArtwork.imageset`）。

但对 `apps/macos/Packages/TableRayApp/Sources/TableRayApp/` 逐文件审计后，发现**设置体系缺位**及**既有浅色界面直接切入深色模式时的 9 类视觉失调与技术隐患**：

| # | 问题类别 | 现状代码定位 | 深色模式下的具体表现 / 缺陷 |
|---|---|---|---|
| **1** | **缺少设置窗口与偏好存储** | `App/TableRayAppScenes.swift` 仅含 `connectionCenter` / `workspace` / `about` 三个 Scene；无 `Settings` Scene 与 `AppPreferencesStore` | 无法按 `⌘,` 打开设置；无法在应用内切换 `跟随系统 / 浅色 / 深色`；已有 `MenuBarVisibilityPreference`、`gridFontSize`、`sqlFontSize`、`rowHeight` 均无统一设置入口与持久化 |
| **2** | **菜单栏「设置…」入口断链** | `MenuBar/StatusBarController.swift` 的 `MenuBarVisibilityModel.menuItemTitles` 列出了 `"设置…"`，但 `buildSanitizedMenu()` 未实际添加该项 | 最小化菜单栏无法直达设置窗口 |
| **3** | **品牌明暗图标运行时不刷新** | `WelcomeView.swift:19`、`ConnectionCenterSidebarView.swift:65`、`TableRayAppScenes.swift:201` 均写作 `Image(nsImage: AppAssets.artworkImage())` | `TableRayArtwork.imageset` 虽已内置 Light/Dark 双图，但经 `NSImage` 包装传入 SwiftUI 后，运行时动态切换外观易沿用旧外观缓存位图，无法即时翻转为深色/浅色标 |
| **4** | **表面高程在深色模式下反转（“卡片凹陷”）** | `ConnectionLauncherRow.swift:206`、`WorkspaceTabBar.swift:162`、`WorkspaceSidebarView.swift:310`、`RowInspectorView.swift:183`、`WorkspaceSidebarHistoryRow.swift:180` 使用 `textBackground`；`ModalSheetDesignSystem.swift:262`（`AppFormGroupCard` 覆盖 6+ 模态弹窗）、`ScriptRunReportView.swift:71,200,270` 与 `SqlCompletionPopover.swift:245` 使用 `controlBackground` | 浅色下 `.textBackgroundColor` / `.controlBackgroundColor` 是纯白（最亮），呈现“亮卡浮于浅灰底”；**深色下二者反而是最暗的深灰（`#1E1E1E`），比 `windowBackground` / `tertiarySystemFill` 更暗**，导致连接卡片、激活标签页、检查器字段卡、全部模态弹窗分组卡、脚本报告卡片“凹陷”，且 `SqlCompletionPopover` 浮窗与下方 `#1E1E1E` 编辑器融为一体 |
| **5** | **浅色微阴影在深色下完全失效** | `WorkspaceTabBar.swift:163`（`black 0.05`）、`WorkspaceSidebarView.swift:303`（`black 0.05`）、`ConnectionCenterSidebarView.swift:150`（Tooltip `black 0.12`） | `5%` 黑色阴影在深灰背景上零视觉分离，激活态卡片与底轨边界模糊 |
| **6** | **AppKit `CALayer` 与自定义绘制响应遗漏** | `GridTableViewCellEditing.swift:33`（`topDividerLayer` 未纳入 `refreshHighlightAppearance()` 且在绘图外观外取 `.cgColor`）；`SqlLineNumberGutterView.swift` 与 `SqlTextKit2TextView.swift` 未覆写 `viewDidChangeEffectiveAppearance()` | 动态切换外观后，新增行绿色顶线残留旧外观色值，SQL 行号沟槽与 TextKit 2 渲染属性未立即重绘 |
| **7** | **深色下低透明度语义底色辨识度偏弱** | `GridTableViewCellEditing.swift`（新增行 `0.08` 绿、修改/删除 `0.14`）、`SemanticTokens.gridLineNSColor`（深色竖线 `white 0.06`）、`AppInlineCallout`（`0.10`）、`ConnectionChannelBadge`（`0.14`）、`ScriptRunReportView`（`0.08–0.12`）、`ConnectionLauncherRow` 断开按钮悬停（`0.10`）、`ImportWizardSheet+Review.swift:120` 预检预览表斑马纹（`subtleSurface 0.45`） | 浅色白底上 `8%–12%` 染色清晰轻盈；深色暗底上 `8%` 底纹、`6%` 竖线与 `2%` 预览表斑马纹近乎隐形，难以第一时间辨识草稿变更、错误横幅与列边界 |
| **8** | **SQL 语法高亮存在两套分叉色板** | `SemanticTokens.swift:157–164`（字符串 `.systemRed`、标识符 `.systemTeal`） vs `TableChangePreviewSupport.swift:59–67`（字符串 `.systemGreen`、标识符 `.labelColor`、错误 `.systemRed`），且 `TableChangePreviewDrawer` 传静态 `AttributedString` | 同一份 SQL 在编辑器、DDL 气泡和行变更预览抽屉呈现不同配色；且 `TableChangePreviewDrawer` 切换明暗后可能残留旧色 |
| **9** | **UI 激活态混用环境蓝 + 警示/选中按钮白字对比度不足** | `TableBottomFooterView.swift:137`、`TableChangePreviewDrawer.swift:145`、`SqlTabWorkspaceView+Results.swift:149`、`TableFooterButtonComponents.swift:166`、`ModalSheetDesignSystem.swift:150`、`ConnectedQuickOpenSheet.swift:138`、`SqlCompletionPopover.swift:253` 借用 `environmentDev`（及 `environmentTest`）；`TableFooterPrimaryActionButton`（`:205`）在橙底、`SqlCompletionPopover`（`:206`）在系统强调色底上固定用 `Color.white`；顶部安全横幅（`ConnectedWorkspaceView.swift`、`SqlTabWorkspaceView+Results.swift:51,61`）用扁平 `controlBackground` | ① UI 控件色与「开发/测试环境」业务语义耦合；② 深/浅色 `systemOrange` 上叠纯白 11 pt 细字对比度仅约 `2.1:1`（远低于 WCAG AA `4.5:1`），系统强调色为黄色时 `Color.white` 亦不可读；③ 深色下 `controlBackground` 安全横幅与下方 `#1E1E1E` 编辑器融为一体，弱化「事务中止 / 待核实」高危提醒 |

---

## 2. 【设置】入口体系与连接中心左下角设计

### 2.1 入口评估与四点统一收敛

用户建议将【设置】入口放在**连接中心页面左下角，加一个齿轮按钮**。结合 TableRay 的单连接中心 + 多工作窗口架构与 macOS 原生习惯，确立「**连接中心显式齿轮 + 系统标准快捷键/菜单全覆盖，不污染工作区工具栏**」的四入口统一体系，所有入口打开同一个单例 `Settings` 窗口：

| 入口位置 | 触发方式 | 面向场景 | 设计考量 |
|---|---|---|---|
| **1. 连接中心左下角（主视觉入口）** | 齿轮图标按钮 `gearshape`（Tooltip：`设置… (⌘,)`） | 首次启动与日常启动连接前调整外观、菜单栏或网格密度 | 符合直觉且零路径成本；日常态与 0 连接欢迎页保持物理位置一致 |
| **2. 应用主菜单（全局原生标准）** | `TableRay → 设置…` / 快捷键 **`⌘,`** | 任意窗口（连接中心、工作窗口、关于窗）随时呼出 | macOS 平台铁律，SwiftUI `Settings` Scene 原生接管 |
| **3. 最小化菜单栏入口** | 点击状态栏图标 → **`设置…`** | 仅保留后台最小化工作窗口时调整设置 | 补齐 `StatusBarController.buildSanitizedMenu()` 缺失项，严格满足零敏感信息约束（`DESIGN.md §7`） |
| **4. 工作窗口 `⌘K` 命令检索** | 输入「设置 / 外观 / 深色 / 浅色 / 跟随系统」 | 键盘流用户在工作窗口内零鼠标切外观或打开设置 | 不向工作区顶部工具栏硬塞齿轮图标，遵守 `DESIGN.md §4.1` 反图标墙原则 |

### 2.2 连接中心左下角精确布局（双态位置守恒）

#### 状态 A：日常态（$\ge 1$ 个连接配置，`ConnectionCenterSidebarView`）

当前左侧栏（宽 `204 pt`）底栏 `bottomIconBar`（高 `44 pt`）已有导入/导出两个纯图标按钮。采用**左置齿轮 + 柔和竖分隔 + 右侧导入/导出**（或将齿轮钉在最左下角），确保视觉焦点严格落在窗口左下角且不挤压导入/导出：

```text
+----------------------+-----------------------------------------------------------+
|  [T] TableRay        |  默认分组  2                                              |
|                      |  +-----------------------------------------------------+  |
|  视图                |  | ● local-mysql [开发]                 [✎] [连接 ↗]   |  |
|   全部连接        4  |  |   MySQL 8.4 · 127.0.0.1:3306 · TLS              r1  |  |
|   最近使用        2  |  +-----------------------------------------------------+  |
|                      |                                                           |
|  分组                |                                                           |
|   📁 默认分组     2  |                                                           |
|   📁 线上只读     1  |                                                           |
|                      |                                                           |
|----------------------|-----------------------------------------------------------|
| [⚙]  │  [↓] [↑]      |  local-mysql · 开发 · 常规 · 默认库 sales   [测试] [打开] |
+----------------------+-----------------------------------------------------------+
  ▲
  └─ 窗口左下角固定齿轮按钮（30×28 pt，gearshape）
     悬停向上弹出轻量胶囊提示「设置… (⌘,)」
```

**细节规格**：
- **按钮排列**：`[⚙ 设置 (gearshape)]` 位于最左侧（距左边界 `10 pt`），右侧隔 `6 pt` 放一条高 `14 pt`、`opacity(0.6)` 的垂直 `Divider()`，再接 `[↓ 导入无密码连接清单]` 与 `[↑ 导出无密码连接清单]`。
  - **为何将齿轮放在最左而非靠右？** ① 最左即严格意义上的「连接中心页面左下角」，与状态 B 欢迎页左下角物理坐标完全重合（**0 → 1 连接切换时齿轮位置零跳动**）；② 齿轮属于应用级全局设置，与右侧「连接清单 I/O」工具通过细分隔线清晰分组，避免误触。
- **交互反馈**：复用现有 `SidebarIconHoverButton`（`30 × 28 pt`、`cornerRadius: 6`、悬停轻量高亮底色 + 上方浮动 Tooltip 提示 `"设置… (⌘,)"`），`accessibilityLabel("设置")`。

#### 状态 B：初次启动态（0 个连接配置，`WelcomeView`）

当本地尚无任何连接时，连接中心渲染 `WelcomeView`（无侧栏）。为让新用户在创建第一个连接前就能切换深浅色，在 `WelcomeView` 上叠加一个与日常态同坐标的左下角浮动入口：

```text
+----------------------------------------------------------------------------------+
|                                                                                  |
|                                   [TableRay 标]                                  |
|                                     TableRay                                     |
|           一款由 Rust 驱动，兼具专业能力与优雅体验的 macOS 原生数据库管理工具。      |
|                                                                                  |
|                              [ + 新建连接配置 ]                                   |
|                              [ ↓ 导入无密码清单 ]                                 |
|                                                                                  |
|                   完全离线可用 · 凭据仅存于本机 Keychain，绝不上传云端               |
|                                                                                  |
| [⚙]                                                                              |
+----------------------------------------------------------------------------------+
```

- 位置：`WelcomeView` 最外层 `.overlay(alignment: .bottomLeading)`，内边距 `.padding(.leading, 10).padding(.bottom, 8)`（与日常态 `44 pt` 底栏垂直中心对齐），复用同一齿轮按钮组件与悬停提示。

---

## 3. 设置窗口信息架构与交互设计

采用 macOS 原生 `Settings` Scene（单例、标准工具栏分页 Tab、固定宽度 `520 pt`、自适应高度约 `360–420 pt`、`FormStyle(.grouped)`），克制地收口为 **2 个主分页**，避免过度碎片化，同时确保打开设置第一眼即可零点击切换外观：

### 3.1 分页 1：通用（`General`，图标 `gearshape`，默认首屏）

```text
+----------------------------------------------------------+
|  ● ● ●                      设置                          |
|                 [ ⚙ 通用 ]    [ ▦ 网格与编辑器 ]          |
+----------------------------------------------------------+
|  外观                                                    |
|  +----------------------------------------------------+  |
|  |  界面风格                                          |  |
|  |   +------------+   +------------+   +------------+ |  |
|  |   | ▓▓▓▓│░░░░░ |   | ░░░░░░░░░░ |   | ▓▓▓▓▓▓▓▓▓▓ | |  |
|  |   | ▓▓▓▓│░░░░░ |   | ░░░░░░░░░░ |   | ▓▓▓▓▓▓▓▓▓▓ | |  |
|  |   +------------+   +------------+   +------------+ |  |
|  |    [● 跟随系统]       ○ 浅色            ○ 深色      |  |
|  |                                                    |  |
|  |  ⓘ 切换后所有窗口即时生效；应用内图标同步适配明暗，   |  |
|  |    程序坞（Dock）图标始终遵循 macOS 系统外观。       |  |
|  +----------------------------------------------------+  |
|                                                          |
|  窗口与菜单栏                                             |
|  +----------------------------------------------------+  |
|  |  菜单栏状态图标      [ 仅有工作窗口最小化时显示 ▾ ]  |  |
|  |  ------------------------------------------------  |  |
|  |  打开工作窗口后自动隐藏连接中心            [ ○—— ]  |  |
|  +----------------------------------------------------+  |
+----------------------------------------------------------+
```

**核心交互细节**：
1. **三卡片可视化外观选择器（仿 macOS 系统设置外观控件）**：
   - **跟随系统（默认）**：左半浅色微缩窗 + 右半深色微缩窗对角/垂直双拼预览，选中时外圈 `2 pt` 系统 `accentColor` 描边。
   - **浅色**：浅色微缩窗预览（浅灰侧栏 + 白底网格线 + 蓝色主按钮点缀）。
   - **深色**：深色微缩窗预览（深灰侧栏 + 暗底网格线 + 高亮蓝点缀）。
   - 支持键盘方向键 / `Space` 切换，完整 `accessibilityLabel` 与 `.isSelected` 辅助特性；点击任意卡片**零重启、所有已打开窗口（连接中心 + 全部工作窗口 + 设置窗自身 + 关于窗）即时平滑切换**。
2. **明确 Dock 图标边界说明**：
   - 遵循 `ADR-0005`（`icon/TableRay.icon` 由系统托管，禁止运行时覆写 `NSApp.applicationIconImage`）：当选择「跟随系统」时，Dock 图标与应用界面完全一致；当手动固定为「浅色」或「深色」时，应用内所有窗口、菜单及 `TableRayArtwork` 即时切换，Dock/Finder 图标仍跟随 macOS 桌面外观（与 Xcode、Safari、备忘录等原生 macOS 应用一致）。在设置页以 1 行轻量说明文案坦诚告知，消除用户疑惑。
3. **菜单栏状态图标**：直接绑定 `MenuBarVisibilityPreference`（`whenMinimized` / `always` / `never`），修改后立即调用 `StatusBarController.shared.updatePreference(...)` 生效。
4. **连接中心自动隐藏（含关闭最后一个工作窗口联动）**：落实 `docs/connection-center-redesign.md §3.3` 预留偏好，默认 `false`（打开工作窗口后连接中心自然退居后方，便于随时并排开启多环境窗口）。当用户开启该开关后：
   - 打开工作窗口成功时仅对连接中心执行 `orderOut`（隐藏不销毁单例）；
   - 当通过 `⌘W`、`⌘⇧W`、卡片断开按钮或窗口红点关闭**最后一个**工作窗口且连接中心处于隐藏态时，由 `AppRuntime+WindowLifecycle.swift`（`handleWorkspaceWindowWillClose`）自动重新前置连接中心，避免出现“所有窗口均不可见但应用仍在运行”的迷失感。

### 3.2 分页 2：网格与编辑器（`Editor & Grid`，图标 `tablecells`）

承接 `DESIGN.md §3.2–3.3` 与 `docs/workspace-ui-redesign.md` 早已预留的排版偏好，把此前散落在单标签本地状态的默认值统一收敛到设置中心：

| 设置项 | 可选值与默认值 | 生效范围 |
|---|---|---|
| **数据网格行高密度** | `紧凑 (23 pt)` / `标准 (26 pt，默认)` / `舒适 (28 pt)` | 实时作用于所有数据/结构/索引及 SQL 查询结果 `NSTableView` 的 `rowHeight` |
| **数据网格字号** | `11 pt` / `12 pt（默认）` / `13 pt` / `14 pt` | 实时作用于所有数据/结构/索引及 SQL 查询结果单元格（`SF Mono`） |
| **SQL 编辑器默认字号** | `11 pt` / `12 pt` / `13 pt（默认）` / `14 pt` / `16 pt` | 新建及未单独覆盖字号的 SQL 标签页与只读 DDL 气泡 |
| **实时明暗预览条** | 2 行只读迷你 SQL 代码片段（含关键字、表名、字符串、数字、注释） | 随当前选中的明暗外观与字号实时刷新，直观检视深/浅色 SQL 可读性 |

### 3.3 偏好持久化边界

- **存储位置**：桌面壳层 `AppPreferencesStore` 使用 `UserDefaults.standard`，所有 Key 统一以 `channelEnv.bundleIdentifier` 作为命名空间前缀（例如 `\(channelEnv.bundleIdentifier).prefs.appearanceMode`），严格遵守三渠道（`Debug` / `Beta` / `Release`）硬隔离规范（`ADR-0004`）。
- **为何不存进 Rust 引擎 SQLite？** 外观模式、菜单栏可见性、网格行高与字号属于纯 macOS 桌面视图层偏好，不涉及任何数据库契约、无界面 CLI 验收或凭据数据；放在 `UserDefaults` 还允许在 `App` 启动的最早阶段（引擎初始化之前）同步读取并设置 `NSApp.appearance`，彻底杜绝深色模式启动时的白色闪屏。

---

## 4. 浅色 / 深色 / 提高对比度颜色与视觉协调方案

> 本章提炼出的通用视觉法则已同步固化至 [DESIGN.md §2.2 & §3.1](../DESIGN.md)；下表给出各模块落地的精确令牌映射与修复方案。

### 4.1 四层表面高程体系（彻底消除深色“卡片凹陷”）

遵循 Apple HIG Dark Mode 原则：**浅色模式下浮起元素靠「更白 + 柔和阴影」拉出层级；深色模式下浮起元素靠「更高一阶的灰阶亮度 + 精细描边」拉出层级**。

在 `DesignSystem/SemanticTokens.swift` 中统一抽象四层语义表面令牌（使用 `NSColor(name: nil) { appearance in ... }` 动态提供器，全部收口在 `DesignSystem/` 内，完全符合 `.swiftlint.yml` 的 `no_raw_color_literals` 守卫）：

| 表面层级 | 令牌名 | 浅色模式（Aqua） | 深色模式（Dark Aqua） | 提高对比度增强 | 适用界面元素 |
|---|---|---|---|---|---|
| **L0 · 内容底布** | `canvasSurface` | `.textBackgroundColor`（纯白） | `.textBackgroundColor`（深灰 `#1E1E1E` 级） | 系统自动加深对比 | 数据/结构/索引网格、SQL 编辑器、只读 DDL 画布、`AppCodePreviewBox` 内嵌代码槽、连接列表滚动区（列表底布维持 `windowBackground`） |
| **L1 · 结构铬层** | `chromeSurface` / `sidebarBackground` | `.windowBackgroundColor` / `.tertiarySystemFill`（柔和浅灰） | 深色略低于浮起卡的稳重底灰（`NSColor.windowBackgroundColor` 叠微暗层或 `.underPageBackgroundColor` 调校） | 加实 `1 pt` 分隔线 | 连接中心左侧栏、工作区侧栏、标签底轨、表格底栏、工具条、`AppModalSheetScaffold` 顶/底粘性栏 |
| **L2 · 浮起卡片 / 激活态** | `elevatedCardSurface` | `.textBackgroundColor`（纯白）+ `borderSubtle`（`black 0.08`）+ 轻阴影 `black 0.05` | **高于底布半阶的抬升灰**（`NSColor(white: 1.0, alpha: 0.075)` 叠于暗底，视觉接近 macOS 原生分组卡片 `#2D2D2F`）+ `borderSubtle`（`white 0.12`），**零阴影** | 描边提至 `black 0.24` / `white 0.28` | `ConnectionLauncherRow` 卡片、`AppFormGroupCard`（覆盖全部 6+ 模态弹窗）、`ScriptRunReportView` 报告卡、`WorkspaceTabCard` 激活标签、`SidebarSegmentButton` 激活项、`RowInspectorView` 字段卡、`HistoryCardRowView` 历史卡、`SavedQueryRowView` 选中项 |
| **L3 · 浮动弹层** | `floatingOverlaySurface` | `.controlBackgroundColor` + `borderDefault`（`black 0.12`）+ 阴影 `black 0.14` | 抬升弹层灰（`NSColor.windowBackgroundColor` 偏亮阶）+ `borderDefault`（`white 0.18`）+ 深阴影 `black 0.42` | 描边提至 `0.35` | `SqlCompletionPanelController`（SQL 补全 `NSPanel` 浮窗）、`ConnectionCenterSidebarView` 悬停 Tooltip、其他自定义非系统浮窗（原生 `.popover` 与 `NSMenu` 继续由系统材质自动渲染） |

**逐模块修正效果对照**：
- **统一模态弹窗体系（`ModalSheetDesignSystem` + `AppCodePreviewBox`）**：
  - 将 `AppFormGroupCard` 底色由 `controlBackground` 统一替换为 `elevatedCardSurface` + `borderSubtle`，**一次修复连接配置、新建表、CSV 导入向导、流式导出、任务中心、核验弹窗全部 6+ 个弹窗的深色卡片凹陷**；
  - 嵌在 `AppFormGroupCard` 内的 `AppCodePreviewBox` 保持 L0 `textBackground`（深暗内嵌槽），与外层 L2 抬升卡片形成自然层次；
  - `AppModalSheetScaffold` 默认 `iconColor` 由 `environmentDev` 改为 `interactiveAccent`。
- **SQL 自动补全浮窗（`SqlCompletionPopover.swift`）**：
  - `SqlCompletionListView` 外框底色由 `controlBackground` 改为 L3 `floatingOverlaySurface` + `borderDefault`，使其在深色下清晰浮于 `#1E1E1E` 编辑器之上；
  - 选中行文字由硬编码 `Color.white` 改为 `onAccentForeground`，分类徽标改用统一语义色板与分级透明度。
- **连接中心卡片（`ConnectionLauncherRow`）**：
  - 常态底色由 `SemanticTokens.textBackground` 改为 `SemanticTokens.elevatedCardSurface`；
  - 悬停态为 `elevatedCardHoverSurface`（Light：微灰；Dark：`white 0.11` 抬升）；
  - 选中态为 `Color.accentColor.opacity(light: 0.09, dark: 0.18)` + `Color.accentColor.opacity(light: 0.62, dark: 0.78)` 描边；
  - 卡片右侧「断开并关闭工作窗口（`xmark.circle`）」与「编辑（`pencil`）」小图标按钮常态底色统一改为 `controlSurface`（Light：纯白；Dark：`white 0.08` + `white 0.14` 描边），断开按钮悬停危险底色按外观分级（Light `0.10` / Dark `0.18`）。
- **工作区标签栏（`WorkspaceTabBar`）与侧栏三段器（`WorkspaceSidebarView`）**：
  - 激活标签卡与激活分段按钮底色由 `textBackground` 改为 `elevatedCardSurface`，描边改用 `borderSubtle`，阴影改为 `elevatedShadowColor`（Light：`black 0.06`；Dark：`.clear`），深色下激活态一眼“浮起来”。
- **右侧整行检查器（`RowInspectorView`）、历史卡片（`WorkspaceSidebarHistoryRow`）与脚本三段报告（`ScriptRunReportView`）**：
  - 字段卡、历史卡以及脚本三段报告的摘要/已执行/未执行卡片底色全部由 `textBackground` / `controlBackground` 改为 `elevatedCardSurface`，与底层画布呈现清晰明暗台阶。

### 4.2 语义着色透明度曲线与高危横幅协调

浅色白底上低透明度（`0.08–0.12`）柔和清晰，但在深色暗底上会被暗背景吞没。所有语义染色统一改用 `SemanticTokens` 提供的外观感知动态色，不再在业务视图里手写固定 `.opacity(0.08)`：

| 场景 | 令牌组 | 浅色（Aqua） | 深色（Dark Aqua） | 浅/深高对比度 |
|---|---|---|---|---|
| **环境胶囊背景 / 描边** | `environmentTintFill(tone)` / `environmentTintBorder(tone)` | 背景 `0.13` / 描边 `0.32` | 背景 `0.20` / 描边 `0.45` | 背景 `0.24` / 描边 `0.68` |
| **状态胶囊（已打开 / 校验通过 / 失败 / `ConnectionChannelBadge`）** | `semanticChipFill(accent)` | `0.11–0.14` | `0.19–0.21` | `0.26–0.28` |
| **高危/警示横幅与提示条**（事务中止、待核实项、断线、配置修订变更、`StateBannerView`、`AppInlineCallout`、`ScriptRunReportView` 失败/中止区） | `bannerDangerSurface` / `bannerWarningSurface` / `bannerInfoSurface` | 语义色 `0.10` + `0.25–0.28` 语义描边/分隔线 | 语义色 `0.18` + `0.38–0.42` 语义描边/分隔线 | 语义色 `0.24` + `0.60` 语义描边/分隔线 |
| **中性徽标底色**（`ReadOnlyGuard`、演示数据、工具栏内嵌 `safetyChip`） | `neutralChipSurface` | `black 0.06`（或 `white 0.85` 嵌于胶囊内） | `white 0.11` | `black 0.12` / `white 0.22` |
| **轻量动作胶囊**（表底栏 `+ / - / 放弃 / SQL 预览`、连接卡片断开按钮悬停态） | `footerActionTintFill(accent)` | `0.11` | `0.18`（加 `0.28` 细描边） | `0.25`（加 `0.50` 细描边） |
| **SwiftUI 预览表交替行斑马纹**（`ImportWizardSheet+Review` 解析预览表） | `previewTableAltRowSurface` | `black 0.03` | `white 0.04` | `black 0.06` / `white 0.08` |

### 4.3 UI 交互强调色解耦与主按钮前景对比度红线

1. **解耦 `interactiveAccent` 与 `environmentDev`**：
   - 在 `SemanticTokens` 中新增 `interactiveAccent = Color.accentColor`（及等值 AppKit `NSColor.controlAccentColor`），用于所有**非环境语义的 UI 激活态**：
     - 表底栏 `数据 / 结构 / 索引` 选中胶囊（`TableBottomFooterView.swift`）
     - 预览抽屉 `SQL 预览 / 变更明细` 选中胶囊（`TableChangePreviewDrawer.swift`）
     - SQL 多结果集 `结果 1 / 2` 选中胶囊（`SqlTabWorkspaceView+Results.swift`）
     - 底栏 `SQL 预览` / `DDL` 激活按钮（`TableFooterButtonComponents.swift`、`TableBottomFooterView.swift`）
     - 弹窗标题默认图标（`ModalSheetDesignSystem.swift`）、`⌘K` 列表项图标（`ConnectedQuickOpenSheet.swift`）、侧栏过滤激活图标、检查器开关激活图标
     - SQL 补全浮窗分类徽标（`SqlCompletionPopover.swift`）归口到与 SQL 语法色板一致的语义令牌，停止借用 `environmentDev` / `environmentTest`
   - `environmentDev` 严格回归「开发环境标签」专属语义。
2. **修复实心主按钮的文字对比度缺陷（WCAG AA $\ge 4.5:1$）**：
   - 排查所有 `foregroundStyle(Color.white)` 位置：
     - **`Protected` / 中高风险橙色主按钮（`🛡 审查并提交`、`受保护运行`）**：macOS 深色 `systemOrange` 亮度极高，白字对比度仅 `~2.1:1`。统一改为：
       - **方案**：在 `SemanticTokens` 中定义 `solidWarningButtonBackground`（Light：较深琥珀橙 `NSColor.systemOrange` 混合深色或原生可辨识深橙；Dark：深沉琥珀底或**高对比黑字 `#000000` 叠 `systemOrange`**），或让 `TableFooterPrimaryActionButton` 的警示态采用「高饱和 `systemOrange` 描边（`1 pt`）+ `0.22` 橙底 + `warningAccent` / `primaryText` 文字」或实心深琥珀底配纯白字，经实测对比度必须 $\ge 4.5:1$。推荐对实心警示主按钮提供配对令牌 `(solidWarningBackground, solidWarningForeground)`：浅色用深琥珀橙底 + 白字，深色用 `systemOrange` 底 + 深黑字（`contrast > 8:1`，与 Apple Watch / macOS 深色警示胶囊原生策略一致）！
     - **`ConnectionLauncherRow` 的「连接 / 切换」按钮**与 **`interactiveAccent` 激活胶囊**：当用户将 macOS 系统强调色设为「黄色 / 石墨色」时，`Color.white` 也会对比度不足。对系统 `accentColor` 填充按钮优先使用原生 `.buttonStyle(.borderedProminent)`，自定义紧凑胶囊则使用 `SemanticTokens.onAccentForeground`（按系统强调色亮度动态计算或配合 `controlAccentColor` 使用 `.selectedMenuItemTextColor` / 高对比白）。

### 4.4 AppKit 电子表格（数据 / 结构 / 索引统一网格）深色协调

| 网格元素 | 现状 | 深色/高对比度优化方案 |
|---|---|---|
| **列竖线 (`gridLineNSColor`)** | Light `black 0.06` / Dark `white 0.06` / HC `0.16` | 保持 Light `black 0.07`；**Dark 提至 `white 0.10`**（清晰划分宽表列界而不刺眼）；HC Light `black 0.22` / HC Dark `white 0.24` |
| **斑马纹 (`usesAlternatingRowBackgroundColors`)** | 原生系统双色 | 保留原生系统斑马纹（macOS 深色下自动使用 `#1E1E1E` / `#262626` 柔和交替），严禁自定义硬编码双色 |
| **选区行 / 聚焦格 (`gridSelectedRowActiveNSColor` 等)** | 已使用动态 `NSColor(name: nil)`（Dark 行 `0.16` / 格 `0.24`） | 保留现有优秀机制；补充 `TableRayGridTableView` 与 `TableRayGridRowView` 覆写 `viewDidChangeEffectiveAppearance()` 触发 `needsDisplay = true` |
| **草稿单元格底色与边条（`GridTableViewCellEditing.swift`）** | 硬编码固定 alpha（新增 `0.08`、已编新增 `0.16`、修改 `0.14`、删除 `0.14`、缺失 `0.18`、冲突 `0.22`） | 全部抽离至 `SemanticTokens` 动态 `NSColor` 令牌，建立明暗双曲线：<br>- 新增 `.added`：Light `0.08` → **Dark `0.14`** → HC `0.22`<br>- 已编新增 `.addedEdited`：Light `0.16` → **Dark `0.22`** → HC `0.30`<br>- 修改 `.modified`：Light `0.14` → **Dark `0.20`** → HC `0.28`（左accent边条 Light `0.72` / Dark `0.88`）<br>- 删除 `.deleted`：Light `0.14` → **Dark `0.20`** → HC `0.28`<br>- 必填缺失 `.requiredMissing`：Light `0.18` → **Dark `0.24`** → HC `0.32`<br>- 冲突 `.conflict`：Light `0.22` → **Dark `0.28`** → HC `0.36`（左accent边条 `0.90`） |
| **新增行顶部分隔线 (`topDividerLayer`)** | 未随外观更新 | 新增 `isTopInsertSeparatorVisible` 状态属性，移入 `refreshHighlightAppearance()` 的 `effectiveAppearance.performAsCurrentDrawingAppearance` 块内，使用 `SemanticTokens.gridInsertDividerNSColor`（Light `systemGreen 0.42` / Dark `systemGreen 0.58`） |

### 4.5 SQL 编辑器、行号沟槽与只读预览全链路统一

1. **统一单一 SQL 语法色板（消除双色板分叉）**：
   - 将 `TableChangePreviewSupport.swift` 的私有配色表完全删除，与 `SqlTextKit2TextView`、`ReadOnlySqlCodeView` 共同引用 `SemanticTokens.sqlSyntaxNSColor(for:)`。
   - **深色模式下的色相区分优化**：
     - `keyword`：`.systemBlue`（深色下加 `semibold` 字重或高明度蓝，与普通标识符拉开层次）
     - `string`：`.systemRed`（或浅色深红 / 深色暖珊瑚红，避免与 `dollarString` 撞色）
     - `dollarString`（PG `$$...$$`）：`.systemOrange`（与 `string` 的红、`number` 的紫清晰区隔；原 `.systemPink` 在深色下与 `.systemRed` 过于接近）
     - `identifier`（引号标识符）：`.systemTeal`
     - `number`：`.systemPurple`
     - `comment`：`.secondaryLabelColor`
     - `unterminated`（语法未闭合错误）：`.systemRed` + 淡红底纹（与 `dollarString` 区分，真正符合错误语义）
2. **行号沟槽（`SqlLineNumberGutterView`）**：
   - 覆写 `viewDidChangeEffectiveAppearance()` 调用 `needsDisplay = true`；
   - `sqlGutterBackgroundNSColor` 改用动态提供器：Light `black 0.03` 叠于 `textBackgroundColor`；Dark `white 0.035` 叠于 `textBackgroundColor`（使深色下沟槽与代码区保持柔和而稳定的边界），右分隔线用 `SemanticTokens.gridLineNSColor`。
3. **TextKit 2 与 SwiftUI 预览动态刷新**：
   - `SqlTextKit2TextView` 覆写 `viewDidChangeEffectiveAppearance()`：刷新 `typingAttributes`、`backgroundColor`、`insertionPointColor` 并调用 `needsDisplay = true`（必要时触发重新应用缓存的最后一次 `SqlHighlightResult`），确保正在编辑的长 SQL 与只读 DDL 气泡在切暗/切亮瞬间 0 延迟重着色；
   - `TableChangePreviewDrawer` 在视图层读取 `@Environment(\.colorScheme) private var colorScheme` 并将其作为渲染依赖（或使用 `SwiftUI.Color(nsColor:)` 属性构建 `AttributedString`），确保底部 SQL 预览抽屉即时跟随切换。

---

## 5. macOS 核心技术架构与实现方案

### 5.1 架构数据流

```mermaid
flowchart LR
    UI["设置窗 / 连接中心齿轮 / ⌘, / 菜单栏 / ⌘K"] --> PREFS["AppPreferencesStore<br/>(@MainActor @Observable · UserDefaults 渠道隔离)"]
    PREFS -->|"appearanceMode"| AC["AppearanceController<br/>(管理 NSApp.appearance)"]
    WS["NSWorkspace<br/>accessibilityDisplayOptionsDidChangeNotification"] --> AC
    AC -->|"nil / aqua / darkAqua / highContrast*"| NSAPP["NSApplication.shared.appearance"]
    NSAPP -->|"全应用广播"| WIN["所有 NSWindow / NSMenu / NSAlert / SwiftUI Scenes"]
    WIN -->|"effectiveAppearance 变更"| APPKIT["NSTableView / SqlTextKit2TextView / Gutter / OutlineView"]
    WIN -->|"colorScheme 变更"| SWIFTUI["SemanticTokens 动态色 + TableRayArtworkView"]
    PREFS -->|"menuBarVisibility"| SB["StatusBarController.shared"]
    PREFS -->|"gridFontSize / rowDensity / sqlFontSize"| WORKSPACE["各打开的工作窗口实时响应"]
```

### 5.2 关键组件设计

#### 1. `AppAppearanceMode` 与 `AppPreferencesStore`（新建 `App/AppPreferencesStore.swift`）

```swift
public enum AppAppearanceMode: String, Sendable, CaseIterable, Identifiable {
    case system
    case light
    case dark

    public var id: String { rawValue }
}

public enum GridRowDensity: String, Sendable, CaseIterable, Identifiable {
    case compact   // 23 pt
    case standard  // 26 pt (default)
    case comfortable // 28 pt

    public var id: String { rawValue }
    public var rowHeight: CGFloat { ... }
}
```

- `AppPreferencesStore` 由 `AppRuntime.shared` 持有（`@MainActor @Observable`），初始化时按 `channelEnv.bundleIdentifier` 命名空间读取 `UserDefaults`，变更时同步写回并驱动副作用：
  - `appearanceMode` → `AppearanceController.shared.apply(mode:)`
  - `menuBarVisibility` → `StatusBarController.shared.updatePreference(_:)`
  - `hideConnectionCenterOnWorkspaceOpen` → 在 `AppRuntime.openOrFocusWorkspace` 成功后按开关执行 `orderOut`（仅隐藏不销毁单例），并在 `AppRuntime+WindowLifecycle.swift`（`handleWorkspaceWindowWillClose`）检测到最后一个工作窗口关闭且连接中心被自动隐藏时自动恢复前置
  - `gridRowDensity` / `gridFontSize` / `sqlDefaultFontSize` → 供 `ConnectedWorkspaceView`、`GridTableViewRepresentable`（含 `SqlTabWorkspaceView+Results.swift` 的 SQL 结果网格）、`StructureGridRepresentable`、`IndexGridRepresentable`、`SqlTabWorkspaceView`、`SqlEditorViewRepresentable` 观察消费。

#### 2. `AppearanceController`（新建 `App/AppearanceController.swift`）

**核心工程细节——提高对比度正交兼容（防 macOS 经典坑）**：
若直接赋值 `NSApp.appearance = NSAppearance(named: .darkAqua)`，当用户开启了 macOS「辅助功能 → 显示 → 提高对比度」时，显式指定的 `.darkAqua` 会意外压制高对比度变体！

因此 `AppearanceController` 必须做正交解析，并监听 `NSWorkspace.accessibilityDisplayOptionsDidChangeNotification`：

```swift
public static func resolvedNSAppearanceName(
    for mode: AppAppearanceMode,
    increaseContrast: Bool
) -> NSAppearance.Name? {
    switch mode {
    case .system:
        return nil // 交由系统自动追踪浅色 / 深色 / 定时切换 / 提高对比度
    case .light:
        return increaseContrast ? .accessibilityHighContrastAqua : .aqua
    case .dark:
        return increaseContrast ? .accessibilityHighContrastDarkAqua : .darkAqua
    }
}
```

- **零白闪启动时机**：在 `TableRayShellApp.init()`（`apps/macos/TableRayShell/TableRayEntry.swift`）以及 `TableRayBootstrap.didFinishLaunching()` 中第一时间调用 `AppRuntime.shared.applyInitialAppearance()`，确保首个 `NSWindow` 创建前 `NSApp.appearance` 已就位。

#### 3. 品牌双外观图标组件（更新 `DesignSystem/AppAssets.swift`）

在 `AppAssets.swift` 中新增 SwiftUI 视图 `TableRayArtworkView`：
- 内部读取 `@Environment(\.colorScheme) private var colorScheme`；
- 在主 App 运行时优先使用 `Image("TableRayArtwork", bundle: .main)`（SwiftUI 原生 Asset Catalog 渲染器会随 `colorScheme` 变化自动切换 `TableRay-Light` / `TableRay-Dark`）；
- 若在 SwiftPM 单元测试或缺少主 Bundle 资源环境下自动回退到 SF Symbol `tablecells.fill`（遵循 `ADR-0004`）。
- 替换全部 3 处旧用法：`WelcomeView.swift`、`ConnectionCenterSidebarView.swift`、`AboutWindowView`（`TableRayAppScenes.swift`）。

#### 4. `Settings` Scene 与全局唤起桥接（更新 `App/TableRayAppScenes.swift`）

- 在 `TableRayAppScenes.makeMainScenes()` 中追加原生 `Settings { SettingsView(preferences: AppRuntime.shared.preferences) }`；
- 在 `AppRuntime` 新增 `openSettingsWindow()` 方法（同时支持从 SwiftUI `@Environment(\.openSettings)` 与 AppKit `StatusBarController` 菜单调用；AppKit 侧可通过 `NSApp.activate(ignoringOtherApps: true)` + `openSettingsHandler?()` 并在未注册时安全回退 `NSApp.sendAction(Selector(("showSettingsWindow:")), to: nil, from: nil)`）；
- 补齐 `StatusBarController.swift`：`buildSanitizedMenu()` 增加 `"设置…"`（快捷键 `","`）并回调 `onOpenSettings`，同时确认 `isTrackableWorkspaceWindow` 已过滤 `"settings"`（现有代码第 144 行已预先过滤！）。

---

## 6. 工程实施任务拆解（按文件与步骤）

所有改动完全收口在 `apps/macos/` 壳层与 `TableRayApp` SwiftPM 包，**零 Rust 引擎改动、零 UniFFI 协议改动、零新增外部依赖**：

| 卡号 | 主题 | 涉及文件 | 交付标准 |
|---|---|---|---|
| **T-01** | 偏好存储与外观控制器 | 新增 `App/AppPreferencesStore.swift`、`App/AppearanceController.swift`；更新 `App/AppRuntime.swift`、`App/AppRuntime+WindowLifecycle.swift`、`TableRayShell/TableRayEntry.swift` | 渠道隔离 `UserDefaults` 持久化；正交解析提高对比度；冷启动无白闪；关闭最后一个工作窗口自动恢复被隐藏的连接中心；补齐纯逻辑单测 |
| **T-02** | 设置窗口与四入口打通 | 新增 `Settings/SettingsView.swift`、`Settings/AppearancePreviewCard.swift`；更新 `App/TableRayAppScenes.swift`、`ConnectionCenter/ConnectionCenterSidebarView.swift`、`ConnectionCenter/ConnectionCenterView.swift`、`ConnectionCenter/WelcomeView.swift`、`MenuBar/StatusBarController.swift`、`Workspace/ConnectedQuickOpenSheet.swift` | `Settings` Scene（`⌘,`）、连接中心日常态与欢迎页左下角同坐标齿轮按钮、最小化菜单栏「设置…」、`⌘K` 命令全部拉起唯一设置窗口；外观与菜单栏偏好即时生效 |
| **T-03** | 明暗设计令牌与高程重构 | 更新 `DesignSystem/SemanticTokens.swift`、`DesignSystem/AppAssets.swift`、`DesignSystem/ModalSheetDesignSystem.swift` | 落地四层高程表面令牌、明暗语义底色曲线、`interactiveAccent` 解耦、`solidWarning` 高对比配对、统一单源 SQL 语法色板、`TableRayArtworkView` 动态切换；同步升级 `AppFormGroupCard` / `AppModalSheetScaffold` / `AppInlineCallout` / `ConnectionChannelBadge` |
| **T-04** | SwiftUI 业务视图深色协调 | 更新 `ConnectionLauncherRow.swift`（含断开按钮）、`WorkspaceTabBar.swift`、`WorkspaceSidebarView.swift`、`WorkspaceToolbarView.swift`、`RowInspectorView.swift`、`WorkspaceSidebarHistoryRow.swift`、`WorkspaceSidebarQueriesRows.swift`、`TableBottomFooterView.swift`、`TableFooterButtonComponents.swift`、`TableChangePreviewDrawer.swift`、`TableChangePreviewSupport.swift`、`ConnectedWorkspaceView.swift`、`ConnectedQuickOpenSheet.swift`、`SqlTabWorkspaceView.swift`、`SqlTabWorkspaceView+Results.swift`、`ScriptRunReportView.swift`、`ImportWizardSheet+Review.swift`、`StateBannerView.swift` | 消除全部卡片与弹窗凹陷、修复橙底/强调色白字对比度、替换 `environmentDev` 误用、升级顶部安全横幅与脚本报告卡片表面、修复 CSV 预检预览表斑马纹、统一 `TableChangePreviewSupport` 语法配色与动态刷新 |
| **T-05** | AppKit 控件与浮动面板外观刷新 | 更新 `DataGrid/GridTableViewViews.swift`、`DataGrid/GridTableViewCellEditing.swift`、`DataGrid/GridTableViewRepresentable.swift`、`SchemaDesigner/StructureGridRepresentable.swift`、`SchemaDesigner/IndexGridRepresentable.swift`、`SqlEditor/SqlEditorTextView.swift`、`SqlEditor/SqlEditorViewRepresentable.swift`、`SqlEditor/SqlLineNumberGutterView.swift`、`SqlEditor/ReadOnlySqlCodeView.swift`、`SqlEditor/SqlCompletionPopover.swift` | 补齐 `viewDidChangeEffectiveAppearance()` 响应与 `topDividerLayer` 动态刷新；`SqlCompletionPopover` 浮窗切 L3 高程表面与 `onAccentForeground`；全部数据/结构/索引/SQL 结果网格 `rowHeight` 与字号实时联动 `AppPreferencesStore` |
| **T-06** | 自动化单测与四象限实机验收 | 新增 `Tests/TableRayAppTests/AppearanceAndSettingsTests.swift`；更新 `Localizable.xcstrings`；执行 `./scripts/check.sh` 与实机截图走查 | 全量单测 + SwiftLint（零 `no_raw_color_literals` / `no_direct_dock_icon_override` / `no_sensitive_menubar_interpolation` 违规）通过；完成第 7 节四象限视觉核验 |

---

## 7. 验证与验收矩阵

### 7.1 自动化测试（`swift test` + `./scripts/check.sh`）

1. **`AppearanceController` 映射矩阵单测**：覆盖 `(system / light / dark) × (increaseContrast: false / true)` 全部 6 种组合返回值。
2. **`AppPreferencesStore` 渠道隔离与持久化单测**：验证 `Debug` / `Beta` / `Release` 三个 `ChannelEnvironment` 的 `UserDefaults` Key 互不污染；修改 `appearanceMode`、`menuBarVisibility`、`gridRowDensity`、`gridFontSize`、`sqlDefaultFontSize` 重建实例后正确恢复。
3. **`StatusBarController` 菜单零泄露单测**：确认新增「设置…」项后菜单项完整且无任何主机/库/表/SQL 泄露。
4. **SQL 语法色板一致性单测**：验证 `SqlTextKit2TextView` 与 `RowChangeSqlPreviewFormatter` 对全部 `SqlHighlightKind` 解析出完全一致的 `SemanticTokens` 语义色。
5. **SwiftLint 架构守卫**：`./scripts/check.sh` 全绿，确认业务目录零硬编码色值、零直接覆写 Dock 图标。

### 7.2 实机视觉与交互验收矩阵（`DESIGN.md §8.1`）

在**相同合成数据集、相同窗口尺寸（`1440 × 900` 与 `1024 × 700 pt`）**下，逐一检验以下四象限组合：
- **象限 1**：系统浅色 + 应用「跟随系统 / 浅色」
- **象限 2**：系统深色 + 应用「跟随系统 / 深色」
- **象限 3**：系统浅色 + 应用强制「深色」（以及反向：系统深色 + 应用强制「浅色」）
- **象限 4**：开启 macOS「提高对比度」+ 应用「浅色 / 深色」

| 必检页面 / 状态 | 验收通过标准 |
|---|---|
| **连接中心（0 连接欢迎页 & 日常态）** | 左下角齿轮按钮在 0 → 1 连接切换时位置守恒；`TableRayArtwork` 随明暗即时翻转；卡片在深色下明显浮起不凹陷；选中态、连通性绿/红点、TLS 警示清晰 |
| **设置窗口** | 通过左下角齿轮、`⌘,`、菜单栏「设置…」、`⌘K` 四种入口均打开同一单例窗；三张外观卡片实时切换无闪烁；冷启动直入上次选定的深色模式无白闪 |
| **工作区顶栏、侧栏与标签栏** | 环境胶囊在深/浅色均一眼分辨「符号 + 文字 + 色」；激活标签卡与侧栏激活分段明显抬升；对象树、收藏查询、历史卡片层级清晰 |
| **数据网格（浏览 + 增删改冲突草稿）** | 列竖线清晰不刺眼；新增行绿色顶线与草稿增/改/删/冲突底色在深色下辨识度明确；动态切外观后所有可见单元格与聚焦边框立即重绘无残留 |
| **表格底栏、SQL 预览抽屉与 DDL 气泡** | `Protected` 橙色主按钮文字清晰满足 WCAG AA 对比度；`数据/结构/索引` 激活胶囊独立于环境蓝；预览抽屉、DDL 气泡与 SQL 编辑器语法配色完全统一且即时重绘 |
| **SQL 编辑器、补全浮窗与脚本三段报告** | 行号沟槽与代码区边界清晰；`SqlCompletionPopover` 浮窗在深色下明显浮于编辑器之上且选中项可读；`ScriptRunReportView` 卡片与 `事务已中止` / `待核实项` / `连接已断开` 横幅显著区分于底布 |
| **统一模态弹窗（新建表 / CSV 导入 / 导出 / 任务中心 / 连接编辑）** | `AppFormGroupCard` 在深色下清晰抬升不凹陷；`AppCodePreviewBox` 内嵌槽对比自然；CSV 预检预览表斑马纹与 `AppInlineCallout` 提示清晰可辨 |
| **菜单栏与关闭/重启安全** | 最小化状态栏图标模板在明暗桌面壁纸下自动反色；开启“自动隐藏连接中心”后通过 `⌘⇧W`/断开按钮关闭最后一个工作窗口自动恢复连接中心；重启恢复工作窗口仍严格遵守不自动重连 |
