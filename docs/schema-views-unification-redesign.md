# TableRay 表内视图（数据 / 结构 / 索引）与 DDL 气泡统一优化方案

> 消除 `结构 / 索引` 与 `数据` 视图的视觉及操作割裂 · 移除突兀的 `操作` 列 · 重做底部 DDL 预览抽屉 · 将 `DDL` 改为点击外部即关的轻量弹出气泡 · 全量审查并修复当前未提交代码中的交互与逻辑缺陷

| 元信息 | 内容 |
|---|---|
| **文档路径** | `docs/schema-views-unification-redesign.md` |
| **编制日期** | `2026-12-28`（v1.1：纳入 `操作` 列移除结论、DDL 预览抽屉重做、DDL 轻量 Popover 形态及当前未提交代码全量审查） |
| **适用模块** | `apps/macos/Packages/TableRayApp`（`DataGrid` / `SchemaDesigner` / `SqlEditor` / `Workspace`） · `engine/crates/runtime/src/schema` |
| **上游权威** | [blueprint.md](../blueprint.md) · [DESIGN.md](../DESIGN.md)（§3–§6, §8） · [schema-designer-design.md](schema-designer-design.md) · [row-commit-transaction-ux-design.md](row-commit-transaction-ux-design.md) |
| **上游同步提醒** | 按 `AGENTS.md` 权威顺序，落地「`DDL` 由第 4 个全页子视图改为底栏锚定轻量 Popover」前，须同步更新 `DESIGN.md §4.1/4.2/6.2`、`blueprint.md §9.1` 与 `docs/schema-designer-design.md §3.1` |
| **文档定位** | 内部设计评审与可执行 UI/交互/逻辑重构方案（遵循 `DESIGN.md §1`，竞品对标仅用于内部评审，产品对外文案与代码中不出现任何竞品名称） |

---

## 1. 现状诊断与根因分析

结合实机对比截图与当前未提交源码审查，TableRay 表文档标签内部存在**“两套界面语言、三套交互心智、多处状态联动漏接”**问题：`数据` 页已具备成熟的 macOS 原生电子表格体验，而新增的 `结构`、`索引`、`DDL` 与底部 `DDL 预览抽屉` 仍停留在偏 Web 表单与裸 SwiftUI 原型态。

### 1.1 为什么参照产品的 `Data / Structure / Index` + `DDL` 气泡高度自洽

1. **三张表同一套原生底盘**：`Data`、`Structure`、`Index` 全部采用同一电子表格语言——统一表头、固定紧凑行高、1px 竖向列分隔线、**铺满整个空白视口的交替斑马纹**（即使仅有 1 行或 7 行也不出现大片刺眼白底）。
2. **单元格级交互，拒绝整行变表单**：单击选格、双击/回车仅编辑当前单元格；枚举与类型列在静默态仅于右侧保留极轻 `↕` 指示符，修改格以语义底色原地高亮，保持表格整体视觉平静。
3. **无突兀的 `操作` 图标列**：`Structure` 与 `Index` 与 `Data` 一样不额外加 `操作` 列，删除与撤销通过选中行 + 底栏 `−` 按钮、`⌘⌫` 快捷键及右键菜单完成。
4. **DDL 以轻量浮层气泡（Popover）随看随关**：查看建表 DDL 属于高频短暂查阅动作，用锚定在底栏 `DDL` 按钮上的圆角 Popover 呈现（带语法高亮、行号、底部表统计），**点击弹窗外任意位置或按 `Esc` 立即关闭**，不打断当前在 `结构` / `数据` / `索引` 中的工作心流。

### 1.2 TableRay 当前四视图割裂矩阵

| 对比维度 | `数据` 视图（当前已优秀） | `结构` / `索引` 视图（当前痛点） | `DDL` 页 & 底部 DDL 预览抽屉（当前痛点） |
|---|---|---|---|
| **底层渲染组件** | AppKit `NSTableView`（`GridTableViewRepresentable`） | SwiftUI `ScrollView` + `LazyVStack` + 固定宽 `HStack` | SwiftUI 双向 `ScrollView([.vertical, .horizontal])` + 裸 `Text` |
| **空白区与网格质感** | **全高交替斑马纹** + 1px 纵向分隔线 | 数据结束后 70%–90% 刺眼留白，无竖线 | **SQL 语句漂浮居中在整片空白正中央**（全页 DDL 与底部预览抽屉均中招） |
| **列头与列宽** | 原生 `NSTableHeaderView`（`12pt Semibold` 居中）、自由拖拽调宽 | 左对齐 `11.5pt` 灰字、硬编码列宽（右侧留白同时 `collation` 截断） | 无全高左对齐行号沟槽，无语法高亮 |
| **操作列与编辑粒度** | **零操作列**；单击蓝框选单格、双击/`Enter`/打字原位改单格、`−` + `⌘⌫` 删除 | **末尾硬加 `操作`（铅笔/垃圾桶）列**（连主键行都留着灰掉的红垃圾桶）；点击行把整行撑成表单 | 预览抽屉双层顶栏叠压（~60pt）、左侧卡片不能反向定位或单项撤销 |
| **顶栏与右侧检查器** | 无冗余路径条；统一使用窗口级右侧检查器（`Space`） | 重复显示 `sales_dev.orders` 和重复刷新按钮；**与窗口级检查器打架导致同时弹出两个右侧边栏** | DDL 顶栏显示原始 UTC ISO 时间 `2026-12-28T13:32:23Z` |
| **底栏按钮风格** | 20pt 扁平语义胶囊（`TableBottomFooterEditActions`），草稿胶囊在左侧 `footerMetrics` | 混用系统 `.buttonStyle(.bordered)` 凸起灰钮（`TableSchemaFooterActions`），缺 `−` 钮，草稿徽标错插在右侧动作组中间 | 占据第四个主切换位，导致浏览 DDL 必须切离当前网格 |

---

## 2. 核心统一设计原则

1. **三表一格（One Grid Engine）**：`数据`、`结构`、`索引` 统一基于 AppKit `NSTableView` 渲染，共享行高、表头、全高斑马纹、1px 竖线、可调列宽、`#` 沟槽与语义草稿着色。
2. **格级交互、彻底移除 `操作` 列（Cell-First, No Action Column）**：彻底取消 `结构` 与 `索引` 末尾的 `操作` 图标列，对齐 `数据` 视图的单元格选区、单格原位编辑、底栏 `+ / −`、`⌘⌫` 与右键菜单。
3. **DDL 轻量化为底栏锚定 Popover（Click-Outside to Dismiss）**：底栏左侧分段器收敛为 `[ 数据 | 结构 | 索引 ]`，紧邻其后（或底栏固定位置）放置 `DDL` 触发按钮，点击向上弹出带语法高亮、行号与底部元数据的原生 Popover，点击外部或按 `Esc` 即关。
4. **预览抽屉与代码画布复用 TextKit 2（Zero Centered Plain Text）**：DDL 气泡与底部 `TableDdlPreviewDrawer` 均复用 `SqlEditor/` 现成语法高亮与左上对齐代码容器，彻底消除双向 `ScrollView` 居中 Bug 与黑白裸字。
5. **交互链路与双引擎 DDL 语义严密闭环**：同步修复当前未提交代码中的快捷键分流、统一检查器、撤销粒度、关闭保护与双引擎 `ALTER COLUMN` 精度缺陷，安全护栏零退让。

---

## 3. 专项改造方案一：`结构` 与 `索引` 统一接入 AppKit `NSTableView`（并移除 `操作` 列）

### 3.1 为什么必须移除末尾 `操作` 列

在电子表格范式的桌面数据库客户端中，每行末尾放一列 `✏️ / 🗑` 存在 4 个明显问题：

1. **心智割裂**：`数据` 页没有操作列（靠选中 + 双击改格 + 底栏 `−` / `⌘⌫` / 右键菜单），切到 `结构 / 索引` 突然变成 Web 后台管理表格，视觉突兀且破坏一致感。
2. **视觉噪音重**：哪怕全表只有 1 行 `PRIMARY` 索引（且主键不可删除），仍然孤零零渲染一整列 `操作` 和一个灰掉的红垃圾桶图标；多列时右侧排满一竖排红色垃圾桶，显得廉价且有误触压迫感。
3. **浪费宝贵水平宽度**：挤占 `注释` / `字符集与排序规则` 等信息列空间。
4. **功能与现有入口重复**：单格点击就能编辑、右键菜单与底栏 `−` 就能删除、预览抽屉与 `⌘Z` 就能撤销，不需要每行常驻两个图标。

**替代与承接方案（100% 对齐 `数据` 页）**：
- **编辑**：单击选中目标单元格（1.5pt 蓝框）→ 双击 / `Enter` / 直接打字 / 点击下拉 `↕` 即可原位修改当前单元格；
- **删除**：选中行后点击底栏红底 `−` 按钮、或按 `⌘⌫`、或右键选择「标记删除列 / 索引」（对已标记删除行再次点击 `−` 或 `⌘⌫` 即撤销删除标记；对新增草稿行直接移除）；主键列/主键索引选中时底栏 `−` 自动置灰禁用并带 Tooltip 说明原因；
- **单步撤销**：选中被改单元格/行后右键「撤销此格修改 / 撤销此行修改」，或通过底部 DDL 预览抽屉的每步 `↩` 按钮精准撤销，或按 `⌘Z` 顺序撤销。

### 3.2 统一视觉基线（对齐 `GridTableViewRepresentable`）

| 视觉参数 | 统一规范 | 复用源 |
|---|---|---|
| 表格控件 | AppKit `NSTableView`（`style = .plain`，`intercellSpacing = .zero`） | `TableRayGridTableView` |
| 全高斑马纹 | `usesAlternatingRowBackgroundColors = true`（向下铺满整个空白视口） | 与 `数据` 一致 |
| 列分隔线 | `gridStyleMask = [.solidVerticalGridLineMask]` + `SemanticTokens.gridLineNSColor` | 与 `数据` 一致 |
| 行高与表头 | 行高固定 `26 pt`；原生 `NSTableHeaderView`（`SF Pro Semibold 12pt` 居中，支持拖拽调宽并按视图持久化） | `SemanticTokens.defaultGridRowHeight` / `gridHeaderNSFont` |
| `#` 序号沟槽 | 固定宽 `48 pt`，右对齐：`1..N` / `+1`（绿）/ `• 3`（蓝）/ `− 4`（红） | `SemanticTokens.gridRowNumberNSFont` |
| 单元格焦点与脏态 | 当前格 `1.5 pt` 蓝框；修改格淡蓝底 + 左 `2.5 pt` 边条；新增行淡绿底 + 顶部 1px 绿线；待删行淡红底 + 删除线 | `TableRayGridCellView` |

### 3.3 单元格级内联编辑规范

| 单元格类别 | 对应列（`结构` / `索引`） | 静默态 | 激活态（仅作用于当前单元格） |
|---|---|---|---|
| **文本输入格** | `列名`、`默认值`、`注释`、`索引名` | 静态等宽/无衬线文本（带 `PK`/`FK` 轻徽标或弱灰哨兵值） | 复用 `TableRayGridCellView.beginInlineEdit`，原位 `NSTextField`；`Enter` 提交、`Esc` 还原、`Tab` 跳下一格 |
| **可输可选组合格** | `数据类型` | 静态等宽文本 + 右侧极轻 `↕` 弱灰指示符（可编辑时显示） | 在单元格 `bounds` 原位挂载精确等宽的 `NSComboBox`（复用 `SchemaDataTypePresets` + IME 保护），下拉紧贴单元格正下方且与列宽一致 |
| **离散枚举格** | `可空`、`字符集`、`排序规则`、`附加属性`（新增列）、`索引类型`、`算法/方法`、`并发构建(PG)` | 静态文本 + 右侧极轻 `↕` 弱灰指示符 | 单击 `↕` 或按 `Enter`/`Space` 在单元格正下方弹出原生 `NSMenu`（最小宽度等于单元格宽度），单步选中即更新草稿 |
| **多列结构选择格** | 索引 `列与顺序` | 紧凑有序文本（如 `status ASC, created_at DESC`）+ 右侧 `↕` | 单击/双击/`Enter` 以原生 `NSPopover` 锚定在当前单元格正下方弹出 `IndexColumnsPickerPopover`（同时支持新建索引与已有非主键索引编辑） |
| **只读格** | `外键`、`状态/条件` | 弱灰或语义提示文本 | 只读；右键可快速展开右侧检查器查看完整外键/条件定义 |

### 3.4 顶栏减噪与表头 Y 轴零跳动

- **移除冗余 `TableSchemaHeaderBar`**：窗口顶栏胶囊已完整展示 `环境 · 方言版本 · 连接 · 库 · 表名`，因此常态下 `结构` 与 `索引` 的列头与 `数据` 页一样**紧贴标签栏下方**，表头 Y 坐标零跳动。
- **表级摘要沉降到底栏 `footerMetrics`**（如 `7 列 · 1 索引 · 主键: id · InnoDB · utf8mb4`），与 `数据` 页底栏的 `第 1–4 行 · 主键: id · SYSTEM` 完全同构。
- **过滤条改为按需折叠**（`⌘F` 或点击底栏「过滤」在表头上方展开 30pt 单行过滤条，`Esc` 关闭），与 `数据` 页 `TableFilterDrawerView` 行为完全一致。
- **右侧检查器收口到窗口唯一槽位**：删除视图内独立的 `TableSchemaInspectorView` 侧栏开关，复用窗口顶栏最右 `sidebar.right` 按钮与 `Space` 快捷键（见 §6 缺陷 #3）。

---

## 4. 专项改造方案二：`DDL` 升级为点击外部即关的轻量 Popover

参考图 3 交互范式，将 `DDL` 从“占用主画布的第 4 个全屏标签”改造为**底栏锚定原生 Popover**：

### 4.1 入口与关闭交互

```text
底栏左侧：
  [ 数据 | 结构 | 索引 ]   [ DDL ]   |   7 列 · 1 索引 · 主键: id · InnoDB
                              ▲
         ┌────────────────────┴──────────────────────────────────────────────────┐
         │   1 | CREATE TABLE `orders` (                                         │
         │   2 |   `id` bigint unsigned NOT NULL,                                │
         │   3 |   `order_no` varchar(64) NOT NULL,                              │
         │   4 |   `amount` decimal(20,6) NOT NULL,                              │
         │   5 |   `status` varchar(32) NOT NULL,                                │
         │   6 |   `customer_note` varchar(255) DEFAULT NULL,                    │
         │   7 |   `payload_json` mediumtext,                                    │
         │   8 |   `created_at` datetime(6) NOT NULL,                            │
         │   9 |   PRIMARY KEY (`id`)                                            │
         │  10 | ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai │
         │     |                                                                 │
         ├─────┴─────────────────────────────────────────────────────────────────┤
         │ [复制] [在 SQL 标签打开] [换行] [↻]   MySQL 8.4 · InnoDB · 快照 21:32:23 │
         └───────────────────────────────────────────────────────────────────────┘
```

- **全模式随手可查**：无论用户当前在 `数据`、`结构` 还是 `索引`，都可直接点击底栏 `[ DDL ]` 按钮（或按快捷入口）向上弹出该表的建表 DDL 气泡；若当前尚未采集 `schemaSnapshot`，气泡打开时自动异步采集并在气泡内呈现紧凑加载态。
- **极低心智负担的关闭逻辑**：使用 SwiftUI `.popover(isPresented: $isDdlPopoverOpen, arrowEdge: .top)`（底层即 macOS 原生 `NSPopover`，`behavior = .transient`），**点击气泡外任意区域或按 `Esc` 立即自动关闭**，完全不丢失当前表格选中单元格与滚动位置。
- **尺寸与视觉规格**：
  - 推荐尺寸：`width: 680 pt`、`height: 400 pt`（窄窗下按视口 `min(680, proxy.size.width - 48)`、`min(400, proxy.size.height - 96)` 自适应钳制）；
  - 系统原生毛玻璃/浅卡片边框、圆角、阴影及指向底部 `DDL` 按钮的三角箭头；
  - 若当前在 `结构 / 索引` 视图有未提交草稿，`[ DDL ]` 气泡展示的是**服务端当前真实建表 DDL**（权威快照），而底部抽屉 `[ DDL 预览 ]` 展示的是**本次待执行的结构变更增量 DDL**，两者职责彻底清晰不混淆！

### 4.2 气泡内部布局（彻底解决居中与无高亮痛点）

1. **主代码区（占上部全部高度）**：
   - 嵌入全新抽离的 `ReadOnlySqlCodeView`（位于 `SqlEditor/ReadOnlySqlCodeView.swift`），直接复用 `SqlEditorContainerNSView` + `SqlTextKit2TextView(isEditable: false, isSelectable: true, usesFindBar: true)` + `SqlLineNumberGutterView` + `BackgroundSqlHighlighter`；
   - **严格左上角对齐**，彻底告别双向 `ScrollView` 居中漂浮 Bug；
   - **全高左侧行号沟槽**（`sqlGutterBackgroundNSColor` + 0.5pt 右竖线）；
   - **完整双引擎 SQL 语法高亮**（关键字 `systemBlue`、反引号/双引号标识符 `systemTeal`、字符串 `systemRed`、数字 `systemPurple`、注释 `secondaryLabelColor`，原生适配明暗与高对比度）；
   - **`SF Mono 13 pt`、`1.45×` 行高**（对齐 `DESIGN.md §3.2`），支持原生 `⌘F` 页内查找高亮与三击选行复制。
2. **紧凑底部元数据与操作条（height `32 pt`，`subtleSurface` + 顶部 `Divider`）**：
   - **左侧轻量操作图标簇**：`复制 DDL`（带 `已复制` 瞬态反馈）、`在 SQL 标签打开`（不自动执行）、`自动换行` 切换、`刷新快照`；
   - **右侧紧凑表级元信息**（`11 pt` 次级灰等宽数字）：`MySQL 8.4 · SHOW CREATE TABLE · InnoDB · utf8mb4_0900_ai_ci · 快照 21:32:23`（PG 显示 `PostgreSQL 17 · 规范化 DDL · 7 列 · 1 索引 · 快照 21:32:23`），彻底取代原始 UTC ISO 时间 `2026-12-28T13:32:23Z`。

---

## 5. 专项改造方案三：底部 `DDL 预览抽屉` 与底栏全面对齐 `数据` 视图

### 5.1 重做 `TableDdlPreviewDrawer`（消除图 1 中的三大丑点）

当前图 1 中的 `TableDdlPreviewDrawer` 存在 3 个显眼缺陷：① 右侧 SQL 用了 `ScrollView([.vertical, .horizontal])` 导致单行 `ALTER TABLE` 漂浮居中在巨大空白正中；② 纯黑白无语法高亮；③ 顶部标题栏 + 事务提示条叠了两层 chrome（~60pt），且左侧卡片不可交互。

**统一重构方案（100% 对齐 `TableChangePreviewDrawer`）**：

1. **统一单层 28pt 顶栏与拖拽手柄**：
   - 拖拽手柄完全复用 `TableChangePreviewDrawer` 的 7pt 居中胶囊 + `NSCursor.resizeUpDown` 光标反馈；
   - 单层 `28 pt` 顶栏（`SemanticTokens.chromeBarBackground`）：左侧为分段标签 `[ SQL 预览 (N) | 变更明细 (M项) ]` 或紧接紧凑风险/资格胶囊（`高风险 · 仅计划` / `低风险 · 白名单可直执`），右侧为扁平 20pt `复制 DDL`、`在 SQL 标签打开`、`×` 关闭钮；
   - **事务告知条瘦身为底部单行 10.5pt 弱灰脚注**（与 `TableChangePreviewDrawer` 底部注释“注：上方为可读值预览…”处于同一位置与字号），把宝贵的垂直高度全部还给 SQL 代码区！
2. **右侧 / 主 SQL 预览区彻底修复居中并接入语法高亮**：
   - 放弃双向 `ScrollView([.vertical, .horizontal])` 居中写法，改为复用 `ReadOnlySqlCodeView`（带全高行号沟槽、严格左上对齐、双引擎 SQL 语法高亮、`12 pt` 等宽字体与自动换行），或与 `TableChangePreviewDrawer` 一致采用单向垂直 `ScrollView` + `RowChangeSqlPreviewFormatter.highlightedSql(...)`（推荐复用 `ReadOnlySqlCodeView(fontSize: 12)`，同时获得行号与绝对左上对齐）。
3. **左侧变更步骤清单升级为可交互 Diff 面板**（240pt 宽，可随窄窗收敛为 tab 切换）：
   - 每条步骤卡片显示序号、变更类型色标（`+` 绿 / `~` 蓝 / `−` 红）、简洁摘要与（若有）高风险提示；
   - **点击卡片**：立即高亮并滚动主表格定位到对应列或索引；
   - **卡片右侧 `↩` 按钮**：支持单步撤销该列或该索引的草稿修改（与 `TableChangePreviewDiffList` 交互完全一致）。

### 5.2 三视图底栏完全同构（`TableBottomFooterView`）

```text
[数据-常态]  [数据|结构|索引] [DDL] | 第 1–4 行 · 主键: id · SYSTEM         | [+ 新增行] [−]                          | 筛选 | 列 | < > ↻
[结构-常态]  [数据|结构|索引] [DDL] | 7 列 · 1 索引 · 主键: id · InnoDB     | [+ 新增列] [−]                          | 过滤 |       ↻
[索引-常态]  [数据|结构|索引] [DDL] | 7 列 · 1 索引 · 主键: id · InnoDB     | [+ 新增索引] [−]                        | 过滤 |       ↻

[数据-草稿]  [数据|结构|索引] [DDL] | [✎ +1 · ~2 未写入]                    | [+] [−] | ↩ 撤销  ✕ 放弃 [SQL 预览] [✓ 提交修改]   | 筛选 | 列 | < > ↻
[结构-草稿]  [数据|结构|索引] [DDL] | [✎ ~1 列 未写入]                      | [+] [−] | ↩ 撤销  ✕ 放弃 [DDL 预览] [在 SQL 打开]  | 过滤 |       ↻
```

- 抽取公共组件 `Workspace/TableFooterButtonComponents.swift`，彻底替换 `TableSchemaFooterActions` 中的 `.buttonStyle(.bordered)` 灰色系统按钮，让三视图按钮高度（`20 pt` / 主钮 `21 pt`）、圆角（`4 pt`）、语义底色与窄窗折叠策略完全一致。
- 草稿汇总胶囊统一归位到左侧 `footerMetrics`（点击定位至首个待修改的列/索引行），右侧动作区不再夹杂状态徽标。

---

## 6. 当前暂存 / 未提交代码全量审查清单（10 项隐藏缺陷与修复方案）

对当前工作区全部未提交与新增文件（`SchemaDesigner/`、`Workspace/`、`Services/ConnectedWorkspaceController+Schema.swift`、`TabDocumentModels.swift`、`engine/crates/runtime/src/schema/plan.rs`）进行了逐行代码审查，除上述 3 个显性 UI 问题外，共发现 **10 项真实的交互、状态与 SQL 生成逻辑缺陷**，需在本次重构中一并收口：

| 编号 | 级别 | 位置（源码定位） | 缺陷现象与根因 | 建议修复方案 |
|---:|:---:|---|---|---|
| **A1** | **高 · 交互 Bug** | `PaginatedTableTabView.swift:178` & `PaginatedTableTabView+Actions.swift:200` | 在 `结构` / `索引` 页按 **`⌘F`** 会调用 `toggleFilterBar`，内部写死了 `if nextOpen, state.subViewMode != .data { state.subViewMode = .data }`，导致页面**强行跳回 `数据` 页**！ | `⌘F` 按当前 `subViewMode` 路由：`数据` 开关数据筛选抽屉，`结构`/`索引` 展开并聚焦对应的折叠过滤框；`DDL` Popover 打开时优先由气泡内 `NSTextView` 响应原生 `FindBar`。 |
| **A2** | **高 · 交互 Bug** | `ConnectedWorkspaceView.swift:46` & `TableStructureGridView.swift:54` | 存在**两套互相打架的右侧检查器**：窗口顶栏 `sidebar.right` 按钮与 `Space` 控制 `controller.isInspectorOpen`（始终渲染数据行 `ConnectedRowInspectorView`），而 `结构`/`索引` 内部又自建了 `state.isSchemaInspectorOpen` 渲染 `TableSchemaInspectorView`。用户在 `结构` 页点顶栏检查器图标会**同时弹出两个并排右侧栏**！ | 删除视图内第二套检查器开关与 `isSchemaInspectorOpen`；统一由窗口唯一检查器槽位 `ConnectedWorkspaceView` 根据当前表 `subViewMode` 动态渲染：`数据` → `ConnectedRowInspectorView`，`结构`/`索引` → `TableSchemaInspectorView`（选中列/索引同步存至 `TableTabDocumentState`）。 |
| **A3** | **高 · 交互 Bug** | `ConnectedWorkspaceController.swift:136` & `PaginatedTableTabView+Schema.swift:56` | 顶栏刷新按钮与 **`⌘R`** 调用 `refreshActiveTab()`，但对 `.table` 只刷新了数据分页（`reloadTableTab`），**在 `结构`/`索引` 页按 `⌘R` 完全不刷表结构**；且原 `refreshSchemaSnapshot()` 刷新前不检查 `schemaDraft.hasChanges`，可能引发快照与草稿基准错位。 | `refreshActiveTab()` 按 `subViewMode` 分发：在 `结构`/`索引` 刷新 `schemaSnapshot`；若存在未提交 `schemaDraft`，统一经过与 `数据` 页一致的确认弹窗（保留草稿返回 / 放弃草稿并刷新）。 |
| **A4** | **高 · 逻辑 Bug** | `ConnectedWorkspaceController+Schema.swift:37` & `TableStructureDraftRows.swift` | **`⌘Z` 撤销栈按字符粒度爆炸 + 高频 FFI 抖动**：`TextField` 每敲一个字母就触发 `mutateSchemaDraft`，每次压入一整份 `TableSchemaDraftState` 到 `schemaUndoStack`（上限 50）并同步调一次 Rust `previewSingleTableDdlPlan`。输入一个列名+类型+注释就会把 50 步撤销栈刷爆，按 `⌘Z` 只能逐字母撤回。 | 切换至 AppKit `NSTableView` 单元格级编辑后，仅在**单元格提交**（`finishActiveInlineEdit(commit: true)`）、枚举选择、行增删或 Popover 确认时调用一次 `mutateSchemaDraft` 压栈并刷新预览；一次逻辑编辑 = 一步撤销 = 一次预览。 |
| **A5** | **高 · 逻辑 Bug** | `TabDocumentModels.swift:24` & `ConnectedWorkspaceView+M3Sheets.swift:195,220` | **关闭保护弹窗文案与「返回审查」动作错位**：仅含 `SchemaDraft` 时，`CloseProtectionGuard` 复用了 `.requireEditDraftDecision`，关闭弹窗错报“有 N **行**本地暂存修改”，且点击**「返回审查」**会调用 `controller.prepareEditReview(tabId:)`（行编辑审查），而非展开 `DDL 预览抽屉`！ | 在 `CloseProtectionDecision` 中新增 `.requireSchemaDraftDecision(tabTitle: String, changeSummary: String)`（或携带 `hasRowDraft` / `hasSchemaDraft`），关闭弹窗准确提示结构草稿项数；点击「返回审查」自动切至对应视图并展开 `isDdlPreviewDrawerOpen = true`。 |
| **A6** | **高 · 引擎逻辑 Bug** | `engine/crates/runtime/src/schema/plan.rs:463-501` | **PostgreSQL `emit_alter_column_sql` 无条件输出全量 `ALTER COLUMN` 子句**：即使用户只改了列注释或可空性，PG 也会一口气生成 `ALTER COLUMN TYPE` + `SET/DROP NOT NULL` + `SET/DROP DEFAULT`。当原列有 `nextval(...)` 序列默认值而前端解析差异或未改默认值时，甚至可能生成危险的 `DROP DEFAULT`！ | 改造 `build_single_table_ddl_plan`（或 `DraftAlterColumn` 携带 `changed_fields` / 传入原列 `ColumnSchemaSpec`），PostgreSQL 仅对**实际发生变化的属性**生成对应的 `RENAME` / `TYPE` / `SET|DROP NOT NULL` / `SET|DROP DEFAULT` / `COMMENT ON` 子句。 |
| **A7** | **高 · 引擎逻辑 Bug** | `engine/crates/runtime/src/schema/plan.rs:438-460` | **MySQL `MODIFY/CHANGE COLUMN` 未保留原列附加属性**：若用户编辑了带 `AUTO_INCREMENT` 或 `ON UPDATE CURRENT_TIMESTAMP` 的列，生成的 MySQL `MODIFY COLUMN` 未透传这些 `EXTRA` 属性，发到 SQL 标签执行会**静默丢失自增或自动更新时间**！ | 在 `DraftAlterColumn`（或快照对照）中透传 MySQL 原列 `auto_increment`、`on_update_expression`、`charset`、`collation`，在生成 `MODIFY/CHANGE COLUMN` 时完整保留；对生成列（`GENERATED`）显式阻断或附带 `uncovered_warnings` 警示。 |
| **A8** | **中 · 交互 Bug** | `PaginatedTableTabView.swift:32` | **`schemaFilterText` 在 `结构` 与 `索引` 间共用**：在 `结构` 页搜索列名 `amount` 后切到 `索引` 页，索引列表仍被 `amount` 过滤并显示「该表暂无索引」，误导用户以为索引丢失。 | 将过滤文本与展开态拆为 `structureFilterText` / `isStructureFilterVisible` 与 `indexFilterText` / `isIndexFilterVisible` 存入 `TableTabDocumentState`，各视图独立记忆。 |
| **A9** | **中 · 交互 Bug** | `PaginatedTableTabView.swift:208` & `PaginatedTableTabView+Actions.swift:267` | **`⌘⇧N` 与 `Esc` 链未覆盖结构/索引/DDL**：在 `结构`/`索引` 页按 `⌘⇧N` 无反应；按 `Esc` 无法收起 `DDL 预览抽屉`、无法关闭 `DDL` 气泡、无法关闭结构过滤条。 | `⌘⇧N` 在 `结构` 页新增列、在 `索引` 页新增索引；`Esc` 按 `DESIGN.md §6.1` 逐层退出：`单元格编辑 → 索引列浮层 / DDL 气泡 → DDL/SQL 预览抽屉 → 过滤条 → 右侧检查器`。 |
| **A10** | **中 · 体验/整洁度** | `TableSchemaFooterActions.swift:54` & `Workspace/TableStructureReadonlyView.swift` | ① 点击底栏「放弃全部结构草稿」按钮**无防误触二次确认**（`数据` 页修改 ≥2 项有确认气泡）；② 删除某待新增列后未同步清理引用该列的草稿索引键列；③ 仓库残留无用死文件 `Workspace/TableStructureReadonlyView.swift`。 | ① 结构草稿 `totalChangeCount >= 2` 时复用 `数据` 页同款确认气泡；② 移除新增列或标记删除列时同步校验草稿索引并提示；③ 清理 `TableStructureReadonlyView.swift` 等旧占位代码。 |

---

## 7. 代码模块规划与文件变更清单

遵循 SwiftLint 约束（单文件 `<= 400` 行、类型体 `<= 250` 行、函数体 `<= 50` 行）与现有分层架构：

### 7.1 上游文档同步（先文档、后代码）
- [DESIGN.md](../DESIGN.md)（§4.1、§4.2、§6.2）、[blueprint.md](../blueprint.md)（§9.1）、[docs/schema-designer-design.md](schema-designer-design.md)（§3.1、§3.5）：将表文档子视图口径更新为「`数据 / 结构 / 索引` 三段统一原生网格 + 底栏 `DDL` 轻量弹出气泡（点击外部即关）」。

### 7.2 引擎侧小幅精准修复（Rust）
- `engine/crates/domain/src/schema.rs` & `engine/crates/runtime/src/schema/plan.rs`（及 `ffi/src/schema_types.rs` 按需同步）：
  - 修复 **A6**（PostgreSQL `emit_alter_column_sql` 按字段 Diff 仅生成实际改动项，不误发 `DROP DEFAULT` / 无效 `TYPE`）；
  - 修复 **A7**（MySQL `MODIFY/CHANGE COLUMN` 保留原列 `AUTO_INCREMENT`、`ON UPDATE` 等属性并补单测验证）。

### 7.3 macOS 壳层模块改造（Swift / AppKit）

| 路径 | 动作 | 职责说明 |
|---|---|---|
| `DataGrid/GridTableViewViews.swift` | 轻微扩展 | `TableRayGridCellView` 支持可选右侧弱灰 `↕` 指示符（`setPickerChevronVisible`）及原位 `NSComboBox` 托管（`beginComboBoxEdit`），不回归 `ADR-0009` 性能 |
| `SqlEditor/ReadOnlySqlCodeView.swift` | **新增** | 复用 `SqlEditorContainerNSView` + `SqlLineNumberGutterView` + `BackgroundSqlHighlighter` 的通用只读 SQL 代码画布（左上对齐、全高行号、双引擎高亮、`⌘F` FindBar、自动换行） |
| `SchemaDesigner/TableDdlPopoverView.swift` | **新增（替代全页 `TableDdlReadonlyView`）** | 锚定在底栏 `DDL` 按钮上的原生 `.popover(arrowEdge: .top)` 气泡（内置 `ReadOnlySqlCodeView` + 32pt 紧凑操作与表元信息底栏，点击外部或 `Esc` 即关） |
| `SchemaDesigner/TableDdlPreviewDrawer.swift` | **重构** | 对齐 `TableChangePreviewDrawer`（7pt 拖拽柄 + 28pt 单层顶栏 + 底部脚注）；右侧接入 `ReadOnlySqlCodeView` 消灭居中与黑白文本；左侧步骤支持点击定位与单步撤销 |
| `SchemaDesigner/StructureGridRepresentable.swift` + `+Coordinator.swift` + `+Editing.swift` | **新增** | AppKit `NSTableView` `结构` 网格（全高斑马纹、1px 竖线、可调列宽、零 `操作` 列、格级内联编辑、原位 `NSComboBox`、原生 `NSMenu` 下拉、右键菜单、单元格提交粒度撤销） |
| `SchemaDesigner/IndexGridRepresentable.swift` + `+Coordinator.swift` + `+Editing.swift` | **新增** | AppKit `NSTableView` `索引` 网格（全高斑马纹、零 `操作` 列、单元格锚定 `IndexColumnsPickerPopover`、支持已有非主键索引本地修改） |
| `SchemaDesigner/IndexColumnsPickerPopover.swift` | **抽离** | 从 `TableIndexDraftRow.swift` 独立，供新建/修改索引共用 |
| `SchemaDesigner/TableStructureGridView.swift` & `TableIndexGridView.swift` | **重构** | 精简为纯壳层：承载按需折叠过滤条（`⌘F`）+ 对应 AppKit 网格，移除 `TableSchemaHeaderBar` 与重复侧栏 |
| `Workspace/TableFooterButtonComponents.swift` | **新增** | 统一 20pt 扁平语义胶囊按钮组件，供 `数据 / 结构 / 索引` 底栏共用 |
| `Workspace/TableBottomFooterView.swift` & `TableSchemaFooterActions.swift` | **重构** | 分段器收敛为 `[ 数据 | 结构 | 索引 ]` + 独立 `[ DDL ]` 气泡按钮；统一 `+ 新增* / −`、左侧 `draftSummaryPill`、多变更放弃确认气泡与右侧工具钮 |
| `Workspace/ConnectedWorkspaceView.swift` & `+M3Sheets.swift` & `Services/TabDocumentModels.swift` & `ConnectedWorkspaceController*.swift` | **修复** | 落地缺陷 **A1–A5、A8–A10**：唯一窗口级检查器路由、`⌘F / ⌘R / ⌘⇧N / Esc` 路由、关闭保护区分 `SchemaDraft` 与「返回审查」直达 DDL 抽屉、独立过滤词与撤销粒度修复 |
| `Workspace/TableStructureReadonlyView.swift`、`SchemaDesigner/TableStructureDraftRows.swift`、`TableIndexDraftRow.swift`、`TableDdlReadonlyView.swift`、`TableSchemaHeaderBar.swift` | **清理** | 迁移完成后彻底移除旧 SwiftUI 整行表单与废弃占位文件（`TableSchemaInspectorView` 抽至独立文件挂入窗口级检查器） |

---

## 8. 分阶段实施与验收路线

建议拆为 **3 个可独立编译、自测与截图对比的阶段**，每阶段结束运行 `./scripts/check.sh`（涉及引擎与双库时加跑 `./scripts/test-dbs.sh`）：

### 阶段 1：文档同步 + 引擎 DDL 精度修复 + DDL 气泡 / 预览抽屉 / 底栏风格统一
- 同步 `DESIGN.md` / `blueprint.md` / `schema-designer-design.md`；
- 修复 Rust **A6 / A7** 并补充双引擎单测；
- 新增 `ReadOnlySqlCodeView.swift` 与 `TableDdlPopoverView.swift`，重做 `TableDdlPreviewDrawer.swift` 与底栏统一扁平按钮（`[ 数据 | 结构 | 索引 ] [ DDL ]`）；
- 修复 **A1 / A2 / A3 / A5 / A8 / A9 / A10** 等跨视图控制器与快捷键链路。
- **验收要点**：点击底栏 `DDL` 弹出左上对齐、全高行号、语法高亮气泡，点击外部即关；底部 DDL 预览抽屉不再居中、语法高亮清晰、支持单步定位与撤销；四项快捷键与关闭保护全部准确。

### 阶段 2：`结构` 视图迁移至 AppKit `NSTableView`
- 实现 `StructureGridRepresentable` 全套文件，彻底移除 `操作` 列与整行表单；
- 实现格级原位 `NSTextField`、`NSComboBox`、原生 `NSMenu` 与单元格提交粒度撤销（修复 **A4**）；
- 补齐 `TableSchemaDraftState` 与格级编辑 Swift 单元测试。
- **验收要点**：`数据 ↔ 结构` 切换时表头 Y 轴完全对齐、全高斑马纹与竖线 100% 同构；单击选格不撑行，双击/`Enter`/`Tab`/打字流畅；类型下拉精确贴合当前单元格下方且等宽。

### 阶段 3：`索引` 视图迁移至 AppKit `NSTableView` + 清理与双库视觉回归
- 实现 `IndexGridRepresentable` 与单元格锚定 `IndexColumnsPickerPopover`，移除 `操作` 列并支持已有非主键索引编辑；
- 清理全部旧文件（含 `TableStructureReadonlyView.swift`）；
- 在 `1440×900`、`1280×800`、`1024×700` 与浅色/深色/高对比度外观下完成 MySQL 8.4 + PostgreSQL 17 实机视觉与交互回归。
- **验收要点**：`数据 / 结构 / 索引` 三表视觉与交互高度自洽，DDL 气泡随看随关，`./scripts/check.sh` 与 `./scripts/test-dbs.sh` 全绿。
