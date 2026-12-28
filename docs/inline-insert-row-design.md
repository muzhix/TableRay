# TableRay 表内原位新增行与快速编辑调整方案

> 消除割裂的底部「待新增行」托盘 · 将新增行原生融入主数据网格 · 引入原位单元格编辑与流畅键盘流 · 修复非空列默认值语义

| 元信息 | 内容 |
|---|---|
| **文档路径** | `docs/inline-insert-row-design.md` |
| **编制日期** | `2026-12-28` |
| **适用阶段** | `M3.5（M3 受控编辑体验精修）` |
| **上游权威** | [blueprint.md](../blueprint.md) · [DESIGN.md](../DESIGN.md) · [GLOSSARY.md](../GLOSSARY.md) · [dev-landing.md](../dev-landing.md) |
| **关联设计** | [workspace-ui-redesign.md](workspace-ui-redesign.md) · [ADR-0001](adr/0001-row-level-loaded-column-conflict-verification.md) · [ADR-0009](adr/0009-nstableview-wide-grid-performance.md) |
| **文档定位** | 内部设计评审与工程落地方案（遵循 `DESIGN.md §1`，竞品对标仅用于内部评审，产品对外文案与代码中不出现任何竞品名称） |

---

## 1. 背景与现状痛点诊断

当前 M3 已打通完整的本地**编辑草稿（`EditDraft`）→ 行变更计划（`RowChangePlan`）→ 短事务提交与核验**安全链路，但在表内新增行的交互形态上仍采用独立的底部托盘（`TableStagedInsertedRowsTray`），实机使用存在 5 个核心痛点：

1. **视觉与空间割裂，无法纵向对照已有数据**：
   - 新增行被放在主 `NSTableView` 下方的横向滚动条带中，以 `ins_D87D2199` + 按钮组（`col=val`）平铺展示；
   - 列位置与主表头完全不对齐，用户录入 `order_no`、`amount`、`created_at` 时无法直接参照上方已有行的格式与宽度；
   - 新增多行时托盘纵向膨胀，挤压主表可视区域。
2. **录入链路过重，缺少原位编辑与键盘流**：
   - 点击字段只能弹出 500 pt 模态弹窗（`CellEditSheet`），填完一格再点「暂存修改」关闭弹窗；
   - 新增一条 7 字段记录需重复「点击 → 弹窗 → 输入 → 点按钮关闭」7 次，无法使用 `Tab` / `Shift+Tab` 连续跨列录入，效率显著低于主流桌面数据库客户端。
3. **非空无默认列的初始值语义错误**：
   - 现有 `TableEditDraft.appendInsertedRow` 对非自增、无默认值且 `NOT NULL` 的列一律初始化为 `.emptyString`（空字符串）；
   - 导致数值/主键/时间列出现 `id=空字符串`、`amount=空字符串`、`created_at=空字符串` 等反直觉哨兵，既误导用户（与真正字符串空串混淆），又容易在提交阶段触发类型转换失败。
4. **空表（0 行）场景无法在网格中新增行**：
   - `PaginatedTableTabView.gridBody` 在 `displayState == .empty` 时完全隐藏 `GridTableViewRepresentable` 并替换为 `StateBannerView`；
   - 当用户对空表点击 `+ 新增行` 时，主网格依然不可见，无法呈现表内新增行。
5. **与整行检查器、复制行、粘贴等能力脱节**：
   - 新增行无法被网格选中，因此按 `Space` 无法在右侧 `RowInspectorView` 查看宽表（200 列）全字段；
   - 缺少开发/DBA 高频使用的「复制当前行为新行（Duplicate Row）」快捷能力。

---

## 2. 业界最佳实践对标与 TableRay 决策

综合桌面数据库客户端（TablePlus、Navicat、DataGrip、Sequel Ace）的表内新增行成熟范式，结合 TableRay 的安全护栏与 `TypedValue` 零精度丢失契约，确立以下设计决策：

### 2.1 业界共性最佳实践拆解

| 维度 | TablePlus | Navicat | DataGrip | TableRay 吸收与融合方案 |
|---|---|---|---|---|
| **呈现位置** | 直接追加在主网格最后一行下方，绿色/选中高亮 | 直接追加在主网格底部，带 `*` / `+` 行标 | 插入在当前行下方或表尾，绿色 `+` 行标 | **原生融入主 `NSTableView` 末尾**（紧跟当前页数据行之后），彻底移除底部 `TableStagedInsertedRowsTray` |
| **初始占位值** | 优先展示弱灰 `DEFAULT` / `NULL`，绝不把数字列填成空串 | 可空显示 `<null>`，有默认显示默认或留空 | 区分 `<generated>` / `<default>` / `<null>` | 精确区分 4 种初始态：`DEFAULT`（自增/生成/有默认）、`NULL`（可空无默认）、`必填` 弱占位（非空无默认未填态）、已填 `TypedValue` |
| **编辑方式** | 单击聚焦、双击/回车/直接键入原位编辑，`Tab` 移下格；长文本弹窗 | 原位文本编辑 + 单元格右侧 `...` 展开完整编辑器 | 原位编辑 + 快捷键展开弹窗编辑器 | **双层编辑体系**：单行常规类型支持网格内**原位编辑**（`Tab` / `Shift+Tab` / `↵` / `Esc`）；多行文本/JSON/长值/精准哨兵一键升级至 `CellEditSheet` 或右侧检查器 |
| **新增后焦点** | 自动滚入视野并聚焦新行首个可编辑列 | 自动滚到底部并聚焦第一列 | 自动滚入视野并进入首列编辑 | 自动滚动使新行居中/可见，**智能跳过生成列与自增主键**，直接聚焦首个需填写的可见列 |
| **多行与复用** | 支持连续 `+ 行`、右键 Duplicate Row | 支持底部 `+` / `↓` 键续增、复制行 | 支持 `⌘D` Duplicate Row | 支持连续 `+ 新增行`（`⌘⇧N` 或底栏 `+ 新增行`）及右键「**复制为新行**」（自动将自增/生成列重置为 `DEFAULT`） |
| **提交语义** | 本地暂存绿色高亮，`⌘S` 直接提交库 | 切换行或点底栏 `✓` 立即写入库 | 需显式 Submit 提交 | **严格坚持 TableRay 硬护栏**：新增行只驻留本地 `EditDraft`，绝不随切行或 `⌘S` 隐式写入；必须经「审查变更 (`⌘⇧P`)」并带环境确认提交 |

### 2.2 明确舍弃的竞品行为

- **舍弃「切行自动提交（Navicat 模式）」与「`⌘S` 提交数据库（TablePlus 模式）」**：违反 TableRay 全局硬护栏（`blueprint.md` / `DESIGN.md §6.1`）。本地暂存必须可随时撤销、可批量审查后再写库。
- **舍弃「纯色高亮表达新增行」**：违反 `DESIGN.md §3.1` 三元表达规则。新增行必须同时具备：**行号列 `+` 符号 + 浅绿语义底色 + 顶部草稿汇总文字（如 `新增 2 行`）**。
- **舍弃「原位编辑直接修改截断文本」**：对 `Unloaded`、二进制 `BLOB`、未知方言类型仍严格保持只读或需显式拉全值后在 `CellEditSheet` 中编辑，绝不由格式化显示文本反推写入值。

---

## 3. 目标交互架构与视觉规范

### 3.1 表文档视图线框图

移除底部独立托盘后，主网格纵向空间完全释放，新增行与已有行严格列对齐：

```text
+---------------------------------------------------------------------------------------------------+
| ✎ 已暂存：新增 2 行 · 修改 1 行（9 字段），尚未写入     [+ 新增行] [撤销 ⌘Z] [放弃全部] [审查变更 ⌘⇧P] |
+----+------------------+------------------+-------------------+-----------+------------------------+
| #  |        id        |     order_no     |      amount       |  status   |     customer_note      |
+----+------------------+------------------+-------------------+-----------+------------------------+
|  1 |             1003 | DEV-2026-0003    | 999999999999.9999 | cancelled | NULL                   |
|  2 | 9007199254740993 | DEV-2026-0001    |       1288.500000 | pending   | 开发环境样本 · 中文备注 |
|  3 | 1844674407370955 | DEV-2026-0002    |          0.000000 | paid      | 空字符串               |
+----+------------------+------------------+-------------------+-----------+------------------------+
| +1 | DEFAULT          | [DEV-2026-0004_] | 必填              | pending   | NULL                   |  ◄ 浅绿底色 + 原位输入焦点框
| +2 | DEFAULT          | 必填             | 必填              | DEFAULT   | NULL                   |  ◄ 浅绿底色
+----+------------------+------------------+-------------------+-----------+------------------------+
| [数据 | 结构]   第 1–3 行 (已达末页) · +2 待新增 · 主键: id   [+ 新增行] [筛选] [列] [<] [>] [⟳]  |
+---------------------------------------------------------------------------------------------------+
```

### 3.2 统一网格行模型（`GridRowKind`）

在 `GridTableViewRepresentable` / `GridTableViewCoordinator` 中引入统一的只读行索引映射，使 `NSTableView` 将已有行与待新增行视作连续行集：

```swift
public enum GridRowKind: Equatable, Sendable {
    /// 已从数据库读取的基线行，关联 `rows[index]`
    case existing(Int)
    /// 本地内存中的待新增行，关联 `editDraft.insertedRows[index]`
    case inserted(Int)
}
```

- **总行数**：`totalRowCount = rows.count + (editDraft?.insertedRows.count ?? 0)`。
- **坐标映射（`O(1)`）**：
  - `row < rows.count` → `.existing(row)`；
  - `row >= rows.count` → `.inserted(row - rows.count)`。
- **行号沟槽（Row Number Gutter）呈现**：
  - 已有正常行：`1`、`2`、`3`（弱灰等宽右对齐）；
  - 已有标记删除行：`− 2`（浅红底色 + 红色 `−`）；
  - 已有冲突行：`! 2`（浅橙红底色 + 橙红 `!`）；
  - **待新增行**：`+ 1`、`+ 2`（浅绿底色 `systemGreen 0.14` + 绿色 `+`，宽表或大偏移量下仍一目了然是本地新行而非数据库真实行号）。
- **视觉分隔**：
  - 第一条待新增行（`row == rows.count` 且 `rows.count > 0`）顶部绘制一条 `1 pt` 柔和绿色分隔线（`systemGreen.withAlphaComponent(0.35)`），清晰划开「已落库数据」与「本地待新增草稿」的边界。
  - 待新增行整行背景铺设极轻浅绿底色（`systemGreen.withAlphaComponent(0.08)`），已手动修改过的单元格略微加深（`0.16`）并可保持整洁无多余前缀符号（因为行号列已有 `+` 且整行已标绿，避免每格前缀 `+ ` 造成数字列错位与视觉噪声）。

### 3.3 空表（0 行）与新增行联动

当表为空（`rows.isEmpty`）时：
- 若 `editDraft.insertedRows.isEmpty`：保持现有 `StateBannerView(.empty)`，但可在空态卡片中顺手提供主操作按钮 **`+ 新增第一行`**（仅当 `editCapability?.editable == true` 时显示）；
- 一旦 `!editDraft.insertedRows.isEmpty`：`gridBody` **立即切换为渲染 `GridTableViewRepresentable`**，完整展示表头与表内新增行，不再被空态横幅遮挡。

### 3.4 新增行触发入口与自动聚焦策略

保留低噪声、多入口的触发方式，统一收敛到同一个 `appendInsertRow()` 动作：
1. **底栏右侧 `+ 新增行` 按钮**（常态可用，仅在 `editable == true` 且处于「数据」子视图时展示）；
2. **顶部草稿条 `+ 新增行` 按钮**（已有暂存修改时顺手连续追加）；
3. **表内右键菜单**：「新增一行」与「复制当前行为新行」；
4. **快捷键**：`⌘⇧N`（在表数据视图激活时新增一行；不与系统新建窗口 `⌘N` 冲突）。

**新增后自动焦点与滚动行为**：
1. 追加 `InsertedRowDraft` 至 `editDraft.insertedRows` 末尾，得到新的网格行索引 `newRowIdx = rows.count + insertedRows.count - 1`；
2. 计算**首个推荐编辑列**：按当前可见列（`visibleDataColumns`）从左到右扫描，优先选中第一个满足 `!isGenerated && !isAutoIncrementOrIdentity && !hasDefault` 的可编辑列；若不存在则退化为第一个 `!isGenerated && !isAutoIncrementOrIdentity` 列；若仍不存在则选中首列；
3. 更新 `selectedRowIndex = newRowIdx`、`selectedColumnIndex = targetOrdinal`；
4. `NSTableView` 自动调用 `scrollRowToVisible(newRowIdx)` 与 `scrollColumnToVisible(targetTableCol)`；
5. 自动将焦点保持在 `NSTableView`（或按需直接进入该格的原位编辑态，见 §4）。

---

## 4. 原位编辑与复合编辑体系

仅把新增行放进表格、但每填一格仍要弹出 500 pt 模态框，只解决了一半问题。本方案将**网格原位编辑（Inline Cell Editing）**与现有的 **`CellEditSheet` 完整编辑器**结合为双层体系（同时惠及已有行编辑与新增行录入）。

### 4.1 两种编辑态的分工

| 场景 | 编辑形态 | 触发方式 | 适用列类型 |
|---|---|---|---|
| **高频常规录入（默认）** | **表格内原位编辑（Inline `NSTextField`）** | 双击单元格 / 选中后按 `↵` / 选中后直接键入可打印字符（Excel/TablePlus 风格） | 整数、小数、`VARCHAR`/`CHAR`、单行文本、日期时间字符串、枚举、布尔 |
| **复杂值 / 长文本 / 精确哨兵** | **完整编辑器（`CellEditSheet`）** | 选中后按 `⇧↵` / 右键「在弹窗中编辑」/ 单元格含换行符或超过 200 字符时自动降级为弹窗 | 多行 `TEXT`、JSON、`Unloaded` 超长值、`BLOB`（仅置 NULL）、需要查看列类型详情与快捷哨兵按钮时 |
| **宽表（50–200 列）整行录入** | **右侧整行检查器（`RowInspectorView`）** | 选中新增行后按 `Space` | 列数过多不想左右滚动时，在右侧带字段搜索的竖排列表直接查看/点击编辑 |

### 4.2 原位编辑的键盘流与 IME 铁律

严格遵循 `DESIGN.md §6.1 / §6.2`：

| 按键 | 网格浏览态（非输入） | 单元格原位输入态 |
|---|---|---|
| `Tab` | 移至右侧下一可见列（行尾自动折至下一行首列） | 提交当前格暂存 → 自动移至下一可编辑列并继续原位编辑（**跳过生成列**） |
| `Shift + Tab` | 移至左侧上一可见列 | 提交当前格暂存 → 自动移至上一可编辑列并继续原位编辑 |
| `↵` (Return) | 进入当前格原位编辑（多行/长文本打开 `CellEditSheet`） | **IME 组合态（`hasMarkedText() == true`）仅上屏候选词**；非组合态提交当前格并退出编辑（焦点留在当前格或下移一行） |
| `⇧↵` | 打开 `CellEditSheet` 完整编辑器 | 无（或提交并切到完整编辑器） |
| `Esc` | 按层级关闭筛选抽屉 / 检查器 | **取消本次原位输入、恢复编辑前单元格值**，焦点回到网格原格，绝不丢弃整行草稿 |
| `Space` | 开关右侧 `RowInspectorView` | 正常输入空格字符 |
| `⌥⌫` / 右键 | 快捷设为 `NULL`（可空列）或 `DEFAULT`（新增行） | 正常文本删除 |
| `⌘⌫` | 若当前为待新增行：直接移除该待新增行（入 `⌘Z` 撤销栈）；若为已有行：切换标记删除 | 正常文本删除 |
| `⌘Z` | 撤销上一步本地草稿（单元修改 / 新增行 / 删除行） | 文本输入框自身撤销 |

### 4.3 原位输入值解析与哨兵保真规则

为严格守住「绝不由格式化显示文本反推写入值」的硬护栏（`GLOSSARY.md`）：

1. **进入原位编辑时**：
   - 若当前值为 `.null`、`.dbDefault` 或 `.unsetRequired`（未填态）：输入框初始为**空文本**并展示淡灰 placeholder（如 `DEFAULT` / `NULL` / `必填`）；
   - **用户未作任何修改直接按 `Tab` 或 `↵` 离开**：保持原哨兵不变（**绝不把 `NULL` 或 `DEFAULT` 误改成 `.emptyString`**！）；
   - **用户主动输入内容**：经 `TablePasteAnalyzer.parseInputText(_:for:)` 解析为对应 `AppTypedValue`（精确保留 `Int64` / `UInt64` / `Decimal(raw, scale)` / `Text`）；
   - **用户将已有文本清空并确认**：
     - 对字符串列：明确写入 `.emptyString`（并在非选中时显示弱灰 `空字符串` 区分于 `NULL`）；
     - 对非字符串列（如 `INT`、`DECIMAL`、`DATETIME`）且在新增行上：恢复为默认占位（可空恢复 `.null`，有默认恢复 `.dbDefault`，非空无默认恢复未填态），避免写入非法空串！
2. **显式哨兵快捷设置**：
   - 右键菜单针对**新增行**提供专属项：
     - `设为 DEFAULT（库默认值）`
     - `设为 NULL`（仅当 `col.meta.nullable`）
     - `设为空字符串 ""`（仅当允许文本编辑）
     - `移除此待新增行`
   - 在 `CellEditSheet` 中已具备完整的 `文本 / 空串 "" / NULL / DEFAULT` 四选一切换，原位编辑只需负责最高频的「输入明确值 + 保持原哨兵」，零歧义。

### 4.4 `ADR-0009` 200 列性能保障

为确保引入原位编辑不破坏 `ADR-0009`（200 列 60fps 横向滚动）：
- **非编辑态零开销**：`TableRayGridCellView` 继续保持无 AutoLayout、纯 `layout()` 算 frame、非编辑态 `label.isEditable = false`；
- **单实例按需编辑**：同一时刻全表最多只有 1 个单元格处于原位编辑态，仅在触发编辑时将当前 `TableRayGridCellView.label`（或独立浮层 `NSTextField`）激活为 `isEditable = true` 并成为 First Responder；结束编辑时立即还原 `isEditable = false` 并归还 First Responder 给 `TableRayGridTableView`；
- **滚动收口**：用户拖拽滚动条或列宽、切换标签、触发审查前，自动提交当前活跃的原位编辑草稿并退出编辑态，防止 `NSTableView` 复用单元格造成文本串位。

---

## 5. 新增行初始值与必填校验模型修复

直接修复当前截图暴露的 `id=空字符串`、`amount=空字符串` 缺陷，且**无需修改 Rust 引擎协议与 FFI 契约**。

### 5.1 修正 `InsertedRowDraft` 存储语义

当前代码在 `appendInsertedRow` 中把所有列都塞进 `cells: [UInt32: AppTypedValue]`，并把非空无默认列错误赋值为 `.emptyString`。调整为：

| 列属性（来自 `AppColumnEditInfo`） | `InsertedRowDraft.cells[ordinal]` 初始值 | 网格单元格展示文案 | 展示样式 | 提交 `buildInsertDrafts` 行为 |
|---|---|---|---|---|
| `isGenerated`（生成列） | `.dbDefault`（不可编辑） | `GENERATED` 或 `DEFAULT` | 弱灰斜体等宽 | 省略（不入 `INSERT` 列清单） |
| `isAutoIncrementOrIdentity`（自增/Identity） | `.dbDefault`（可显式覆写） | `DEFAULT` | 弱灰斜体等宽 | 未改则发 `.dbDefault`（服务端自增） |
| `hasDefault`（有数据库默认值） | `.dbDefault` | `DEFAULT` | 弱灰斜体等宽 | 未改则发 `.dbDefault`（采用库默认值） |
| `!hasDefault && meta.nullable`（可空无默认） | `.null` | `NULL` | 弱灰斜体等宽 | 发 `.null` |
| `!hasDefault && !meta.nullable`（**非空无默认**） | **`nil`（未填态）** | `必填`（或 `NOT NULL`） | 柔和警示橙斜体等宽 | **审查前拦截并高亮定位到未填单元格**（不发送到数据库报错） |

> **示例对比（对应截图中的 `orders` 表）**：
> - `id`（自增或有默认）→ `DEFAULT`；若为非自增非空主键 → `必填`（绝不再显示 `空字符串`）；
> - `order_no`（`VARCHAR NOT NULL` 无默认）→ `必填`；
> - `amount`（`DECIMAL NOT NULL` 无默认）→ `必填`（绝不再显示 `空字符串`）；
> - `status`（有默认值 `'pending'`）→ `DEFAULT`；
> - `customer_note`（可空）→ `NULL`；
> - `payload_json`（可空）→ `NULL`；
> - `created_at`（有 `CURRENT_TIMESTAMP` 默认）→ `DEFAULT`。

### 5.2 审查前（`prepareEditReview`）本地前置校验

当用户点击「审查变更 (`⌘⇧P`)」时：
1. `TableEditDraft.validateBeforeReview(capability:)` 扫描所有 `insertedRows` 中仍为 `nil` 的非空无默认列；
2. 若存在未填必填格：
   - 不发往引擎，在网格中自动选中并滚动到第一处未填格，以轻量橙色边框标记并提示：`待新增行 +1 仍有未填写的非空列：order_no、amount`；
   - 用户补填后即可顺畅进入 `EditReviewSheet` 审查提交。
3. 同时修复 `TableEditDraft.changedCellCount` 统计：
   - 当前实现把初始生成的 7 个默认列全部计入 `changedCellCount`（导致刚点 2 次 `+ 新增行` 就显示「已修改 2 行 (14 字段)」）；
   - 调整为：顶部草稿条摘要文案区分操作类型，例如 **`已暂存：新增 2 行（已填 3 字段），尚未写入`** 或 **`已暂存：新增 1 行 · 修改 2 行（4 字段），尚未写入`**，语义更诚实直观。

---

## 6. 高频进阶交互与边界保护

### 6.1 复制为新行（Duplicate Row）

在已有行或已有待新增行上右键 → **「复制为新行」**：
- 从源行拷贝全部非生成列的值到新创建的 `InsertedRowDraft`；
- 若某列为 `isAutoIncrementOrIdentity` 或 `isGenerated`，自动重置为 `.dbDefault`（避免主键自增冲突）；
- 若源行包含 `Unloaded` 超长列，新行对应列置为可空 `.null` / `.dbDefault`（或在状态栏提示「超长未加载列未复制，请展开加载或手动填写」），严格防止把截断预览值写入新行；
- 自动滚动聚焦至新行首列。

### 6.2 已有行删除 vs 待新增行移除

- 对 **已有行**（`.existing`）：标记/取消删除（`toggleDeleteRow`），行号列显示 `− N`，整行浅红高亮，提交时生成 `DELETE`；
- 对 **待新增行**（`.inserted`）：执行「移除待新增行」（`removeInsertedRow`），直接从 `insertedRows` 中移除并压入 `⌘Z` 撤销栈，绝不生成 `DELETE` SQL。

### 6.3 翻页 / 排序 / 筛选 / 刷新时的草稿保护

当前 `stepPage`、`handleHeaderSortClick`、`applyFilterDrafts`、`reloadTableTab` 直接重新加载当前页数据。当 `editDraft.hasChanges`（含待新增行）时：
- 若用户点击翻页、排序、筛选或刷新：弹出轻量确认弹窗（遵循 `DESIGN.md §6.2` 保护风格）：
  - **「返回当前草稿」**（默认焦点，取消本次翻页/刷新）；
  - **「审查变更 (⌘⇧P)」**（先提交当前修改）；
  - **「放弃本地暂存并继续」**（破坏性角色，清空 `editDraft` 后执行翻页/刷新）。
- 避免静默清空未提交的新增行，也避免新行与已切换页的 `updatedCells` 行索引错位。

### 6.4 TSV 剪贴板粘贴（`⌘V`）适配新增行

扩展 `TablePasteAnalyzer` 支持将粘贴起点落在待新增行上：
- 当 `anchorRow` 位于 `.inserted(insIdx)` 且剪贴板为单行/多行 TSV 时，按可见列顺序映射写入对应的待新增行；
- 越界行或越界列仍严格遵循 `blueprint.md §6.2` 弹出 `PastePreviewSheet`，绝不静默丢弃或私自自动扩行。

### 6.5 右侧整行检查器（`RowInspectorView`）适配新增行

当用户选中待新增行并按 `Space` 打开右侧检查器：
- 标题栏显示 `待新增行 +1（未写入）`（绿色轻徽标）；
- 列出全部列（支持检查器内「过滤字段名…」），显示当前草稿值（含 `DEFAULT` / `NULL` / `必填`）；
- 每个可编辑字段提供「编辑」快捷入口（调用 `CellEditSheet`），让 200 列宽表的新增录入同样高效。

---

## 7. 代码改造清单（文件级架构映射）

本方案**全部变更收敛在 macOS Swift 壳层（`apps/macos/Packages/TableRayApp`）**，Rust 核心引擎（`engine/`）的 `TypedValue::DbDefault`、`RowInsertDraft`、`prepare_row_changes` 与 `apply_row_changes` 契约无需破坏性变更。

| 模块 / 文件 | 变更类型 | 核心改造点 |
|---|---|---|
| `DataGrid/TableEditDraftStore.swift` | **修改** | 1. 修正 `appendInsertedRow(columns:)`：非空无默认列不再填 `.emptyString`，改为不写入 `cells`（`nil` 表示未填态）；<br>2. 新增 `duplicateRow(from:columns:capability:)`；<br>3. 新增 `missingRequiredCells(capability:)` 审查前必填校验；<br>4. 优化 `summaryText` 区分新增/修改/删除计数，修复 `changedCellCount` 虚高问题；<br>5. `buildInsertDrafts` 与新语义对齐。 |
| `DataGrid/GridTableViewRepresentable.swift` | **修改** | 1. `TableRayGridTableView` 增加 `Tab` / `Shift+Tab` / `⇧↵` / `⌘⌫` / 直接键入可打印字符触发原位编辑的事件钩子（严格保留 `hasMarkedText()` IME 守卫）；<br>2. `TableRayGridCellView` 支持原位编辑态切换（`beginInlineEdit` / `endInlineEdit`）与新增行首行顶部绿色分隔线绘制；<br>3. 新增行回调扩展：`onCommitInlineEdit`、`onSetDefaultCell`、`onRemoveInsertedRow`、`onDuplicateRow`、`onAppendInsertRow`；<br>4. `updateNSView` 在 `rows.count + insertedRows.count` 变化时刷新行集并支持自动滚入新行可见。 |
| `DataGrid/GridTableViewCoordinator.swift` | **修改** | 1. 引入 `GridRowKind`（`.existing(Int)` / `.inserted(Int)`），`numberOfRows` 返回 `rows.count + insertedCount`；<br>2. `makeRowNumberCell` 为 `.inserted(i)` 渲染绿色 `+ \(i + 1)`；<br>3. `makeDataCell` 为 `.inserted(i)` 读取 `insertedRows[i].cells[ordinal]`，处理 `nil` → `必填` 橙色轻占位；<br>4. 实现 `NSTextFieldDelegate` 处理原位编辑提交、`Tab` / `Shift+Tab` 自动跳列（跳过生成列）、`Esc` 取消还原；<br>5. 动态构建右键菜单（根据点击行是 `.existing` 还是 `.inserted` 展示差异化菜单项）。 |
| `Workspace/TableDraftOverlayViews.swift` | **删减/修改** | 1. **删除 `TableStagedInsertedRowsTray`**；<br>2. `TableStagedEditDraftBanner` 优化摘要展示，并增加「定位新行」快捷按钮（当待新增行滚出当前视野时一键跳回）。 |
| `Workspace/PaginatedTableTabView.swift` | **修改** | 1. 移除 `TableStagedInsertedRowsTray` 渲染；<br>2. 空表态在 `!state.editDraft.insertedRows.isEmpty` 时直接渲染网格，空态横幅增加「+ 新增第一行」入口；<br>3. 增加 `⌘⇧N` 新增行快捷键与「存在未提交草稿时翻页/排序/筛选/刷新保护弹窗」；<br>4. `appendInsertRow` 后自动计算首个需填列并滚动聚焦。 |
| `Services/ConnectedWorkspaceController+Edit.swift` | **修改** | 1. `openCellEditor`、`setCellQuickSentinel`、`applyCellDraftEdit` 统一支持 `GridRowKind`（兼容已有行与新增行）；<br>2. `prepareEditReview` 前置执行 `missingRequiredCells` 校验并自动定位高亮未填格；<br>3. `handlePasteIntoTable` 兼容从待新增行起点粘贴 TSV。 |
| `DataGrid/RowInspectorView.swift` & `ConnectedWorkspaceView.swift` | **修改** | 当选中 `.inserted(i)` 行按 `Space` 时，将对应 `InsertedRowDraft` 组装为只读/可跳转编辑的字段视图供检查器展示，头部标明 `待新增行 +N（未写入）`。 |
| `Tests/TableRayAppTests/` | **新增测试** | 覆盖初始值语义、必填校验、`GridRowKind` 坐标映射、`Tab` 跳列（跳过生成列）、Duplicate Row 重置自增列、空表新增行切换、TSV 粘贴至新增行、`⌘Z` 撤销栈。 |

---

## 8. 分阶段落地计划与验收门禁

### 8.1 实施顺序（两步小步快跑）

- **Phase 1：表内渲染与初始值语义修复（消除底部托盘）**
  1. 重构 `TableEditDraftStore` 初始值与必填校验；
  2. 在 `GridTableViewCoordinator` / `GridTableViewRepresentable` 落地 `GridRowKind` 统一行模型；
  3. 删除 `TableStagedInsertedRowsTray`，打通空表直出网格、自动滚入视野、右键菜单差异化、整行检查器联动与翻页草稿保护；
  4. 跑通 `./scripts/check.sh` 与双库新增行真实提交测试（`./scripts/test-dbs.sh`）。
- **Phase 2：原位单元格编辑与高频键盘流**
  1. 在 `TableRayGridCellView` + `Coordinator` 接入按需原位编辑与 `NSTextFieldDelegate`；
  2. 打通 `Tab` / `Shift+Tab` 跨列录入、直接键入触发、`Esc` 取消还原、`⇧↵` 升弹窗、中文 IME 组合态保护；
  3. 增加右键「复制为新行（Duplicate Row）」与快捷键 `⌘⇧N`；
  4. 执行 200 列宽表滚动帧率回归验证（`ADR-0009`）与全套视觉/交互验收。

### 8.2 验收检查清单

- [ ] **视觉与对齐**：新增行紧贴数据行下方，与列头 100% 纵向对齐，行号列显示绿色 `+ 1` / `+ 2`，浅色/深色/高对比度下层次清晰。
- [ ] **初始值保真**：自增/生成/有默认列显示 `DEFAULT`，可空无默认列显示 `NULL`，非空无默认列显示 `必填`（彻底消除 `id=空字符串`、`amount=空字符串`）。
- [ ] **零弹窗极速录入**：点击 `+ 新增行` → 自动滚动聚焦首填列 → 直接键入 → `Tab` 连续录入 → `⌘⇧P` 审查 → 提交 MySQL 8.4 与 PostgreSQL 17 均成功落库并刷新。
- [ ] **哨兵不误伤**：在 `DEFAULT` 或 `NULL` 格进入原位编辑未修改直接按 `Tab` 离开，原哨兵保持不变，绝不误转为 `.emptyString`。
- [ ] **中文输入法安全**：在原位编辑态使用系统中文拼音输入法，按回车上屏候选词不会误提交单元格或跳格。
- [ ] **空表与宽表**：0 行空表点击 `+ 新增行` 立即显示表头与新行；200 列宽表滚动无掉帧且可按 `Space` 在右侧检查器检索并编辑新行字段。
- [ ] **草稿与安全护栏**：`⌘S` 与切换行/切标签绝不隐式写库；存在未提交新增行时翻页/排序/筛选/关闭标签均有明确防丢确认；VoiceOver 可朗读「待新增行」。
