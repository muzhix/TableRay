# TableRay 工作窗口视觉与交互优化方案

> 对标 macOS 原生数据库工具最佳实践 · 合并式原生顶栏与三元上下文胶囊 · 清晰等宽/比例双轨字体排版 · 三段式聚焦侧栏 · 专业级数据网格与 SQL 编辑器精修

| 元信息 | 内容 |
|---|---|
| **文档路径** | `docs/workspace-ui-redesign.md` |
| **编制日期** | `2026-12-27` |
| **适用阶段** | `M2.5（M2 验收收口 → M3 编辑前工作区底座升级）` |
| **上游权威** | [blueprint.md](../blueprint.md) · [DESIGN.md](../DESIGN.md) · [GLOSSARY.md](../GLOSSARY.md) · [dev-landing.md](../dev-landing.md) |
| **关联 ADR** | [ADR-0004](adr/0004-thin-xcodeproj-with-local-swiftpm-app-package.md) · [ADR-0009](adr/0009-nstableview-wide-grid-performance.md) · [ADR-0010](adr/0010-textkit2-sql-editor-and-treesitter-highlighting.md) |
| **文档定位** | 内部设计评审与工程落地方案（注：遵循 `DESIGN.md §1`，竞品对标仅用于内部评审文档，产品对外文案与代码中严禁出现任何竞品名称） |

---

## 1. 背景与现状诊断

M2 已打通 MySQL 8.4 / PostgreSQL 17 双库真实引擎、连接治理、延迟加载对象树、稳定主键分页与 TextKit 2 SQL 编辑器，但从实机运行效果与高密度日常自用体验来看，当前 `ConnectedWorkspaceView` 仍停留在**功能原型骨架阶段**，与成熟 macOS 原生数据库客户端（以 TablePlus 为内部体验标杆）存在明显视觉与效率差距。

### 1.1 当前工作窗口的 9 个核心痛点

1. **顶部多层堆叠、空间浪费**：标准空标题栏（仅显示静态 `TableRay`）叠加一层 SwiftUI `headerToolbar`，再叠加一层标签栏，进入表或 SQL 后再叠加一层子工具条——纵向连续出现 **4 条控制栏**，压缩了核心数据与 SQL 编辑视野，也违背 `DESIGN.md §1`（工作窗口标题应呈现环境与上下文，不重复堆叠品牌名）。
2. **上下文锚点分散**：方言与服务端版本落在窗口最左下角，环境标签在左上角，TLS 警告漂浮在连接名旁，当前数据库只在 SQL 标签左上角小字出现；用户无法一眼扫清「**环境 · 护栏 · 传输安全 · 方言版本 · 连接 · 当前库/Schema · 当前对象**」。
3. **左侧栏层次过深且功能割裂**：侧栏以「数据库（按需展开）」为根节点列出全服务器所有库（包含 `information_schema` 等系统库），打开工作区后看不到当前库表清单；`历史` 仍以模态 Sheet 弹窗呈现，打断主浏览流程；侧栏缺乏原生 macOS `sourceList` 质感与分组视觉层次。
4. **标签栏缺乏焦点层次**：当前 `tabStrip` 仅为平铺文字 + 常驻 `×`，激活态与未激活态区分极弱，缺少文档类型图标（表 vs SQL）、脏态圆点、事务状态提示与新建 `+` 按钮。
5. **表浏览顶部筛选条常驻占高、网格细节简陋**：
   - 默认把单条件筛选、排序下拉框、精确复制按钮全部固定摊在网格顶部，即使只看数据也占用高度；
   - 网格缺少**左侧行号列（Row Number Gutter）**；
   - 所有列宽按固定 `130 pt` 硬编码，长文本/ID 列被严重截断、短列留白过多；
   - 未支持点击列头直接排序，也缺少单元格级焦点反馈与右键菜单；
   - 底部出现**双层脚部栏重叠**（`PaginatedTableTabView.paginationFooter` 叠在 `ConnectedWorkspaceView.bottomFooter` 之上）。
6. **右侧整行检查器未接入真实工作区**：`RowInspectorView` 已在 M1 演示态实现，但 `ConnectedWorkspaceView` 尚未渲染（按下 `Space` 仅切换了状态位无界面响应）。
7. **SQL 编辑器缺少专业代码感与视野管理**：
   - 缺少**左侧行号沟槽（Line Number Gutter）**与当前行淡高亮，也缺少光标行列/选区字数状态；
   - 未执行任何 SQL 时，结果区仍默认强占下半屏 50% 高度显示大片空白，浪费编辑面积。
8. **`⌘K` 全局快速打开未接入真实工作区**：`DESIGN.md §6.1` 定义的 `⌘K` 尚未在 `ConnectedWorkspaceView` 挂载，键盘高频切换对象仍需依赖鼠标展开树。
9. **字体层级单调、数据与标识符缺少等宽秩序感**：当前网格单元格使用 `monospacedDigitSystemFont(12.5 pt)`（比例无衬线体），导致 ULID/UUID、枚举值、路径字符串纵向无法对齐且视觉偏挤；左侧对象树的 `snake_case` 表名与顶栏技术上下文也混用普通比例体，缺乏专业数据库工具特有的「结构控件比例体 + 数据/标识符纤细等宽体」视觉反差。

---

## 2. 对标拆解：吸收什么、舍弃什么、坚持什么

基于内部对标分析（参考 TablePlus 表数据态与 SQL 查询态）及 `blueprint.md` / `DESIGN.md` 硬护栏，确立以下三张决策清单：

### 2.1 明确吸收的设计（Borrow & Adapt）

| 区域 | 参考设计的优秀实践 | TableRay 落地转化方式 |
|---|---|---|
| **顶栏结构** | 合并式原生 macOS Titlebar + 居中上下文状态胶囊 + 左右极简图标操作组 | 使用原生 Unified Toolbar，居中放置**三元上下文胶囊**，左右布置低噪声 SF Symbol 工具按钮（带 Tooltip 与快捷键提示） |
| **侧栏信息架构** | 顶部三段式切换（`Items / Queries / History`）+ 聚焦当前活跃库的对象列表 + 底部轻操作栏 | 顶部分段切换为 **`对象` / `查询` / `历史`**；`对象` 视图聚焦当前活跃库并按类型分组（`表` / `视图`），通过顶栏数据库选择器切库；采用 macOS 原生侧栏材质与着色图标 |
| **文档标签栏** | 凹槽底色 + 抬起高亮白卡片激活态 + 悬停显示关闭按钮 | 升级为 `WorkspaceTabBar`：柔和凹槽底轨、激活标签卡片抬起带细描边、文档类型图标、`×` 悬停/激活显现、右侧 `+` 快捷新建 SQL 标签 |
| **数据网格密度与交互** | 左侧行号列、内容感知智能列宽、点击列头排序、清晰表头与轻网格线 | 在 `GridTableViewRepresentable` 中增加固定行号列、首屏采样智能列宽、表头点击三态排序、柔和网格线与清晰选区、单元格右键菜单 |
| **筛选与底部栏整合** | 默认收起筛选条最大化数据视野，底部单层整合「视图切换 + 行数 + 筛选/列开关 + 翻页」 | 合并双重 Footer 为**唯一单层底栏**：左下 `数据 / 结构` 分段，中段显示分页/主键/时区摘要，右下提供 `筛选 (⌘F)` 开关、列显隐、翻页与刷新；按需展开多条件参数化筛选抽屉 |
| **SQL 编辑器体验** | 左侧行号沟槽、执行前满屏编辑、执行后分屏结果、动作与光标坐标收拢在编辑器底部栏 | 为 `SqlTextKit2TextView` 接入 TextKit 2 行号沟槽；未执行前结果区折叠；去掉 SQL 顶部冗余栏，将光标行列、保存、事务状态与运行按钮收拢至编辑器底条 |
| **字体与排版风格** | 「界面结构用克制的 SF Pro 比例体 + 数据单元格/表名标识符/顶栏技术路径/SQL 用纤细清爽的 SF Mono 等宽体」双轨排版，表头加粗比例体与等宽数据行形成清晰反差 | 在 `SemanticTokens` 建立完整双轨字体层级：网格数据、左侧对象名、顶栏路径胶囊、行号沟槽、SQL 编辑器与底部坐标统一切换为清爽等宽体系（`SF Mono` + 系统苹方自动中文回退），界面导航与表头采用克制字重的 `SF Pro` |

### 2.2 明确舍弃/不照搬的设计（Reject）

| 不照搬的设计 | 原因（依据 `blueprint.md` / `DESIGN.md`） |
|---|---|
| **仅靠背景色条表达环境**（纯绿/纯红背景无文字与符号） | 违反 `DESIGN.md §3.1` **三元表达原则**（色觉障碍或高对比度/深色模式下易误判），TableRay 必须在胶囊内同时呈现「符号 + 环境名文字 + 语义色」 |
| **顶部左侧常驻置灰图标墙**（在只读/无变更态下摆满提交、回滚、预览、导出等按钮） | 违反 `DESIGN.md §4.1 / §4.2` **渐进展示原则**；无本地草稿或活动事务时不展示无意义的提交/审查按钮，避免噪声与误触 |
| **将本页/抽样行数显示为总行数**（如未做 `COUNT(*)` 却暗示全表行数） | 违反 `DESIGN.md §5.2` **结果完整性诚实原则**；TableRay 严格区分「已达末页（如 `第 1–26 行 · 共 26 行`）」与「存在后续页（如 `第 1–100 行 · 仍有后续页`）」 |
| **启动全量加载所有库对象或把 PG Schema 扁平混合** | 违反 `blueprint.md` **按需延迟展开**与 **PostgreSQL 三层命名空间（`库 → Schema → 对象`）** 契约 |
| **将 `⌘S` 用于提交数据库变更** | 违反全局硬护栏：`⌘S` 永远只保存本地 SQL 文件或本地草稿，严禁向数据库发送写入 |

### 2.3 TableRay 强化保留的核心差异化能力

- **安全护栏与 TLS 透明化**：在顶栏上下文胶囊内，与环境标签并列明确呈现 `SafetyProfile`（`受保护` 盾牌 / `只读护栏` 锁）与 TLS 状态（`TLS` 正常校验 vs `明文`/`未校验证书` 醒目橙红警示）。
- **四态事务与待核实门控显性化**：`InTransaction` / `InTransactionAborted` / `TransactionLost` 与持久化 `VerificationItem` 横幅保持最高视觉优先级，标签页自身也通过状态点提示后台未提交事务。
- **零精度丢失（`TypedValue`）与大值按需加载**：`NULL` 浅灰斜体胶囊、空字符串显式标识、`DECIMAL`/大整数等宽不缩写、右键/`⌘C` 直接无损复制原值（超长 `Unloaded` 值自动拉取完整值）。

---

## 3. 目标工作窗口信息架构与线框图

### 3.1 总体窗口布局（单层合并顶栏 + 3 段侧栏 + 卡片标签 + 单层底栏）

```text
+------------------------------------------------------------------------------------------------------+
| ● ● ●  [◧] [⌂] [🗄 sales ▾] [>_]   ╭─ ◆ 测试 · MySQL 8.4 · TLS · dev-local · sales · orders ─╮   [⟳] [⌘K] [◨] |
+------------------------------------+-----------------------------------------------------------------+
|  [ 对象 ]   查询    历史           |  [▦ orders ×]  [>_ 查询 1 •]  [>_ 查询 2]                  [+] [▾] |
+------------------------------------+-----------------------------------------------------------------+
|  🔍 过滤当前库对象…         [≡]    |  (按需出现：待核实横幅 / 事务中止横幅 / 筛选抽屉)               |
|------------------------------------|-----------------------------------------------------------------|
|  ▾ 表 (18)                         |  (主内容区：表数据网格 或 SQL 编辑器+可折叠结果区)              |
|    ▦ customers                     |                                                                 |
|    ▦ orders               ◄ 选中   |                                           +-------------------+ |
|    ▦ order_items                   |                                           | (可选 · 默认收起) | |
|    ▦ payments                      |                                           |   整行检查器      | |
|  ▸ 视图 (3)                        |                                           |   Space 呼出      | |
|  ▸ 系统库（按需展开）              |                                           |   320 pt          | |
|                                    |                                           +-------------------+ |
|------------------------------------+-----------------------------------------------------------------+
|  [+] [⟳]                18 对象    |  [数据 | 结构]    第 1–26 行 · 主键 id · UTC    [筛选] [列] [<][>] |
+------------------------------------+-----------------------------------------------------------------+
```

> **纵向空间收益对比**：相比当前版本，合并空标题栏 + 去掉 SQL/表顶部常驻工具条 + 合并双重底部 Footer，主内容区纵向净增约 **92–110 pt**（多展示 3–4 行表数据或 5–6 行 SQL）。

### 3.2 视图 A：表数据浏览态（默认态 + 按需筛选抽屉态）

```text
+---------------------------------------------------------------------------------------------+
| [▦ orders ×]  [>_ 查询 1]                                                           [+] [▾] |
+---------------------------------------------------------------------------------------------+
| (默认隐藏；按 ⌘F 或点击底栏「筛选」时平滑展开 👇)                                           |
| [列: status ▾] [条件: = ▾] [参数化值: PAID       ] [＋条件]   [应用 ↵] [清空]           [×] |
+---------------------------------------------------------------------------------------------+
|  # | id ↑               | customer_id      | amount      | status | note         | created  |
|----+--------------------+------------------+-------------+--------+--------------+----------|
|  1 | ord_01J8A9K2M4P... | cus_01J7X2M...   |     1280.50 | PAID   | 首批订单     | 2026-... |
|  2 | ord_01J8A9K5Q8R... | cus_01J7X2M...   |       49.00 | PAID   | NULL         | 2026-... |
|  3 | ord_01J8A9K9T1W... | cus_01J7Z9P...   |    15999.00 | HOLD   | 加急发货备注 | 2026-... |
+---------------------------------------------------------------------------------------------+
| [数据 | 结构]  本页 1–26 行（已达末页） · 主键: id · UTC   [🔍 筛选 ⌘F] [⊞ 列] [◀] [▶] [⟳]  |
+---------------------------------------------------------------------------------------------+
```

### 3.3 视图 B：SQL 查询态（默认满屏编辑 + 执行后分屏结果）

```text
+---------------------------------------------------------------------------------------------+
| [▦ orders]  [>_ 查询 1 • 🟠 ×]                                                      [+] [▾] |
+---------------------------------------------------------------------------------------------+
| (仅在 PG 事务中止或断线时显示高对比告警条)                                                  |
|   1 │ SELECT id, customer_id, amount, status                                                |
|   2 │ FROM orders                                                                           |
|   3 │ WHERE status = 'PAID'                                                                 |
|   4 │ ORDER BY id DESC                                                                      |
|   5 │ LIMIT 50;                                                                             |
|   6 │ ▏                                                                                     |
|---------------------------------------------------------------------------------------------|
| 行 6, 列 1 · UTF-8    [🟠 活动事务: 提交 | 回滚]        [保存 ⌘S] [停止 ⌘.] [▶ 运行 ⌘Return] |
+=============================================================================================+
| (未运行前默认折叠；运行后自动展开，支持拖动分隔线与点击右侧 [⌄] 收起)                       |
| [结果 1 (50 行)] [结果 2 (影响 1 行)]                 耗时 14 ms · 50 行 · UTC         [⌄]  |
|---------------------------------------------------------------------------------------------|
|  # | id                 | customer_id      | amount      | status                           |
|  1 | ord_01J8A9K9T1W... | cus_01J7Z9P...   |    15999.00 | PAID                             |
+---------------------------------------------------------------------------------------------+
```

### 3.4 响应式窄窗降级策略（`1024 × 700 pt`）

遵循 `DESIGN.md §3.3`：
1. 窗口宽度 `< 1160 pt`：优先自动收起右侧整行检查器（仍可通过顶栏 `[◨]` 或 `Space` 临时呼出）。
2. 窗口宽度 `< 1080 pt`：自动折叠左侧栏（顶栏 `[◧]` 一键展开/浮层切换），顶栏上下文胶囊优先压缩「方言版本号」，**始终完整保留环境标签（符号+文字+色）、安全护栏符号、TLS 告警、连接名与当前库/对象、以及停止按钮**。
3. 严禁通过缩小全局字号硬塞控件。

---

## 4. 分模块详细设计方案

### 4.1 字体与排版体系（Typography System）

对照参考图最显著的“精致专业感”来源之一，在于**严格区分「界面 Chrome（结构导航与标题）」与「技术内容（数据值、数据库标识符、SQL 代码、技术路径、坐标统计）」的双轨字体排版**：

| 界面位置 | 推荐字体与字重 | 字号 / 行高 | 颜色与对齐 | 设计意图 |
|---|---|---|---|---|
| **顶栏三元上下文胶囊** | 环境文字：`SF Pro Semibold`；技术路径（方言/版本/TLS/连接/库/表）：**`SF Mono Medium`** | `11.5 pt` | 主文本 / 环境语义色，单行垂直居中 | 技术上下文冒号串联紧凑干练，与两侧线性图标平衡 |
| **侧栏分段 & 分组标题**（`对象/查询/历史`、`表/视图`） | `SF Pro Medium / Semibold` | 分段 `12 pt`；分组 `11.5 pt` | `labelColor` / `secondaryLabelColor` | 保持纯正 macOS 侧栏原生结构感 |
| **侧栏数据库对象名**（表名、视图名、Schema 名） | **`SF Mono Regular`**（中文自动回退苹方） | `11.5–12 pt` | `labelColor`（无权限对象 `tertiaryLabelColor`） | `snake_case` 下划线与前缀清晰可扫读，呈现工程工具质感 |
| **文档标签栏标题** | `SF Pro Regular`（激活态 `Medium`） | `12 pt` | 激活 `labelColor` / 非激活 `secondaryLabelColor` | 柔和克制，不与主内容区抢视觉权重 |
| **数据网格列头（Column Header）** | **`SF Pro Semibold`** | `12 pt` | `labelColor`，默认居中（或随列类型对齐） | 与下方等宽数据行形成「比例加粗标题 vs 等宽常规数据」清晰层级 |
| **数据网格单元格（Data Cells）** | **`SF Mono Regular`**（偏好可调字号与紧凑/舒适档） | `12 pt`（行高 `26 pt` 舒适 / `23 pt` 紧凑） | `labelColor`；数值右对齐，文本左对齐 | ULID/UUID、枚举、路径、数字、时间戳逐字符纵向精准对齐，信息密度高且不拥挤 |
| **数据网格行号列（Row Gutter）** | **`SF Mono Regular`**（或 `monospacedDigit`） | `11 pt` | `tertiaryLabelColor`，右对齐 | 存在感极轻却提供精准视觉锚点 |
| **哨兵值（`NULL` / `DEFAULT` / `已省略`）** | **`SF Mono Regular`**（轻量正体或微弱斜体，取消过重字重） | `11.5–12 pt` | `tertiaryLabelColor`（约 55% 弱对比灰） | 不破坏等宽行基线，一眼区分真值与 `NULL` 而不刺眼 |
| **SQL 编辑器正文** | **`SF Mono Regular`**（支持独立偏好字号 `11–20 pt`） | 默认 `13 pt`，行距倍增 `1.45×`（`lineHeightMultiple`） | 沿用 `SemanticTokens` 语义语法配色 | 留白呼吸感接近专业代码编辑器，长查询易读不贴行 |
| **SQL 行号沟槽 & 底部坐标条** | **`SF Mono Regular`** | `11 pt`（当前行号 `Medium`） | `tertiaryLabelColor`（当前行 `secondaryLabelColor`） | 精准锚定行号与 `行 X, 列 Y · 已选 N 字符` |
| **底部状态与分页摘要** | 标签文字 `SF Pro Regular` + 数字 **`monospacedDigit`**（或 `SF Mono`） | `11.5 pt` | `secondaryLabelColor` | 翻页与耗时刷新时数字宽度零抖动 |

- **中英文混排与等宽回退保障**：在 macOS 上使用 `NSFont.monospacedSystemFont(ofSize:weight:)`（底层映射 `SF Mono`）时，系统 CoreText 会自动将中文无缝回退到 `PingFang SC` 并保持一致基线高度；`GridTableViewRepresentable` 的单元格需显式设置 `NSParagraphStyle`（单行截断 `byTruncatingTail`）与垂直居中约束，杜绝中英文混排时字符基线上下跳动。
- **字号偏好与无障碍**：
  - 统一收口至 `SemanticTokens` 新增字体工厂（`gridHeaderNSFont`、`gridCellNSFont(size:)`、`gridRowNumberNSFont`、`gridSentinelNSFont(size:)`、`sidebarIdentifierNSFont`、`contextCapsuleMonoFont`、`sqlGutterNSFont(size:)`）；
  - 为**数据网格字号**（`11 / 12 / 13 / 14 pt`，默认 `12 pt`）与 **SQL 编辑器字号**（默认 `13 pt`）预留独立偏好入口，同时遵循 `DESIGN.md §3.3`——窄窗绝不靠缩小字号硬塞。
- **上游文档同步提示**：实施落地时同步微调 [DESIGN.md §3.2](../DESIGN.md)（补充「数据网格单元格与对象树标识符默认采用 `SF Mono` 等宽字体，表头与界面结构采用 `SF Pro`」），严格遵守 `AGENTS.md` 文档权威同步顺序。

### 4.2 合并式原生标题工具栏与「三元上下文胶囊」

- **窗口风格升级**：在 `TableRayAppScenes.swift` 为主 `WindowGroup` 配置 `.windowToolbarStyle(.unified(showsTitle: false))`（或 `.windowStyle(.titleBar)` 配合 `.toolbar`），消除顶部独立空标题栏，让红黄绿交通灯与工作区工具栏合为一层（高度约 `38 pt`）。
- **左侧轻量控制组**（`.navigation` / `.cancellationAction` 位置）：
  - `sidebar.left`：折叠/展开左侧栏（`⌘⌥S` 或 `⌘0`）；
  - `rectangle.stack` / `house`：返回连接中心（有未提交事务时走关闭保护确认或支持新开连接窗）；
  - **当前数据库快捷选择器**（`cylinder` + 当前库名 + `chevron.up.chevron.down`）：点击弹出当前连接已发现的数据库列表（延迟加载，系统库折叠在底部「系统库」子菜单），选择后立即切换侧栏焦点库与默认新建 SQL 上下文；
  - `terminal`：新建独立 SQL 标签（`⌘T`）。
- **居中「三元上下文胶囊」（`WorkspaceContextCapsule`）**：
  - 视觉形态：圆角胶囊（`cornerRadius: 8`，高度 `26 pt`），背景使用 `SemanticTokens.environmentColor(for: tone).opacity(0.14)` 叠加 `0.35` 透明度细描边，自动适配浅色、深色与提高对比度模式（零硬编码 RGB/Hex）。
  - 信息结构（从左到右，严格单行省略优先级）：
    1. **环境标识（三元）**：`Image(systemName: tag.symbolName)` + `tag.name`（加粗胶囊内高对比文字）；
    2. **护栏与 TLS 状态**：非 `Standard` 时展示护栏图标+文字（`受保护` 盾牌 / `只读护栏` 锁）；TLS 降级时展示橙/红告警胶囊（`明文` / `未校验`），安全校验时以低噪声 `lock.fill` + `TLS` 呈现；
    3. **方言与版本**：如 `MySQL 8.4.13` / `PG 17.2`（`monospacedDigit`，宽窗展示，极窄窗优先收起）；
    4. **连接与对象路径**：`连接名 : 当前库`（PG 含 `: schema`）`: 当前标签名`（SQL 标签显示 `SQL 查询` 或文件名，表标签显示表名）。
  - **点击交互**：点击胶囊可弹出只读连接详情 Popover（显示完整 `ObjectIdentity`、主机/端口、TLS 协议、能力矩阵验证状态、会话代次），方便随时核对目标环境。
- **右侧轻量控制组**（`.primaryAction` 位置）：
  - 动态按需项：存在运行中查询时出现红色 `stop.circle.fill` 停止按钮（`⌘.`）；存在未决 `VerificationItem` 时出现高亮感叹号徽标（点击跳转核验）；
  - `arrow.clockwise`：刷新当前活动标签（表重查 / 对象树刷新，`⌘R`）；
  - `magnifyingglass`：打开全局快速打开（`⌘K`）；
  - `sidebar.right`：开关右侧整行检查器（`Space`，仅在当前为表标签或含结果集的 SQL 标签时启用）。

### 4.3 三段式原生侧栏（`对象 / 查询 / 历史`）与当前库聚焦模型

- **侧栏容器视觉**：
  - 初始宽度 `232 pt`（符合 `DESIGN.md §3.3` `224 pt` 基准，范围 `200–340 pt` 可拖拽）；
  - 顶部内嵌原生 macOS 分段选择器（`Picker(..., style: .segmented)` 或紧凑胶囊 Tab）：
    1. **对象（`对象`）**：聚焦当前选中的活跃数据库；
    2. **查询（`查询`）**：三段式 SQL 资产与会话中心——持久化「收藏查询」（支持当前连接专属与同方言通用、置顶、绑定标签与 `⌘S` 本地更新）、「已打开」SQL 标签与「最近本地 `.sql` 文件」路径引用；详细交互与 SQLite `V002` 方案见 [sidebar-queries-history-design.md](sidebar-queries-history-design.md)；
    3. **历史（`历史`）**：内嵌当前连接的本地查询历史，支持引擎侧关键词防抖搜索、当前库/状态筛选、日期分组、单击内联展开预览与复用（插入/新标签打开/复制/转收藏）、单条删除与带确认清空；完整方案见 [sidebar-queries-history-design.md](sidebar-queries-history-design.md)。
- **「对象」分段聚焦模型（解决层层嵌套痛点）**：
  - 连接建立后：若 `profile.defaultDatabase` 存在则直接聚焦该库；否则聚焦第一个非系统用户库（若无则提示在顶栏选择库）。
  - 树结构（仍严格遵守延迟展开与三层命名空间）：
    - **MySQL 8.4**：直接展示当前库下的对象类型分组——`表 (N)`、`视图 (M)`（默认展开 `表`），不再在侧栏底部重复堆叠「其他数据库」节点；切换其他库统一通过顶栏左上角「数据库选择器」或侧栏底部切库入口完成。
    - **PostgreSQL 17**：展示当前库下的用户 `Schema` 分组（`public（默认）` 自动展开并按 `表 / 视图` 分组，其余非默认 Schema 保持延迟展开）；同样通过顶栏数据库选择器切换同实例下的其他库。
  - **搜索框精修**：使用带 `magnifyingglass` 与清空按钮的原生搜索样式（`NSSearchField` 或定制胶囊框），右侧附筛选菜单（如「仅显示表 / 显示系统库」）；输入过滤实时高亮匹配项且不卡顿。
  - **AppKit `NSOutlineView` 视觉精修**：
    - `selectionHighlightStyle = .sourceList`（获得 macOS 原生侧栏圆角选中态与半透明材质）；
    - 行高 `24 pt`，分组标题采用 `11 pt semibold secondaryLabelColor`，对象图标按语义着色（表：`systemBlue`、`tablecells`；视图：`systemTeal`、`eye`；无权限对象：`tertiaryLabelColor`、`lock.fill`）；
    - 单击选中高亮、**双击或回车打开唯一表标签**（也可在设置中支持单击预览，M2.5 默认保持双击打开防止误触触发大量查询）。
  - **侧栏底部状态与操作条**（高度 `28 pt`，与右侧主区底栏齐平对齐）：
    - 左：`+` 菜单按钮（新建 SQL 标签、切换数据库）、`arrow.clockwise` 刷新当前库对象树；
    - 右：当前库对象计数（如 `24 个对象`，`monospacedDigit`）。
- **「历史」分段内嵌体验**：
  - 顶部保留安全护栏提示（当 `safetyProfile != .standard` 时，显示「受保护/只读护栏档位下，查询历史默认不落盘」）；
  - 每条历史卡片展示：SQL 摘要（2 行等宽预览）、目标库名、状态点（绿/红/橙）、耗时与时间；
  - 点击卡片可**复制 SQL** 或 **在新 SQL 标签中打开**，不再遮挡工作区。

### 4.4 原生凹槽 + 抬起卡片式文档标签栏（`WorkspaceTabBar`）

- **视觉规格**：
  - 高度 `32 pt`，底轨采用轻量系统语义填充色（`NSColor.tertiarySystemFill`，避免 `underPageBackgroundColor` 在浅色模式过暗），底部 `1 pt` 细分隔线；
  - **激活标签**：使用 `SemanticTokens.windowBackground`（纯白/深灰主面色）抬起卡片样式，圆角 `6 pt`，极细 `separator` 描边，主文本加粗；与下方内容区自然连成一体；
  - **未激活标签**：透明底色，次级文本，悬停时浮现极淡背景高亮，标签之间显示 `12 pt` 高度淡垂直分割线（相邻激活标签时隐藏分割线）；
  - **标签内容组成**：
    - 左侧 `12 pt` 语义图标（表：`tablecells`，SQL：`terminal`）；
    - 中间标题：表标签在跨库/跨 Schema 存在同名时自动前缀消歧（`schema.table` 或 `db.table`），单行尾部截断，Tooltip 展示完整 `ObjectIdentity`；
    - 状态指示点：SQL 未保存修改显示实心小蓝/灰点；活动事务显示 `warningAccent` 橙点；事务已中止显示 `dangerAccent` 红点；
    - 右侧关闭按钮 `×`：未激活标签悬停时浮现，激活标签常显（有未保存/未提交状态时悬停才切换为 `×`，平时保持状态点）。
  - **标签宽度策略**：参照 Safari / TablePlus，标签采用 `minWidth: 110, maxWidth: 220` 弹性排布，超出窗口宽度时平滑横向滚动；右侧固定 `+`（新建 SQL 标签）与 `chevron.down`（所有已开标签快速跳转下拉菜单）。
  - 支持右键标签菜单：`关闭当前标签`、`关闭其他标签`、`复制对象完整名`（表标签）。

### 4.5 高密度数据网格精修与按需筛选系统

#### 4.5.1 默认隐藏筛选条 + 按需展开的多条件参数化筛选抽屉
- **默认收起**：打开表时顶部不再常驻「筛选列 / 条件 / 排序 / 精确复制」长条，标签栏下方直接是数据网格表头。
- **按需展开（`⌘F` 或点击底栏「筛选」按钮）**：
  - 在网格顶部平滑展开紧凑筛选抽屉（支持 **1 到 N 条参数化筛选条件 AND 组合**，每条为 `[列选择 ▾] [操作符 ▾] [参数化值输入] [−]`，末尾带 `[＋条件]`、`[应用 ↵]`、`[重置]`）；
  - 有激活筛选条件时，即使筛选抽屉收起，底栏「筛选」按钮也显示高亮激活胶囊及数量徽标（如 `筛选 (2)`），避免用户忘记当前数据已被过滤。

#### 4.5.2 数据网格精修（严格保持 `ADR-0009` 性能护栏）
在 `GridTableViewRepresentable.swift` 中增量升级，**严禁破坏**固定行高、`wantsLayer`、视图复用与可见列裁剪四项护栏：
1. **固定左侧行号列（Row Number Gutter）**：
   - 在数据列之前插入一列只读行号列（identifier: `__row_number__`，宽度随当前最大行号自适应 `36–54 pt`，不可排序、不可拖拽重排）；
   - 显示全局分页序号 `pageOffset + row + 1`（右对齐、`monospacedDigit`、`tertiaryLabelColor`），滚动与定位清晰直观。
2. **首屏采样智能列宽计算（Smart Initial Column Sizing）**：
   - 替换当前硬编码 `130 pt`：在 `syncColumns` 时，结合列头名长度、字段类型（`bigint`/`uuid`/`datetime`/`text`/`json`）及**前 30 行采样展示文本长度**，用 `NSFont` 估算初始宽度，并钳制在 `[76 pt, 320 pt]`（`json`/`text` 放宽至 `360 pt`）；
   - 用户手动拖拽过的列宽在同表刷新/翻页/切换 `数据/结构` 时**保持记忆不重置**（按 `column.name` 缓存于 `TableTabDocumentState`）。
3. **点击列头三态排序**：
   - 使用 `NSTableViewDelegate.tableView(_:didClick:)` 实现点击数据列头循环切换：`升序 (↑)` → `降序 (↓)` → `恢复默认主键序`；
   - 在激活排序列头通过 `tableView.setIndicatorImage` 显示原生 macOS 上/下排序指示箭头；
   - 彻底移除顶部占空间的「排序下拉框」。
4. **视觉精细度与单元格级反馈**：
   - 行高默认 `26 pt`（舒适档 `28 pt` / 紧凑档 `23 pt` 遵循 `DESIGN.md §3.3`）；
   - 单元格左右内边距统一 `8 pt`，垂直居中（替代当前贴边文字）；
   - 网格线采用极低不透明度系统分隔线（`gridColor = NSColor.separatorColor.withAlphaComponent(0.35)`），保留柔和斑马纹；
   - 记录当前选中的 `(row, col)` 并在对应单元格叠加微妙焦点边框（解决当前只能看出整行选中、看不出哪个单元格被选中的问题）；
   - 绑定 `⌘C` 直接无损复制当前聚焦单元格原值（通过 `LosslessClipboardFormatter` + 超长 `Unloaded` 值按需拉取），并在右键菜单提供：
     - `精确复制单元格原值 (⌘C)`
     - `复制整行为 JSON`
     - `在右侧检查器查看整行 (Space)`
     - `以此值筛选当前列`（快捷填入参数化筛选并查询）

#### 4.5.3 合并单层底部状态栏 & `数据 / 结构` 子视图分段
彻底移除 `ConnectedWorkspaceView.bottomFooter`，消除底部双栏重叠。每个表标签拥有唯一整洁底栏（高度 `28 pt`，与侧栏底栏齐平）：
- **左侧**：分段切换控件 `[ 数据 | 结构 ]`
  - 遵循 `DESIGN.md §4.1`「同一对象不同视图不重复开多个标签」；
  - M2.5 阶段 `结构` 子视图先以**只读表结构清单**展示已有元数据（列名、方言类型、是否可空、主键标记、是否生成列），切回 `数据` 完整保留筛选、排序、列宽与选中行；M4 无缝演进为完整结构设计器 + DDL 预览。
- **中间**：高信息密度等宽数字摘要
  - 诚实分页统计：如 `第 1–26 行（已达末页）` 或 `第 1–100 行 · 有下一页`；
  - 稳定主键标识：`主键: id`（无主键表则顶部展示柔和 `UnstableNoPrimaryKey` 提示条）；
  - 会话时区：`UTC` / `SYSTEM`。
- **右侧**：紧凑功能按钮组
  - `筛选 (⌘F)`（有激活条件时高亮显示计数）；
  - `列`（Popover 勾选显示/隐藏指定列 + 搜索列名，200 列宽表极实用）；
  - `上一页 (<)` / `下一页 (>)` 紧凑图标按钮；
  - `刷新 (⌘R)`。

#### 4.5.4 右侧整行检查器正式接入 `ConnectedWorkspaceView`
- 将现有 `RowInspectorView` 抽象为接受纯只读参数（当前 `columns`、当前选中 `row`、行号、`onLoadFullValue`、`onDismiss`），使其同时服务于 `WorkspaceView`（Demo）与 `ConnectedWorkspaceView`（真实连接）。
- 在 `ConnectedWorkspaceView` 主内容区右侧按需条件渲染（默认收起，宽度 `320 pt`，`Space` 呼出，`Esc` 关闭并将焦点精确归还给 `NSTableView` 原单元格）。
- 补齐 JSON 美化折叠预览（针对 JSON 字符串或合法 JSON 文本）与长值分块预览，保持一键「复制原值」100% 无损。

### 4.6 SQL 查询工作区重构

1. **移除 SQL 顶部冗余工具条**：
   - 当前数据库与 `search_path` 已上收至顶栏三元上下文胶囊（在 SQL 标签激活时，支持点击顶栏数据库选择器或在编辑器底栏查看会话库上下文）。
   - 活动事务中止（`InTransactionAborted`）与断线（`TransactionLost`）依然作为**按需高对比警示横幅**保留在编辑器正上方。
2. **TextKit 2 行号沟槽（`SqlLineNumberGutterView`）与当前行高亮**：
   - 在 `SqlEditorViewRepresentable` 的 `NSScrollView` 左侧增加自定义轻量化行号沟槽视图（或 `NSRulerView` 替代方案，避免 AppKit 旧版 `NSRulerView` 在 TextKit 2 下的已知布局抖动，推荐采用同级 `NSView` 监听 `NSView.boundsDidChangeNotification` 与 `textDidChange` 按可见区 `NSTextLayoutFragment` 坐标绘制行号）；
   - 行号采用 `11 pt monospacedDigit`，`tertiaryLabelColor`，当前光标所在行号加粗为 `secondaryLabelColor`；
   - **严守 `ADR-0010`**：行号渲染完全只读，绝不修改 `NSTextStorage` 或 `UndoManager`，不影响中文 IME 组合态。
3. **编辑器底部集成动作与状态栏**（高度 `32 pt`，位于编辑器底部、分屏分隔线之上）：
   - **左侧**：光标实时位置 `行 1, 列 1`（有选区时追加 `· 已选 42 字符`）+ 编辑器字号/换行快速菜单；
   - **中间（按需）**：当 `transactionState.isActiveOrAborted` 时展示事务胶囊（`活动事务` + `提交` / `回滚`）；
   - **右侧**：
     - `保存本地 SQL (⌘S)`（紧凑图标+短文案按钮，走 `SqlLocalSaveButton` 守卫）；
     - 运行中显示红色 `停止 (⌘.)` 按钮；
     - 主动作按钮 `运行 (⌘Return)`（按 `SafetyProfile` 呈现标准蓝 / 受保护警示橙盾牌 / 只读护栏锁，附下拉箭头支持选择「运行当前语句 / 运行选区 / 运行全部」）。
4. **结果区渐进折叠与高密度呈现**：
   - **初始未运行态**：结果区默认折叠收起（不占据 50% 空白屏），编辑器享有完整高度，底部仅留细小状态栏提示 `按 ⌘Return 运行选区或光标所在当前语句`。
   - **执行后自动展开**：收到首份结果或错误后，平滑展开下半屏结果区（默认占总高 45%，`VSplitView` 支持自由拖拽，且在结果顶条右侧提供 `[⌄]` 收起结果区按钮，快捷键 `⌘J` 切换显隐）。
   - **结果区表格复用升级后的 `GridTableViewRepresentable`**：同样获得行号列、智能列宽、`⌘C` 无损复制与右侧整行检查器联动！

### 4.7 全局快捷键与 `⌘K` 快速打开接入

将 `QuickOpenSheet` 复用升级并接入 `ConnectedWorkspaceView`，统一受 `CommandRegistry` 驱动：

| 快捷键 | 作用域 | 行为 |
|---|---|---|
| `⌘K` | 工作窗口 | 打开快速打开浮层（当前库已加载对象 + 已开标签 + 核心命令），带环境/库/Schema 消歧标签，IME 安全，`Esc` 归还焦点 |
| `⌘T` | 工作窗口 | 新建独立 SQL 查询标签（默认继承当前侧栏焦点库） |
| `⌘W` | 工作窗口 | 关闭当前活动标签（严格走 `CloseProtectionGuard`） |
| `⌘F` | 表标签 | 展开/聚焦顶部参数化筛选抽屉（若已展开则聚焦值输入框） |
| `⌘R` | 表标签 / 侧栏 | 刷新当前表数据或刷新当前库对象树 |
| `⌘C` | 数据网格 | 无损复制当前选中单元格原始 `TypedValue` |
| `Space` | 数据网格非编辑态 | 开关右侧整行检查器（编辑态仍输入空格） |
| `⌘Return` | SQL 编辑器 | 运行选区或光标所在当前语句 |
| `⌘.` | SQL 编辑器 | 取消正在运行的查询（`CancelRequested → Cancelled`） |
| `⌘S` | SQL 编辑器 | 仅保存本地 `.sql` 文件（严禁发送数据库写入） |
| `⌘J` | SQL 编辑器 | 收起/展开底部查询结果区 |
| `⌘⌥S` | 工作窗口 | 折叠/展开左侧导航栏 |
| `Esc` | 逐层退出 | 取消输入 → 关闭筛选/浮层 → 关闭检查器并归还网格原格焦点 |

---

## 5. 与设计规范、词汇表及工程门禁的一致性核对

| 核对维度 | 规范要求 | 本方案保障措施 |
|---|---|---|
| **语义色与三元表达**（`DESIGN.md §3.1`） | 禁用业务视图硬编码 RGB/Hex；所有环境/护栏/TLS/事务均须「符号+文字+语义色」 | 所有胶囊、行号、网格线、激活标签底色均收口至 `SemanticTokens`（基于 `NSColor` 系统语义色），通过 SwiftLint `no_raw_color_literals` 检查 |
| **双轨排版与等宽数字**（`DESIGN.md §3.2`） | 界面使用系统字体，数据/代码/数值保证等宽对齐与精确精度，特殊哨兵值明确区分 | 数据单元格、对象树标识符、顶栏技术路径与 SQL 统一采用 `SF Mono`（自带等宽数字与苹方中文回退），界面导航与表头采用 `SF Pro`；实施时同步更新 `DESIGN.md §3.2` |
| **领域术语**（`GLOSSARY.md`） | 统一使用 `连接配置`、`环境标签`、`安全护栏档位`、`目标身份`、`模式命名空间`、`待核实项` | 全新组件文案与标识符严格遵循词汇表，绝不混用禁用同义词 |
| **品牌与零竞品文案**（`DESIGN.md §1`） | 产品 UI 与代码中严禁出现任何竞品名；工作窗口标题不堆叠品牌标语 | 合并顶栏展示上下文胶囊而非重复 `TableRay` 标语；代码与 UI 文案零竞品字样 |
| **网格性能基线**（`ADR-0009`） | 200 列 × 10,000 行 60fps 滚动，4 项优化不可回退 | 行号列复用 `NSTextField`，智能列宽仅采样首 30 行且仅在 schema 变化时执行一次，不启用 `usesAutomaticRowHeights` |
| **TextKit 2 与 IME**（`ADR-0010`） | 高亮与行号不得污染 `NSTextStorage` / `UndoManager`，不干扰中文输入法 | 行号沟槽通过只读 `NSTextLayoutManager` 片段坐标独立绘制；所有快捷键先检查 `hasMarkedText()` |
| **SwiftLint 结构门禁**（`.swiftlint.yml`） | `file_length <= 400`、`type_body_length <= 250`、`function_body_length <= 50`、`no_cmd_s_for_db_commit` | 按组件拆分为独立小文件（`WorkspaceToolbarView`、`WorkspaceTabBar`、`WorkspaceSidebarView`、`TableFilterDrawerView`、`SqlLineNumberGutterView` 等），绝不把逻辑堆回单文件 |

---

## 6. 分阶段落地计划与 Commit 拆解

为控制改动风险、保证每一步均可通过 `./scripts/check.sh` 与实机肉眼验收，建议按 **P0 → P1 → P2** 拆分为 **4 个高内聚 Commit** 渐进落地：

### 阶段 P0（骨架焕新：顶栏 + 侧栏 + 标签栏）
- **Commit 1：`feat(macos): unify workspace titlebar, context capsule, and card-style tab bar`**
  - **改动范围**：
    - `DESIGN.md`（§3.2）：同步记录双轨字体排版约定（`SF Pro` 结构控件/表头 + `SF Mono` 数据单元格/标识符/顶栏技术路径/SQL）。
    - `DesignSystem/SemanticTokens.swift`：补齐双轨排版字体 Token（`gridHeaderNSFont`、`gridCellNSFont`、`gridRowNumberNSFont`、`gridSentinelNSFont`、`sidebarIdentifierNSFont`、`contextCapsuleMonoFont`、`sqlGutterNSFont`）。
    - `App/TableRayAppScenes.swift`：启用原生合并工具栏风格（`.windowToolbarStyle(.unified(showsTitle: false))`）。
    - 新增 `Workspace/WorkspaceToolbarView.swift`：`WorkspaceContextCapsule`（三元环境+护栏+TLS+方言+连接+库/Schema+对象）、数据库快捷切换器 Popover、连接详情 Popover。
    - 新增 `Workspace/WorkspaceTabBar.swift`：原生凹槽+抬起激活卡片标签栏、类型图标、脏点/事务状态点、悬停关闭按钮、`+` 与溢出菜单。
    - 更新 `Workspace/ConnectedWorkspaceView.swift`：接入合并顶栏与新标签栏，移除旧 `headerToolbar` 与重复 `bottomFooter`。
- **Commit 2：`feat(macos): upgrade sidebar with segmented Objects/Queries/History and active-db focus`**
  - **改动范围**：
    - 新增 `Workspace/WorkspaceSidebarView.swift`：三段式切换（`对象 / 查询 / 历史`）、原生搜索栏、底部轻操作条、内嵌历史视图（含受保护档位提示）。
    - 更新 `ObjectBrowser/ObjectBrowserOutlineView.swift`：`sourceList` 高亮风格、语义着色对象图标、紧凑分组行样式。
    - 更新 `Services/ConnectedWorkspaceController.swift`：增加 `activeDatabaseName` 焦点库切换逻辑（仍保持延迟加载、MySQL 2 层 / PG 3 层命名空间、系统库次级收口）。

### 阶段 P1（表数据核心体验：网格精修 + 筛选抽屉 + 右侧检查器）
- **Commit 3：`feat(macos): polish data grid with row gutter, smart widths, header sort, collapsible filter, and row inspector`**
  - **改动范围**：
    - 更新 `DataGrid/GridTableViewRepresentable.swift`：新增左侧行号列、首屏采样智能列宽与列宽记忆、列头点击三态排序与排序指示箭头、单元格焦点框、`⌘C` 无损复制与右键上下文菜单。
    - 新增 `Workspace/TableFilterDrawerView.swift` & `Workspace/TableStructureReadonlyView.swift`：默认收起的多条件参数化筛选抽屉（`⌘F`）与 `数据 / 结构` 只读结构视图。
    - 更新 `Workspace/PaginatedTableTabView.swift`：移除顶部常驻筛选排序栏，落地唯一单层底栏（`数据/结构` 分段 + 诚实分页统计 + 筛选/列显隐/翻页）。
    - 重构 `DataGrid/RowInspectorView.swift` 并接入 `ConnectedWorkspaceView.swift`：打通真实表与 SQL 结果集的 `Space` / `Esc` 检查器闭环。

### 阶段 P2（SQL 工作区精修 + `⌘K` 全局快速打开）
- **Commit 4：`feat(macos): add TextKit 2 line gutter, collapsible SQL result pane, bottom bar, and Cmd+K quick open`**
  - **改动范围**：
    - 新增 `SqlEditor/SqlLineNumberGutterView.swift`：TextKit 2 只读行号沟槽与当前行淡高亮，实时输出 `(line, column, selectionLength)`。
    - 更新 `SqlEditor/SqlEditorTextView.swift` & `SqlEditor/SqlTabWorkspaceView.swift`：移除 SQL 顶部工具条、落地编辑器底部状态与动作条、默认折叠未运行结果区、执行后自动展开并支持 `⌘J` 显隐切换。
    - 更新 `Workspace/QuickOpenSheet.swift` 并接入 `ConnectedWorkspaceView.swift`：支持 `⌘K` 检索当前库对象、已开标签与命令。
    - 补齐 `Tests/TableRayAppTests/` 回归单测（智能列宽、三态排序、行号偏移、多条件筛选组合、焦点库切换、结果区显隐状态与 `CloseProtectionGuard`）。

---

## 7. 验收门禁（R1.5 工作区视觉与交互复检）

每完成一个阶段须运行 `./scripts/check.sh`（0 警告、0 SwiftLint 违规、全量 Rust/Swift 单测通过）与 `./scripts/build-macos.sh --release`，并在真实 Release `TableRay.app` 上使用本机 Docker 合成双库（MySQL 8.4 + PostgreSQL 17）逐项核验：

- [ ] **视觉密度与空间**：顶栏与窗口标题合并为单层；底部仅存在唯一单层状态栏；表浏览默认无臃肿顶部筛选条；SQL 标签未执行前编辑器占满工作区。
- [ ] **双轨字体与中英文混排**：数据网格单元格、侧栏对象名、顶栏技术路径与 SQL 编辑器均为清爽等宽 `SF Mono`；表头与导航控件为克制字重 `SF Pro`；中英文混排基线对齐无裁切，`NULL` 低对比柔和清晰，ULID/UUID 与数值纵向严格对齐。
- [ ] **三元上下文与安全清晰度**：浅色、深色、提高对比度三种外观下，顶栏胶囊均可一眼分辨环境（符号+文字+色）、安全护栏、TLS 降级警告、连接与当前库/Schema。
- [ ] **双库命名空间**：MySQL 切库直接平铺 `表 / 视图`；PostgreSQL 保持 `当前库 → Schema（默认 public 置顶）→ 对象` 且不启动全量扫库。
- [ ] **网格专业体验**：左侧行号随分页准确递增；长列不被一律截断至 130 pt；点击列头三态排序生效；`⌘F` 展开多条件参数化筛选；`⌘C` 无损复制原值；`Space` 打开右侧检查器、`Esc` 关闭后焦点精准回到原格。
- [ ] **SQL 编辑器与性能**：行号随滚动/换行精准对齐，中文拼音输入法选词无错位、不误触执行，撤销栈不受高亮与行号影响；200 列宽表滚动保持流畅无卡顿。
- [ ] **响应式三断点**：`1440 × 900`、`1280 × 800`、`1024 × 700 pt` 下无元素裁切、无重叠，窄窗优先收起检查器与侧栏并保留环境/护栏/停止按钮。
