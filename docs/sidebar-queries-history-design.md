# TableRay 左侧栏（分段导航 · 查询收藏 · 查询历史）完整设计方案

> 统一修复侧栏点击热区 · 将「查询」升级为「收藏查询 + 已打开标签 + 最近本地文件」三段式 SQL 资产中心 · 补全「历史」检索/分组/安全复用/清理闭环 · 严格遵守 `SafetyProfile` 门控与不自动重放铁律

| 元信息 | 内容 |
|---|---|
| **文档路径** | `docs/sidebar-queries-history-design.md` |
| **编制日期** | `2026-12-27` |
| **适用阶段** | `M2.5 / M3（工作区侧栏完整功能闭环）` |
| **上游权威** | [blueprint.md](../blueprint.md) · [DESIGN.md](../DESIGN.md) · [GLOSSARY.md](../GLOSSARY.md) · [dev-landing.md](../dev-landing.md) |
| **关联文档** | [workspace-ui-redesign.md](workspace-ui-redesign.md) · [ADR-0002](adr/0002-verification-item-gating.md) · [ADR-0004](adr/0004-thin-xcodeproj-with-local-swiftpm-app-package.md) |
| **文档定位** | 产品与工程详细设计方案（评审通过后再按权威顺序同步上游文档并实施代码） |

---

## 1. 背景与现状问题诊断

当前工作区左侧栏位于 [`WorkspaceSidebarView.swift`](../apps/macos/Packages/TableRayApp/Sources/TableRayApp/Workspace/WorkspaceSidebarView.swift)，包含 `对象 / 查询 / 历史` 三个分段，实机使用中存在三类核心问题：

| # | 现状问题 | 代码根因 | 影响 |
|---|---|---|---|
| **1** | **顶部 `对象 / 查询 / 历史` 只有点到文字才能切换** | `segmentBar` 中 3 个 `Button` 使用 `.buttonStyle(.plain)` 且未选中项背景为 `Color.clear`，未对整块标签区域施加 `.contentShape(...)` | macOS SwiftUI 对透明区域的 `.plain` 按钮不做命中测试，导致点击空白槽位无响应 |
| **2** | **左侧「查询」列表无法点击空白区域切换，且功能与顶部标签栏高度重复** | ① `queryTabRow` 同样缺失 `.contentShape(Rectangle())`；② 当前仅镜像 `controller.sqlTabs`（已打开的 SQL 标签），缺少**持久化收藏查询**与**最近本地 `.sql` 文件**管理 | 标签少时形同虚设，无法沉淀高频 SQL 资产 |
| **3** | **左侧「历史」列表仅能扁平罗列与盲目新开标签** | ① 无搜索、无状态/库筛选、无时间分组；② 卡片缺失执行时间、行数与错误摘要；③ 单击即新建 SQL 标签，无法先预览完整 SQL 或插入到当前编辑器；④ 缺少单条删除、批量清空与「一键转收藏」闭环 | 历史记录稍多即难以定位，且连点易产生大量冗余标签 |

---

## 2. 总体架构与硬护栏约束

本方案严格继承 TableRay 全局硬护栏（[AGENTS.md](../AGENTS.md)、[blueprint.md](../blueprint.md)、[GLOSSARY.md](../GLOSSARY.md)）：

1. **绝不自动执行 / 绝不自动重放**：
   - 点击任何**收藏查询**、**最近本地文件**或**历史记录**，最多只负责「聚焦已有标签 / 打开或填充到 SQL 编辑器」，**绝对不会自动向数据库发送执行请求**。
   - 断线产生库级 `VerificationItem` 的历史条目只展示核验指引，严禁提供「一键重试」。
2. **保存与提交严格分离（`⌘S` 铁律）**：
   - `⌘S` 永远只作用于本地介质（写入本地 `.sql` 文件，或更新本地 SQLite 中已关联的收藏查询正文），严禁向数据库发送写入或提交事务。
3. **`SafetyProfile` 安全护栏门控**：
   - **查询历史（`query_history`）**：保持铁律——仅 `Standard` 档位自动落盘；`Protected` 与 `ReadOnlyGuard` 默认**绝不写入本地 SQLite**，侧栏明确提示原因。
   - **收藏查询（`saved_queries`）**：属于用户**主动、显式**保存的可复用 SQL 资产，允许在任意档位手动创建与查看；但受保护/只读连接打开收藏时同样绝不自动执行，且导出无密码连接清单时默认不包含收藏 SQL。
4. **核心引擎唯一写入口与向后兼容**：
   - 新增持久化表通过 `V002` SQLite 迁移由 Rust 核心引擎统一管理（`V001__init.sql` 保持不可变；升级前自动备份；旧版程序拒绝写入新格式）。
   - 本地 `.sql` 文件仅在 SQLite 中存储路径引用与元数据，不把磁盘文件内容重复塞入数据库。
5. **全链路术语与上下文绑定**：
   - 收藏与历史条目均绑定 `connection_id` 与可选 `database_name` / `schema_name`（PostgreSQL），切换环境或库时绝不静默误用到错误目标库。

---

## 3. 左侧分段栏（`对象 / 查询 / 历史`）交互与热区修复

### 3.1 点击热区统一规范

- **分段栏（`segmentBar`）**：
  - 外层容器增加轻量凹槽底色（`SemanticTokens.controlBackground`，圆角 `7 pt`，内边距 `2 pt`），让 3 个分段的可点击边界在视觉上清晰可辨；
  - 每个分段 `Button` 内部 `Text` 显式撑满 `.frame(maxWidth: .infinity, maxHeight: .infinity)`，在 `.background(...)` 之后、`.buttonStyle(.plain)` 之前统一追加 **`.contentShape(RoundedRectangle(cornerRadius: 6))`**；
  - 增加悬停态反馈：鼠标移入未选中分段时，显示极淡的 `SemanticTokens.subtleSurface` 高亮，强化可点击感知。
- **侧栏全部列表行统一基线**：
  - 凡侧栏内使用 `.buttonStyle(.plain)` 或 `.onTapGesture` 的列表行（`queryTabRow`、`savedQueryRow`、`recentFileRow`、`historyRow`、`sectionHeader`），**强制要求**：
    1. 容器 `.frame(maxWidth: .infinity, alignment: .leading)`；
    2. 显式 `.contentShape(Rectangle())`；
    3. 统一悬停反馈（未选中态 hover 显示 `SemanticTokens.subtleSurface`）。
- **键盘快捷切换**：
  - 支持在侧栏可见时通过菜单与快捷键切换分段（建议 `⌃⌘1` 对象、`⌃⌘2` 查询、`⌃⌘3` 历史，避免与系统/标签切换 `⌘1–9` 冲突），并支持 VoiceOver 朗读当前分段选中状态（`.accessibilityAddTraits(isSelected ? .isSelected : [])`）。

---

## 4. 左侧「查询」列表完整设计（SQL 资产与会话中心）

### 4.1 信息架构与线框图

将「查询」分段升级为 **顶部搜索过滤 + 三段可折叠分组 + 底部轻量操作栏**：

```text
+--------------------------------------+
|  对象     [ 查询 ]     历史          |
+--------------------------------------+
| 🔍 过滤查询与收藏…              [≡]  |  ← 按标题 / SQL 摘要 / 库名过滤；[≡] 可切换「仅当前库」
+--------------------------------------+
| ▾ 收藏查询 (3)                   [+] |  ← 本机 SQLite 持久化，支持置顶与按连接归属
|   ★ 订单状态日汇总                📌 |
|     yantoo · SELECT status, COUNT…   |
|   ★ 近 7 天失败任务排查              |
|     yantoo · SELECT id, err_msg…     |
|   ★ 通用：查看表体积 (MySQL)         |
|     通用 · SELECT table_name…        |
|                                      |
| ▾ 已打开 (4)                         |  ← 当前窗口已打开的 SQL 标签（同步顶部标签栏）
|   📄 test.sql                        |
|      yantoo                          |
|   >_ 查询 4 •                        |  ← 蓝点 = 未保存修改
|      yantoo                          |
|   >_ 查询 5                       🟠 |  ← 橙点 = 活动事务（红点 = 中止事务）
|      yantoo                          |
|   >_ 查询 6                 ◄ 激活   |
|      yantoo                          |
|                                      |
| ▸ 最近本地文件 (2)                   |  ← 本机持久化路径引用，默认有记录时展示最近 10 条
|   📄 backfill_orders.sql             |
|      ~/Scripts/sql/                  |
|   📄 inspect_locks.sql               |
|      ~/Desktop/                      |
+--------------------------------------+
| [+] [⟳]           3 收藏 · 4 已打开  |
+--------------------------------------+
```

### 4.2 三个分组的职责与数据边界

| 分组 | 数据来源与持久化 | 归属作用域 | 排序规则 |
|---|---|---|---|
| **1. 收藏查询** | 核心引擎 SQLite `saved_queries` 表（持久化） | 支持两种范围：<br>① **当前连接专属**（默认，绑定 `connection_id`）<br>② **同方言通用**（`connection_id = NULL` + 匹配当前连接 `dialect`） | `is_pinned DESC`, `updated_at DESC` |
| **2. 已打开** | 内存态 `controller.sqlTabs`（与顶部标签栏实时双向同步） | 仅当前工作窗口 | 与顶部标签栏顺序一致 |
| **3. 最近本地文件** | 核心引擎 SQLite `recent_sql_files` 表（仅存路径引用与元数据） | 绑定 `connection_id`（优先展示当前连接打开过的本地 `.sql` 文件） | `last_opened_at DESC`，默认上限 10 条 |

### 4.3 核心交互：点击不同条目后会产生什么效果？

这是本模块最关键的交互契约——遵循**「零重复开标签 + 零自动执行 + 上下文安全对齐」**：

#### A. 点击「收藏查询」条目

| 触发方式 | 精确效果 | 边界与防呆处理 |
|---|---|---|
| **单击整行** | 1. 检查当前窗口是否已有 `linkedSavedQueryId == item.savedQueryId` 的已打开 SQL 标签；<br>2. **若已打开**：直接聚焦并切换到该标签（绝不重复打开多个相同标签）；<br>3. **若未打开**：新建一个独立 SQL 标签（独立 `Query` 会话），标题为收藏标题，载入 `sql_text`，记录 `linkedSavedQueryId`，并尝试绑定收藏记录的 `database_name` / `schema_name`；<br>4. 更新该收藏的 `last_opened_at`；<br>5. **绝不自动执行 SQL**，光标停留在编辑器内等待用户确认后按 `⌘Return` 运行。 | - 若收藏的 `database_name` 在当前连接中不存在或无权访问：自动回退到当前活跃库，并在编辑器状态条显示温和提示：`收藏原目标库 <db> 不可用，已使用当前库 <activeDb>`。<br>- 若为「同方言通用收藏」（无固定库名）：直接绑定当前活跃库（PG 含当前默认 Schema）。 |
| **右键菜单** | - `打开 / 聚焦标签`<br>- `在新标签中打开副本`（打开一份不绑定原收藏 ID 的独立草稿，方便临时改写而不影响原收藏）<br>- `重命名 / 编辑属性…`（修改标题、目标库、作用域「仅当前连接 / 同方言通用」）<br>- `置顶` / `取消置顶`<br>- `复制 SQL`<br>- 分隔线<br>- `删除收藏…`（二次确认弹窗，默认聚焦「取消」） | 删除收藏时，若当前窗口已有该收藏对应的已打开标签：保留该标签继续编辑，仅解除 `linkedSavedQueryId` 关联并转为普通未保存草稿（不强制关标签、不丢代码）。 |

#### B. 点击「已打开」条目

| 触发方式 | 精确效果 | 边界与防呆处理 |
|---|---|---|
| **单击整行** | 立即调用 `controller.tabRegistry.selectTab(id: tabId)` 切换到该 SQL 标签，并同步高亮顶部标签栏与当前行。 | 若当前正处于表标签，同样立即切到该 SQL 标签。 |
| **悬停右侧 `×` 按钮** | 触发 `controller.requestCloseTab(id: tabId)`。 | 严格走 `CloseProtectionGuard`：存在未提交事务或未保存修改时弹出关闭保护确认弹窗。 |
| **右键菜单** | - `切换至此标签`<br>- `收藏此查询…`（已关联收藏时显示 `更新关联收藏` / `另存为新收藏`）<br>- `保存为本地 SQL… (⌘S)`<br>- `关闭标签 (⌘W)`<br>- `关闭其他标签` | — |

#### C. 点击「最近本地文件」条目

| 触发方式 | 精确效果 | 边界与防呆处理 |
|---|---|---|
| **单击整行** | 调用 `openSqlTabFromLocalFile(url:)`：<br>1. 若当前窗口已打开同路径文件（按 `standardizedFileURL` 比对）→ 直接聚焦已有标签；<br>2. 若未打开且文件存在 → 读取 UTF-8 内容，新建 SQL 标签并绑定当前活跃库，更新 `last_opened_at`；<br>3. **绝不自动执行 SQL**。 | 若磁盘文件已被移动、重命名或删除：<br>弹出清晰提示「找不到本地文件 `<path>`」，提供「从最近列表移除」与「取消」按钮（不静默吞错）。 |
| **右键菜单** | - `打开本地文件`<br>- `在访达中显示`（`NSWorkspace.shared.activateFileViewerSelecting`）<br>- `导入为收藏查询…`<br>- `从最近列表移除`<br>- `清空最近文件记录` | 「移除 / 清空」仅删除侧栏索引记录，**绝不删除磁盘上的 `.sql` 原文件**。 |

### 4.4 收藏创建、编辑与 `⌘S` 保存闭环

1. **创建收藏的 4 个入口**：
   - **SQL 编辑器底栏**：在「保存本地 SQL」旁新增 `★ 收藏` 按钮：
     - 未关联收藏时点击 → 弹出轻量 Popover（输入标题、选择目标库、勾选「仅当前连接 / 同方言通用」），确认即写入 `saved_queries` 并将当前标签绑定为 `linkedSavedQueryId`；
     - 已关联收藏且有未保存改动（`isDirty`）时 → 按钮显示实心星标 + 圆点，点击可选择「更新收藏 (`⌘S`)」或「另存为新收藏」。
   - **「历史」列表**：任意历史卡片的展开操作条 / 右键菜单 →「★ 收藏」；
   - **「查询」列表「已打开」分组**：右键 →「收藏此查询…」；
   - **「查询」列表分组头 `+` / 底栏 `+`**：新建空白 SQL 标签或直接新建收藏。
2. **`⌘S` 统一行为矩阵（严格只写本地，绝不写库）**：

| 当前 SQL 标签类型 | 按下 `⌘S` 行为 | 脏态判定（`isDirty`） |
|---|---|---|
| **普通临时标签**（无 `fileURL`、无 `linkedSavedQueryId`） | 弹出 `NSSavePanel` 保存为本地 `.sql` 文件 | `sqlText != savedDiskText` |
| **已绑定本地文件**（有 `fileURL`） | 直接静默写回该本地 `.sql` 文件 | `sqlText != savedDiskText` |
| **已绑定收藏查询**（有 `linkedSavedQueryId`，无 `fileURL`） | 直接将最新 `sqlText` 更新回本地 SQLite `saved_queries` 记录，更新 `updated_at` | `sqlText != savedBaselineText` |
| **同时绑定两者**（极少见：收藏后又另存为本地文件） | 以本地文件为准写回磁盘；菜单另提供「同步更新到收藏」 | 以本地文件基线为准 |

### 4.5 空态与底栏计数

- **全部为空时**（0 收藏、0 已打开、0 最近文件）：展示引导空态，提供「新建 SQL 标签 (`⌘T`)」「打开本地 SQL 文件 (`⌘O`)」两个主按钮。
- **搜索无匹配时**：展示「未找到匹配的查询或收藏」+「清除过滤」按钮。
- **底栏计数**：动态显示精简摘要，例如 `3 收藏 · 4 已打开`（筛选态下显示 `匹配 2 项`）。

---

## 5. 左侧「历史」列表完整功能设计

### 5.1 信息架构与线框图

将「历史」分段升级为 **安全护栏条（按需）+ 搜索/状态筛选栏 + 按日期分组的历史卡片流 + 单击内联展开预览 + 底部管理栏**：

```text
+--------------------------------------+
|  对象      查询     [ 历史 ]         |
+--------------------------------------+
| (仅 Protected / ReadOnlyGuard 显示)  |
| 🛡 受保护档位：查询历史默认不落盘     |
+--------------------------------------+
| 🔍 搜索历史 SQL…               [≡]   |  ← 筛选：当前连接/当前库 · 全部/成功/失败/待核实
+--------------------------------------+
| 今天                                 |
| +----------------------------------+ |
| | SELECT * FROM agent_attachment   | |
| | WHERE status = 'active' LIMIT 50 | |
| | ● yantoo · 19:05:12 · 14 ms · 26行| |
| +----------------------------------+ |
|                                      |
| +----------------------------------+ |  ← 单击选中后内联展开完整 SQL 与操作条
| | UPDATE orders SET status = ...   | |
| | WHERE id = 1002;                 | |
| | ✕ yantoo · 18:42:03 · 8 ms       | |
| | ▸ 错误：Duplicate entry '1002'…  | |
| |----------------------------------| |
| | [插入]  [新标签打开]  [复制] [★] | |
| +----------------------------------+ |
|                                      |
| 昨天                                 |
| +----------------------------------+ |
| | ALTER TABLE orders ADD COLUMN …  | |
| | ⚠ yantoo · 12-26 21:10 · 待核实  | |  ← 断线待核实记录（橙色警示，禁止自动重试）
| +----------------------------------+ |
+--------------------------------------+
| [⟳] [🗑]                   42 条记录 |
+--------------------------------------+
```

### 5.2 搜索、筛选与时间分组

1. **搜索框**：
   - 输入关键词（带 `200 ms` 防抖）调用引擎侧参数化检索（匹配 `sql_text` 与 `database_name`，不区分大小写）；
   - 严禁在 UI 主线程拉取数千条记录后做全量字符串扫描。
2. **筛选菜单（`[≡]`）**：
   - **作用范围**：`当前连接全部库`（默认） / `仅当前活跃库`；
   - **执行状态**：`全部状态`（默认） / `仅成功` / `仅失败或取消` / `断线待核实`；
   - 有非默认筛选激活时，筛选图标高亮显示，底栏同步标示 `匹配 M / N 条`。
3. **日期分组**：
   - 按本地日历时区将 `executed_at`（库内存储 UTC RFC 3339）自然分组为：`今天`、`昨天`、`最近 7 天`、`更早`；
   - 同组内按 `executed_at DESC` 倒序排列；列表底部支持「加载更多」（每次分页 100 条，单连接默认保留上限 1,000 条，超限时由引擎在写入新记录后自动裁剪最旧记录）。

### 5.3 单条历史卡片信息与三元状态规范

每条历史记录采用严格的信息层级与 `DESIGN.md §3.1` 三元状态表达（符号 + 文字/语义标签 + 系统语义色）：

| 执行状态 | 图标与语义色 | 卡片元信息展示 | 特殊约束 |
|---|---|---|---|
| **成功**（`ok` / `succeeded`） | `checkmark.circle.fill` · `successAccent` | 库名（PG 含 `schema`）· 时间 · 耗时（`14 ms`）· 行数（如 `26 行` / `影响 1 行`） | — |
| **失败 / 部分失败 / 已取消** | `xmark.circle.fill` · `dangerAccent` | 库名 · 时间 · 耗时 · 失败态下展开后展示单行 `error_summary` | 若为多结果集部分失败，如实标注「部分失败」 |
| **断线待核实**（`unknown_disconnected`） | `exclamationmark.triangle.fill` · `warningAccent` | 库名 · 时间 · 橙色徽标 `待核实`；卡片左侧叠加 `2 pt` 橙色警示边 | **绝不提供重试按钮**；展开条额外提供「查看待核实项」按钮跳转对应 `VerificationItem` |

### 5.4 点击与交互语义（防误开、防误跑、高频复用）

| 触发方式 | 精确效果 | 设计理由 |
|---|---|---|
| **单击卡片** | **切换选中并内联展开/收起**该条记录的完整 SQL（最多展示 12 行，超出可内部滚动）、完整错误信息（若有）以及底部 4 个紧凑操作按钮：<br>① **`插入`**（若当前活动标签为 SQL 标签，在编辑器光标处或末尾追加换行插入该 SQL；非 SQL 标签时置灰并带提示）<br>② **`新标签打开`**（新建独立 SQL 标签填入该 SQL，绑定原 `database_name`，**不自动执行**）<br>③ **`复制`**（无损复制完整 `sql_text` 到系统剪贴板）<br>④ **`★`**（一键弹出命名 Popover 转存至左侧「查询 → 收藏查询」） | 解决旧版「点一下就新开一个标签」的误触痛点；让用户先看清长 SQL 再决定复用方式 |
| **双击卡片** | 直接执行「**在新 SQL 标签中打开**」（绑定原 `database_name`，**绝不自动执行**）。 | 满足熟手高频双击快速复用的肌肉记忆 |
| **右键菜单** | - `在新 SQL 标签中打开`<br>- `插入到当前 SQL 标签`<br>- `复制完整 SQL`<br>- `收藏到查询列表…`<br>- 分隔线<br>- `删除此条历史` | 删除单条记录直接移除本地历史，不弹窗打断；仅「清空历史」需要二次确认 |
| **底栏清空按钮 (`🗑`)** | 弹出原生确认对话框：<br>标题：`清空「<连接名>」的本地查询历史？`<br>说明：`将永久删除本机保存的 N 条历史记录。此操作不影响数据库数据，也不会删除「查询」中的收藏查询。`<br>按钮：`取消`（默认聚焦） / `清空历史`（破坏性红字） | 防止误删排查线索，明确边界不让用户担心误删收藏或库数据 |

### 5.5 `Protected` / `ReadOnlyGuard` 安全护栏下的诚实呈现

严格遵守 `blueprint.md §4.1` 与验收用例 `T03.md`：
- 当 `profile.safetyProfile != .standard` 时，引擎侧 `record_query_history` **强制返回 `Ok(None)`，SQLite `query_history` 保持 0 写入**；
- 侧栏顶部常驻柔和提示条：`当前处于「受保护 / 只读护栏」档位，查询历史默认不写入本地磁盘`；
- 空态区直接说明该策略，不展示「暂无记录，快去执行」等误导性文案；底栏「清空历史」按钮自动禁用；
- 若用户此前将该连接从 `Standard` 切换为 `Protected`，历史列表中已有的旧记录仍可查看与手动清空，但不会新增任何落盘记录。

---

## 6. 数据模型与接口契约设计

### 6.1 SQLite 增量迁移方案（`V002__sidebar_queries_and_history_enrichment.sql`）

严格遵循 `blueprint.md §10`：`V001__init.sql` 不可变更；新增 `V002` 迁移，由引擎在启动迁移前自动备份 `tableray.sqlite`。

```sql
-- V002: Persistent saved queries, recent local SQL file references, and richer query history metadata.

CREATE TABLE IF NOT EXISTS saved_queries (
    saved_query_id   TEXT PRIMARY KEY,               -- 前缀 ULID: sq_<ULID>
    connection_id    TEXT,                           -- NULL 表示同方言通用收藏；非空绑定特定连接配置
    dialect          TEXT NOT NULL CHECK (dialect IN ('mysql84', 'postgres17', 'any')),
    title            TEXT NOT NULL,
    database_name    TEXT,                           -- 可选推荐目标库
    schema_name      TEXT,                           -- 可选推荐 PG search_path
    sql_text         TEXT NOT NULL,
    folder_name      TEXT NOT NULL DEFAULT '',       -- 预留轻量分组字段
    is_pinned        INTEGER NOT NULL DEFAULT 0,
    created_at       TEXT NOT NULL,
    updated_at       TEXT NOT NULL,
    last_opened_at   TEXT,
    FOREIGN KEY (connection_id) REFERENCES connection_profiles(connection_id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_saved_queries_conn_pin
    ON saved_queries(connection_id, is_pinned DESC, updated_at DESC);

CREATE TABLE IF NOT EXISTS recent_sql_files (
    recent_file_id   TEXT PRIMARY KEY,               -- 前缀 ULID: rsql_<ULID>
    connection_id    TEXT NOT NULL,
    file_path        TEXT NOT NULL,                  -- 标准化本地路径引用（不存正文）
    display_name     TEXT NOT NULL,
    last_opened_at   TEXT NOT NULL,
    UNIQUE(connection_id, file_path),
    FOREIGN KEY (connection_id) REFERENCES connection_profiles(connection_id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_recent_sql_files_conn_time
    ON recent_sql_files(connection_id, last_opened_at DESC);

-- 向后兼容扩展 query_history（均为可空列，旧记录自动为 NULL）
ALTER TABLE query_history ADD COLUMN schema_name TEXT;
ALTER TABLE query_history ADD COLUMN row_count INTEGER;
ALTER TABLE query_history ADD COLUMN error_summary TEXT;
ALTER TABLE query_history ADD COLUMN verification_id TEXT;
```

> **连接删除级联**：当用户在连接中心删除某条 `ConnectionProfile` 时，`ON DELETE CASCADE` 自动清理该连接专属的 `saved_queries` 与 `recent_sql_files`；同方言通用收藏（`connection_id IS NULL`）不受影响。

### 6.2 核心引擎与 UniFFI 新增契约

遵循 `docs/agents/rust-engine.md`，先更新 Rust `domain` → `runtime::storage` → `ffi` 契约，再同步 Swift 桥接层：

| 领域 | 接口名 | 参数摘要 | 返回值 | 关键约束 |
|---|---|---|---|---|
| **收藏查询** | `list_saved_queries` | `connection_id`, `dialect`, `search_text?`, `database_filter?` | `[SavedQueryEntry]` | 返回当前连接专属 + 同方言通用收藏，按 `is_pinned DESC, updated_at DESC` 排序 |
| | `upsert_saved_query` | `SavedQueryDraft`（含可选 `saved_query_id`） | `SavedQueryEntry` | 新建生成 `sq_<ULID>`，更新刷新 `updated_at`；校验标题非空 |
| | `touch_saved_query_opened` | `saved_query_id` | `()` | 打开收藏时更新 `last_opened_at` |
| | `delete_saved_query` | `saved_query_id` | `()` | 幂等删除 |
| **最近文件** | `list_recent_sql_files` | `connection_id`, `limit` | `[RecentSqlFileEntry]` | 默认上限 10 条，按 `last_opened_at DESC` |
| | `record_recent_sql_file` | `connection_id`, `file_path`, `display_name` | `RecentSqlFileEntry` | `UPSERT` 去重刷新时间，超出上限自动裁剪最旧引用 |
| | `remove_recent_sql_file` | `recent_file_id` | `()` | 仅删引用，绝不碰磁盘原文件 |
| | `clear_recent_sql_files` | `connection_id` | `()` | 仅清引用 |
| **查询历史** | `search_query_history` | `connection_id`, `database_filter?`, `status_filter?`, `search_text?`, `limit`, `offset` | `QueryHistoryPage { entries, total_count, has_more }` | 服务端参数化查询与分页，替代无筛选的 `list_query_history` |
| | `delete_query_history_entry` | `history_id` | `()` | 删除单条历史 |
| | `clear_query_history` | `connection_id` | `UInt64`（删除条数） | 仅删除该连接历史，不影响其他连接与 `saved_queries` |

### 6.3 macOS 端状态模型增量（`SqlTabDocumentState` & `ConnectedWorkspaceController`）

在 [`TabDocumentModels.swift`](../apps/macos/Packages/TableRayApp/Sources/TableRayApp/Services/TabDocumentModels.swift) 的 `SqlTabDocumentState` 中增量扩展：
- `public var linkedSavedQueryId: String?`（标识当前标签是否关联某条持久化收藏）
- `public var savedBaselineText: String`（替代原 `savedDiskText`，统一覆盖「磁盘文件基线」与「收藏查询基线」，用于精准驱动 `isDirty`）

在 `ConnectedWorkspaceController` 中增量扩展：
- `savedQueries: [AppSavedQueryEntry]` 与 `recentSqlFiles: [AppRecentSqlFileEntry]`
- `openSavedQuery(_ entry: AppSavedQueryEntry, forceNewCopy: Bool = false) async`
- `saveCurrentSqlAsFavorite(...)` / `updateLinkedFavorite(tabId:)`
- `insertSqlIntoActiveTab(_ sql: String)`
- `queryHistoryFilter: QueryHistoryFilter`（关键词、仅当前库、状态过滤、分页游标）与防抖检索

---

## 7. 上游文档同步清单（实施前必做）

依据 [AGENTS.md](../AGENTS.md) 文档权威顺序（`blueprint.md > DESIGN.md > dev-landing.md > plan-*.md > code`），本方案评审确认后，正式编码前须同步以下上游文档：

1. **[blueprint.md](../blueprint.md)**：
   - `§10 数据模型`：补充 `saved_queries`、`recent_sql_files` 两张表及 `query_history` 增量列说明；
   - `§11 接口一览`：在「工作区与历史」补充收藏查询、最近文件与历史检索/清理契约。
2. **[DESIGN.md](../DESIGN.md)**：
   - `§4.1 区域分工`：明确左侧栏三段分工（`对象 / 查询 / 历史`）及「查询」收藏资产与「历史」按 `SafetyProfile` 门控的呈现边界。
3. **[docs/workspace-ui-redesign.md](workspace-ui-redesign.md)**：
   - `§4.3 三段式原生侧栏`：链接本详细设计文档，避免两份文档口径分叉。
4. **当前阶段计划文档（`docs/plan-m2.md` / `docs/plan-m3.md`）**：
   - 登记对应开发卡与验收证据。

---

## 8. 分阶段落地与验收标准

### 8.1 建议拆分为 3 个独立提交（原子可回滚）

1. **Commit 1：`fix(macos): expand sidebar segment and row hit targets with hover feedback`**
   - 修复 `WorkspaceSidebarView` 顶部 `segmentBar` 整块热区、`queryTabRow` 整行热区与悬停高亮；补充 UI 回归单测。
2. **Commit 2：`feat(engine): add V002 migration and FFI for saved queries, recent sql files, and history search`**
   - 新增 `V002` SQLite 迁移、备份/降级拒写单测、`saved_queries` / `recent_sql_files` / `query_history` 检索与清理引擎实现及 UniFFI 绑定更新；验证 `Protected` / `ReadOnlyGuard` 历史零落盘铁律不回归。
3. **Commit 3：`feat(macos): implement sidebar Queries (favorites + open + recent) and rich History panel`**
   - 落地「查询」三段式面板、收藏创建/更新/绑定 `⌘S` 闭环、「历史」搜索/筛选/日期分组/单击内联展开/插入/收藏/清空闭环；同步全量跑 `./scripts/check.sh`。

### 8.2 核心验收清单

- [ ] **热区验收**：点击左侧 `对象 / 查询 / 历史` 三个分段任意空白边缘（非文字区域）100% 可切换；点击「查询」列表未选中行任意空白处 100% 可切换/打开。
- [ ] **收藏持久化闭环**：新建收藏 → 关闭窗口并重启应用 → 再次打开同连接工作窗口，收藏仍在；单击收藏打开绑定标签，再次单击聚焦已有标签不重复开；修改后按 `⌘S` 更新本地收藏且不触发数据库执行。
- [ ] **跨库/删文件防呆**：收藏指向已删除/无权库时温和降级到当前活跃库并提示；最近本地 `.sql` 文件被磁盘删除后点击弹出明确提示并支持移除记录。
- [ ] **历史完整闭环**：搜索防抖过滤、状态/库筛选、今天/昨天分组、单击展开完整 SQL、一键插入/新标签打开/复制/转收藏、单条删除与带二次确认的清空历史全部正常。
- [ ] **安全红线验证**：`Protected` 与 `ReadOnlyGuard` 下执行 SQL 后 `query_history` 保持 0 条新增；断线待核实历史条目不出现「重试」按钮；菜单栏无任何库名/SQL 泄露；浅色/深色/提高对比度/VoiceOver/窄窗 `1024 × 700` 均正常呈现。
