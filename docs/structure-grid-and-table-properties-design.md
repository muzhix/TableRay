# TableRay 结构页交互统一、列精简与表级属性编辑设计方案

> **文档状态**：设计提案（待确认后实施）
> **前置文档**：[docs/schema-designer-design.md](schema-designer-design.md)、[docs/schema-views-unification-redesign.md](schema-views-unification-redesign.md)
> **遵循权威**：`blueprint.md > DESIGN.md > dev-landing.md > plan-*.md > code`
> **涉及范围**：macOS 壳层（`TableRayGridCellView`、`StructureGrid*`、`IndexGrid*`、`TableSchemaInspectorView`、`TableBottomFooter*`）、Rust 核心引擎（`tableray-domain`、`tableray-runtime`、`tableray-ffi`）

---

## 1. 现状问题诊断（基于实机截图与源码审查）

在完成 `[ 数据 | 结构 | 索引 ] + [ DDL ]` 原生 `NSTableView` 统一重构后，实机视觉与交互审查暴露出以下 3 个核心体验缺陷及 2 个衍生问题：

### 问题 1：`可空` 列 `NOT NULL` 明显对不齐

- **现象**：在 `orders` 表结构页中，第 1 行主键 `id` 的 `NOT NULL` 明显向右偏移，与第 2–7 行的 `NOT NULL` / `NULL` 无法形成垂直对齐线。
- **源码根因**：[`GridTableViewViews.swift`](../apps/macos/Packages/TableRayApp/Sources/TableRayApp/DataGrid/GridTableViewViews.swift) 第 175–183 行：
  ```swift
  let showChevron = pickerChevronView?.isHidden == false
  let rightInset: CGFloat = showChevron ? 24 : 8
  label.frame = NSRect(
      x: 8, y: yPos,
      width: max(0, bounds.width - 8 - rightInset),
      height: textHeight
  )
  ```
  主键行 `id` 不可修改可空性，因此 `showChevron == false`，文本在 `[8, width - 8]` 区间居中（中心点 `width / 2`）；其余普通行 `showChevron == true`，文本在 `[8, width - 24]` 区间居中（中心点 `(width - 16) / 2`），导致普通行整体比主键行**左偏 8pt**。

### 问题 2：单元格点击与编辑交互逻辑严重分裂

- **现象**：
  - 点击未选中的 `可空` 或 `字符集 / 排序规则` 单元格任意位置，**不等选中格子就立刻弹出 `NSMenu` 并允许直接改值**，极易在“只是想选中这行看看详情或复制”时误改结构。
  - 点击 `数据类型` 单元格时，单击只选中，必须**双击**才会变成 `NSComboBox`，且此时下拉列表仍未展开，必须**第 3 次点击**下拉箭头才能看到预设类型。
- **源码根因**：[`StructureGridCoordinator+Editing.swift`](../apps/macos/Packages/TableRayApp/Sources/TableRayApp/SchemaDesigner/StructureGridCoordinator+Editing.swift) 第 7–15 行：
  - `handleCellClick` 对 `isEnumPickerColumn`（`可空`、`字符集/排序规则`）在首次单击时无条件调用 `openEnumMenu`；
  - `数据类型` 不在 `isEnumPickerColumn` 中，仅在 `onCellDoubleClicked` 时触发 `beginDataTypeComboEdit`，且 `NSComboBox` 未自动展开且未区分“点击右侧 `↕` 图标”与“点击文本主体”。
- **衍生问题**：`IndexGridCoordinator+Editing.swift` 中新增索引行也存在同样问题（首次单击直接弹出菜单/列选择器，而不是先聚焦或仅在点击 `↕` 热区时展开）。

### 问题 3：字符集与排序规则合并配置不合理，且层级归位缺失表级编辑

- **现象**：
  1. 结构页主网格把 `字符集 / 排序规则` 合并成一列并用固定组合枚举（如 `utf8mb4 · utf8mb4_0900_ai_ci`），既占用了 186pt 宝贵宽度导致列宽拥挤截断（`utf8mb4 · utf8mb4_0...`），又无法独立选择字符集与排序规则。
  2. MySQL `information_schema.COLUMNS` 会把从表继承来的默认字符集/排序规则回填到每一个字符串列，导致每个字符串行都重复显示同样的 `utf8mb4 · utf8mb4_0900_ai_ci`，信息噪声大。
  3. 实际开发中 95% 的字符集/排序规则配置发生在**数据库级或表级**（字段默认继承表级，仅极少数列需要单列覆写），但当前 TableRay 右侧检查器 `TableSchemaInspectorView` 为**纯只读**，完全没有**表级属性编辑**（表名、表注释、存储引擎、默认字符集、默认排序规则、行格式、`AUTO_INCREMENT` 等）能力。

---

## 2. 行业最佳实践调研（Navicat / DataGrip / TablePlus）

### 2.1 单元格选中与编辑交互对比

| 维度 | Navicat（表设计器） | DataGrip（Modify Table） | TablePlus（Structure） | 最佳实践提炼 |
| :--- | :--- | :--- | :--- | :--- |
| **首次单击未选中文本列** | 选中行 + 聚焦单元格，**不进入编辑** | 选中单元格，**不进入编辑** | 选中单元格，**不进入编辑** | **铁律：单击文本区永远只选中聚焦** |
| **首次单击未选中下拉/枚举列** | 仅选中聚焦并显露右侧箭头；**再次单击或点箭头**才展开下拉 | 仅选中聚焦；双击 / `Enter` / `Space` 展开 | 单击文本区仅选中；**直接单击右侧 `↕` 图标热区**一步展开菜单 | **两段式聚焦优先 + 右侧 `↕` 热区直开** |
| **数据类型（可输入 + 可选预设）** | 文本 + 下拉二合一：聚焦后点右侧箭头展开预设，或直接输入自定义长度/类型 | 输入框 + 自动补全下拉 | 点右侧 `↕` 直接弹出预设菜单；双击文本区进入自由输入 | **右侧 `↕` 一键选预设；双击/直输自由改精度** |
| **可空（Nullable）** | 独立列「不是 null」，居中 Checkbox，PK 行勾选且禁用 | 居中 Checkbox（Not null） | `is_nullable` 文本枚举（`YES`/`NO`），与其它下拉列统一规则 | 文本或 Checkbox 均可，但必须**绝对对齐**且**不误触** |

### 2.2 结构页列布局与字符集/排序规则层级对比

| 维度 | Navicat（表设计器） | DataGrip（Modify Table） | TablePlus（Structure） |
| :--- | :--- | :--- | :--- |
| **主网格核心列** | 极简：`名 / 类型 / 长度 / 小数点 / 不是 null / 虚拟 / 键 / 注释`（**不放字符集/排序规则**） | 极简：`Name / Type / Not null / Default / Auto inc / Comment`（**不放字符集/排序规则**） | 宽表全铺：`column_name / data_type / character_set / collation / is_nullable / ...`（需要频繁横向滚动） |
| **字段级字符集 & 排序规则** | 放在下方**「栏位属性」**面板中，**拆分为两个独立下拉**（字符集 → 排序规则二级联动），仅对字符串类型列启用，默认继承表级 | 放在下方/侧边列详情表单中，仅字符串列展示，独立选择 | 在主表拆为 `character_set` 和 `collation` 两列 |
| **表级属性编辑** | 独立「选项 / 注释」区域：可编辑**表名、表注释、引擎、默认字符集、默认排序规则、行格式、自动递增**，与列变更一起生成预览 DDL | 对话框顶部可直接编辑表名、表注释及表级选项 | 仅顶部可改表名，表级引擎/字符集编辑弱 |

### 2.3 双引擎（MySQL 8.4 vs PostgreSQL 17）真实继承语义

设计必须严格尊重数据库底层规范，绝不“伪造”不存在的方言概念：

| 层级 | MySQL 8.4 | PostgreSQL 17 |
| :--- | :--- | :--- |
| **数据库级（Database）** | `DEFAULT CHARACTER SET` + `DEFAULT COLLATE`（建库默认） | `ENCODING`（**仅库级可设，建库后不可在表/列修改**）+ `LC_COLLATE` / `LC_CTYPE` |
| **表级（Table）** | ✅ 支持 `DEFAULT CHARACTER SET` + `DEFAULT COLLATE`（新列默认继承）；支持 `CONVERT TO CHARACTER SET`（转换已有字符串列）；支持 `ENGINE`、`ROW_FORMAT`、`AUTO_INCREMENT`、`COMMENT` | ❌ **无表级字符集/排序规则**；✅ 支持 `COMMENT ON TABLE`、`RENAME TO`、`SET TABLESPACE`（只读展示 RLS / 分区） |
| **字段级（Column）** | ✅ 仅字符串列（`CHAR`/`VARCHAR`/`TEXT`/`ENUM`/`SET`）支持单独覆写 `CHARACTER SET` 与 `COLLATE`；默认继承表级。数值/日期/JSON/二进制列无字符集概念 | ❌ **无列级字符集**；✅ 仅可排序字符串列（`text`/`varchar`/`char`）支持单独覆写 `COLLATE "..."`；默认继承数据库默认 |

---

## 3. 问题 1 设计方案：改用 `非空`（NOT NULL）列 + 原生 Checkbox

### 3.1 语义与控件决策（对齐 Navicat / DataGrip）

将原 `可空`（`NOT NULL` / `NULL` 文本下拉）替换为 **`非空`（Not Null）原生复选框（Checkbox）**：

1. **列标题与宽度**：列标题定为 `非空`，默认宽度 `56pt`（`minWidth = 48pt`），比原文本下拉列更紧凑，给 `列名`、`数据类型`、`注释` 留出更多空间。
2. **勾选语义**：勾选（`☑`）= `NOT NULL`；未勾选（`☐`）= 允许 `NULL`，与 Navicat（「不是 null」）、DataGrip（「Not null」）完全一致。
3. **特殊行状态**：
   - **主键（`PK`）行**：强制勾选（`.on`）且禁用（`isEnabled = false`），视觉呈现系统原生禁用勾选态；
   - **已标记删除行 / `ReadOnlyGuard` 只读态**：禁用（`isEnabled = false`）；
   - **新增列**：默认未勾选（可空），勾选 `AUTO_INCREMENT` / `IDENTITY` 时自动联动勾选 `非空`。

### 3.2 `TableRayGridCellView` 绝对居中对齐与防误触规则

- **0px 偏差居中布局**：在 `TableRayGridCellView` 中按需懒加载无标题原生复选框 `NSButton(checkboxWithTitle: "", target: ..., action: ...)`，`layout()` 时直接按单元格几何中心定位：
  ```swift
  let size: CGFloat = 14
  checkbox.frame = NSRect(
      x: floor((bounds.width - size) / 2),
      y: floor((bounds.height - size) / 2),
      width: size,
      height: size
  )
  ```
  主键行（禁用态）与普通行（可编辑态）使用完全相同的几何坐标，垂直中轴线 **0px 偏差**。
- **防误触交互（区分勾选框本体 vs 单元格空白区）**：
  - **点击中间 `16×16pt` 复选框本体**：先同步选中该行并高亮蓝色单元格聚焦框，同时直接切换勾选状态（符合 macOS 与 Navicat 肌肉记忆）；
  - **点击复选框以外的单元格空白区域**：**只选中该行与聚焦该单元格，绝不切换 Checkbox**；
  - **键盘操作**：聚焦在 `非空` 单元格时，按 `Space` 或 `Enter` 切换勾选状态（PK 行忽略）。

```text
列宽 56pt：
|<--- 21pt --->| 14pt |<--- 21pt --->|
|              | [✓]  |              |  <- PK 行 (禁用态，中心 = 28pt)
|              | [✓]  |              |  <- NOT NULL 行 (中心 = 28pt)
|              | [ ]  |              |  <- NULL 行 (中心 = 28pt)
```

---

## 4. 问题 2 设计方案：三页统一的单元格交互模型

参考 Navicat 的防误触原则与 TablePlus 的右侧热区效率，建立 **TableRay 统一网格交互规范**，同时应用于 **`数据`、`结构`、`索引`** 三张原生 `NSTableView` 网格。

### 4.1 单元格能力分类

| 单元格类型 | 结构页对应列 | 索引页对应列 | 控件形态 |
| :--- | :--- | :--- | :--- |
| **只读列** | `#`、已有列的 `附加属性`（若不可行内改） | `#`、PK 索引行、已标记删除行 | 纯文本，无 `↕` |
| **布尔复选列** | `非空`（PK 行禁用） | — | 居中原生 Checkbox（仅点勾选框本体或聚焦后按 `Space`/`Enter` 切换） |
| **纯文本编辑列** | `列名`、`默认值`、`注释` | `索引名`、`注释` | 行内 `NSTextField` |
| **组合输入列（输入 + 预设）** | `数据类型` | — | 行内 `NSComboBox`（文本区） + 原生 `NSMenu`（`↕` 热区） |
| **枚举 / 选择器列** | 新增列 `附加属性` | `类型`、`算法 / 方法`、`状态 / 条件`、`列与顺序`（Popover） | 原生 `NSMenu` / `NSPopover` |

### 4.2 统一鼠标与键盘状态机（「两段式聚焦优先 + 热区一步直开」）

```mermaid
stateDiagram-v2
    [*] --> Idle: 单元格未聚焦
    Idle --> Focused: 单击单元格主体区
    Idle --> Picking: 直接单击右侧 ↕ 热区 (22pt)\n[先同步选中行与聚焦框，再立即展开菜单]
    Focused --> EditingText: 双击 / Enter / 直接打字 (文本列 & 数据类型文本区)
    Focused --> Picking: 再次单击(Slow-click) / 双击 / Enter / Space / ↓\n(枚举列 & 数据类型 ↕)
    EditingText --> Focused: Enter / Tab / 失焦 (提交草稿) 或 Esc (放弃本次输入)
    Picking --> Focused: 选择菜单项 (提交草稿) 或点击外部 / Esc (取消)
```

#### 精确交互规则（彻底消除分裂）

1. **单击单元格主体（`x < cell.bounds.width - 22`）**：
   - **若单元格此前未聚焦**：**永远只做「选中该行 + 聚焦该单元格（蓝色边框）+ 联动右侧检查器」**，**绝不弹出任何菜单或进入编辑**！
   - **若单元格已经处于聚焦态**（即用户明确再次点击同一个已选中的格子，Navicat 习惯）：
     - 枚举 / 选择器列（`可空`、`索引类型`、`索引列`等）：展开原生 `NSMenu` / `NSPopover`。
     - 文本列 / 数据类型列：保持聚焦（或双击进入编辑），防止连续微移误入编辑。
2. **单击右侧 `↕` 触发热区（`x >= cell.bounds.width - 22`，且该单元格可编辑并显示 `↕`）**：
   - **一步完成两件事**：先立即同步选中该行并绘制蓝色聚焦框，紧接着在单元格正下方弹出原生 `NSMenu`（或 `IndexColumnsPickerPopover`）！
   - **`数据类型` 列同等享受该能力**：
     - 点 `数据类型` 左侧文字 → 选中聚焦；双击 / `Enter` / 直接打字 → 进入可自由编辑精度的 `NSComboBox`（如改 `varchar(128)`、`decimal(18,4)`）；
     - 点 `数据类型` 右侧 `↕` 图标 → **一步直接弹出常用数据类型 `NSMenu`**（选完立即提交草稿，1 次点击搞定，不再需要双击后再点下拉箭头！）。
     - 若通过双击进入了 `NSComboBox`，按下 `↓` 键或点击其内置箭头仍可展开补全列表。
3. **键盘导航与编辑（全键盘零鼠标闭环）**：
   - `↑ / ↓ / ← / →`、`Tab / Shift+Tab`：移动蓝色单元格聚焦框，不自动弹窗。
   - `Enter`：文本列进入 `NSTextField`；`数据类型` 进入 `NSComboBox`；枚举/选择器列展开 `NSMenu` / `NSPopover`。
   - `Space`：枚举/选择器列展开 `NSMenu` / `NSPopover`；`数据类型` 列展开常用类型菜单；非编辑只读列触发快速查看/检查器。
   - **直接敲可打印字符**：文本列与 `数据类型` 列直接进入输入态并带入该首字符（严格保护中文 IME 组合态 `hasMarkedText()`）。
   - `Esc`：编辑/菜单态内仅退出当前编辑并回滚未提交按键；非编辑态按既有层级关闭抽屉/过滤栏/检查器。

### 4.3 `TableRayGridTableView` 鼠标事件微调

在 `GridTableViewViews.swift` 的 `TableRayGridTableView` 中：
- 扩展点击回调签名：`var onCellClicked: ((Int, Int, NSPoint) -> Void)?`（传入相对于目标 cell 的局部坐标 `pointInCell`，或布尔值 `isPickerChevronHit`）。
- 在 `StructureGridCoordinator` 与 `IndexGridCoordinator` 中通过统一辅助方法判断：
  ```swift
  let wasAlreadyFocused = (parent.selectedRowIndex == row && parent.selectedColumnIndex == tableCol)
  let hitChevronZone = cell.isPickerChevronHit(at: pointInCell)
  ```
- 只有满足 `hitChevronZone || (wasAlreadyFocused && isEnumOrPopoverColumn)` 时，单击才打开菜单；否则单击永远仅执行 `parent.onSelectCell(row, tableCol)`。

---

## 5. 问题 3 设计方案：精简结构主网格 + 字符集/排序规则拆分 + 表级/列级属性编辑

### 5.1 结构页主网格列布局重构（参考 Navicat 精简聚焦原则）

移出臃肿的 `字符集 / 排序规则` 合并列和默认低频的 `外键` 列（外键已通过列名的 `FK` 徽章与右侧检查器完整呈现），将结构页主网格精简为 **7 个高信噪比核心列**：

| 序号 | 列标识 | 标题 | 默认宽 | 对齐 | 交互类型 | 说明 |
| :-: | :--- | :--- | :-: | :-: | :--- | :--- |
| 0 | `rowNumber` | `#` | `48pt` | 右 | 只读 | 行号 + 变更标记（`•` / `+1` / `−`） |
| 1 | `name` | `列名` | `176pt` | 左 | 文本编辑 | 展示列名 + `PK` / `FK` 徽章 |
| 2 | `dataType` | `数据类型` | `176pt` | 左 | 组合（`↕` 选预设 + 双击/直输改精度） | 完整方言类型（如 `bigint unsigned`、`varchar(64)`） |
| 3 | `notNull` | `非空` | `56pt` | 居中 | 原生 Checkbox | 勾选 = `NOT NULL`，未勾选 = `NULL`（PK 行勾选且禁用，0px 对齐） |
| 4 | `defaultValue` | `默认值` | `140pt` | 左 | 文本编辑 | 字面量 / `NULL` / 表达式（`CURRENT_TIMESTAMP` 等） |
| 5 | `extra` | `附加属性` | `140pt` | 左 | 新增列枚举 `↕`；已有列只读/检查器编辑 | `auto_increment` / `IDENTITY` / `ON UPDATE …` / `GENERATED` |
| 6 | `comment` | `注释` | `220pt` | 左 | 文本编辑 | 列注释（自动占满剩余视野，1280px 窗口总宽仅 `996pt`，**零横向滚动**！） |

> **说明**：
> - 7 列总默认宽度 `956pt`，在 `1280×800`（减去 `220pt` 左侧边栏剩 `1060pt`）下**全部列一屏完整呈现，无需横向滚动**！
> - 若某列设置了**非继承的列级字符集/排序规则覆写**（即与表默认不一致），在检查器选中该列时清晰展示，并在主网格 `数据类型` 或 `附加属性` 提示/tooltip 中可感知，避免主网格被重复的继承值污染。

### 5.2 字符集与排序规则：拆分独立配置 + 二级动态联动

彻底废除原来的合并下拉 `utf8mb4 · utf8mb4_0900_ai_ci`，改为**两个独立控件**，并建立清晰的方言映射字典（`SchemaCharsetCatalog`）：

1. **MySQL 8.4 字符集与排序规则独立二级联动**：
   - **控件 1：字符集（Character Set）**
     - 表级选项：`utf8mb4`、`utf8mb3`、`ascii`、`latin1`、`gbk`、`gb18030`、`binary`（以及当前表若为非常规字符集，自动保留当前值在列表顶部）。
     - 字段级选项：首项为 **`继承表默认 (utf8mb4)`**，其下为独立字符集列表。
   - **控件 2：排序规则（Collation）**
     - 根据所选「字符集」**动态过滤**可用排序规则，例如：
       - `utf8mb4` → `utf8mb4_0900_ai_ci`（默认）、`utf8mb4_0900_as_cs`、`utf8mb4_unicode_ci`、`utf8mb4_general_ci`、`utf8mb4_bin`
       - `utf8mb3` → `utf8mb3_general_ci`（默认）、`utf8mb3_unicode_ci`、`utf8mb3_bin`
       - `ascii` → `ascii_general_ci`（默认）、`ascii_bin`
       - `latin1` → `latin1_swedish_ci`（默认）、`latin1_general_ci`、`latin1_bin`
       - `gbk` → `gbk_chinese_ci`（默认）、`gbk_bin`
       - `gb18030` → `gb18030_chinese_ci`（默认）、`gb18030_bin`
       - `binary` → `binary`（唯一）
     - **联动规则**：
       - 切换「字符集」时，若当前「排序规则」不属于新字符集，**自动重置为新字符集的默认排序规则**（防止生成非法组合如 `CHARACTER SET ascii COLLATE utf8mb4_bin`）。
       - 字段级若「字符集」选为「继承表默认」，则「排序规则」自动置为「继承表默认」并禁用（或仅在显式指定字符集/排序规则时生成列级子句）。
2. **PostgreSQL 17 规则**：
   - **字符集（Encoding）**：仅在表属性区以只读说明展示“继承数据库编码（PostgreSQL 不支持表级/列级修改字符集）”。
   - **排序规则（Collation）**：表级无排序规则；仅在**选中列属性区**对可排序字符串列（`text` / `varchar` / `character varying` / `char` / `bpchar`）提供独立「排序规则」下拉（首项 `继承数据库默认`，下含 `C`、`POSIX`、`ucs_basic`、`en_US.utf8` 及当前列已有值）。
3. **字符串列判定规则（字段级字符集/排序规则启用条件）**：
   - **MySQL**：`dataType` 去除长度参数后前缀属于 `char`、`varchar`、`tinytext`、`text`、`mediumtext`、`longtext`、`enum`、`set` 时启用；数值（`int`/`bigint`/`decimal`）、时间（`datetime`/`timestamp`）、`json`、`blob`/`binary` 自动置灰并提示「非字符串列无字符集属性」。
   - **PostgreSQL**：`dataType` 属于 `text`、`varchar`、`character varying`、`char`、`character`、`bpchar`、`citext` 时启用排序规则；其余类型提示「非字符串列不支持 COLLATE」。

### 5.3 表属性编辑弹窗（Sheet）与右侧列属性检查器分工设计（参考 Navicat）

结合 TableRay 的单窗口多标签架构与 Navicat/DataGrip 的操作直觉，**将「表级属性编辑」与「选中列级属性编辑」按场景清晰解耦**：

- **表级属性（低频、表单项较多）→ 独立 macOS Sheet 弹窗（`TablePropertiesEditSheet`）**：
  - 宽 `540pt`，排版宽敞，可同时清晰呈现「基本信息 + 存储与字符集（独立双下拉联动）+ `CONVERT TO` 高风险提示 + 实时 `ALTER TABLE` SQL 预览」，**自成完整提交闭环**，不会挤爆 `280pt` 的窄右侧检查器。
- **列级属性（高频、随选行联动）→ 现有右侧检查器（`TableSchemaInspectorView`）**：
  - 选中某列时直接编辑该列的细粒度属性（字段级字符集/排序规则覆写、默认值、附加属性、多行注释），同时下方保留只读的表摘要与约束（外键 / CHECK / 触发器），顶部提供「编辑表属性…」按钮一键唤起表属性弹窗。

#### 表属性编辑弹窗的多入口（左树右键为主入口）

| 入口位置 | 菜单 / 控件 | 行为 |
| :--- | :--- | :--- |
| **1. 左侧对象树表名右键**（主入口，参考 Navicat） | `打开表数据` / `设计表结构` / **`编辑表属性…`** / `新建 SQL 标签` / `复制完整对象名` / `刷新` | 即使当前未打开该表标签，也会自动拉取该表的 `TableSchemaSnapshot` 并直接弹出 `TablePropertiesEditSheet` |
| **2. 表标签底栏表摘要**（快捷入口） | 点击底栏 `InnoDB · utf8mb4_0900_ai_ci` | 直接弹出当前表的 `TablePropertiesEditSheet` |
| **3. 结构页右键菜单 / 右侧检查器顶栏** | `编辑表属性…` | 直接弹出当前表的 `TablePropertiesEditSheet` |

#### `TablePropertiesEditSheet` 弹窗布局与提交闭环

```text
┌──────────────────────────────────────────────────────────┐
│  编辑表属性 · sales_dev.orders               [测试 MySQL] │
├──────────────────────────────────────────────────────────┤
│  基本信息                                                 │
│  表名        [ orders                                  ] │ ← 改名走 PlanOnlyHighRisk
│  表注释      [ 订单主表                                 ] │ ← 改注释走 1.0 白名单
│                                                          │
│  存储与字符集（MySQL 8.4）                                 │
│  存储引擎    [ InnoDB                                ↕ ] │ ← 改引擎走 PlanOnlyHighRisk
│  默认字符集  [ utf8mb4                               ↕ ] │ ← 独立下拉，联动排序规则
│  默认排序规则 [ utf8mb4_0900_ai_ci                    ↕ ] │ ← 随字符集动态过滤
│  [ ] 同时转换已有字符串列字符集 (CONVERT TO · 高风险)       │ ← 默认不勾；勾选走 PlanOnly
│  行格式      [ DYNAMIC                               ↕ ] │
│  自增起始值  [ 1004                                    ] │
│                                                          │
│  DDL 预览                                                 │
│  ┌────────────────────────────────────────────────────┐  │
│  │ ALTER TABLE `sales_dev`.`orders`                   │  │
│  │   DEFAULT CHARACTER SET utf8mb4                    │  │
│  │   COLLATE utf8mb4_0900_ai_ci;                      │  │
│  └────────────────────────────────────────────────────┘  │
│  ⓘ MySQL DDL 会隐式提交且无法回滚，请确认目标环境。         │
├──────────────────────────────────────────────────────────┤
│  [ 取消 ]          [ 在 SQL 标签打开 ]  [ 应用到 测试 ]    │
└──────────────────────────────────────────────────────────┘
```

- **PostgreSQL 17 适配**：弹窗自动隐藏 MySQL 专属字段（引擎/字符集/行格式/自增起始值），展示可编辑的「表名」「表注释」，并以只读说明提示“PostgreSQL 字符集在数据库级固定，表级不可修改”及只读表空间/RLS 信息。
- **自洽提交闭环（严格遵守 1.0 安全门控）**：
  - 弹窗内实时调用 `plan_single_table_ddl` 渲染 `ReadOnlySqlCodeView` 预览与风险标签；
  - 仅含 1.0 白名单低风险变更（如修改表注释、修改 MySQL 表默认字符集/排序规则、修改 `AUTO_INCREMENT`）且非只读保护时，主按钮为 **`应用到 <环境名>`**（点击执行标准 `apply_single_table_ddl_plan` 并在成功后自动刷新该表打开标签的 `schemaSnapshot` 与左侧树）；
  - 若包含高风险变更（重命名表、改存储引擎、改行格式、勾选 `CONVERT TO`），主按钮自动降级为 **`在 SQL 标签打开 DDL`**，将确定性 SQL 发送至新 SQL 标签人工审阅执行；
  - 若目标表当前在主区打开且存在未提交的列/索引草稿，弹窗提供提示并可选择「先仅应用表属性」或「加入当前表结构草稿一起审查」。

#### 右侧检查器（`TableSchemaInspectorView`）聚焦「选中列 / 选中索引属性 + 表约束」

- **顶部栏**：标题 `列与表属性` + 轻量按钮 **`编辑表属性…`**（唤起上述弹窗） + 关闭按钮 `✕`。
- **选中列属性区（可编辑，双向绑定 `TableSchemaDraftState`）**：
  - 基本信息：列名、数据类型、非空 Checkbox、默认值、多行注释；
  - **字符集与排序规则覆写**（拆分为两个独立下拉，仅字符串列启用）：
    - MySQL：**字符集**（默认显示 `继承表默认 (utf8mb4)`） + **排序规则**（动态联动）；
    - PostgreSQL：**排序规则（COLLATE）**（默认显示 `继承数据库默认`）；
    - 当已有列的 charset/collation 与表级默认一致且未显式修改时，UI 展示为「`继承表默认`」，消除重复噪声。
  - 附加属性（MySQL: `AUTO_INCREMENT`、`ON UPDATE`、生成列只读；PG: `IDENTITY`、`STORAGE`）。
- **表级约束与元信息区（只读）**：表存储摘要、外键列表、CHECK 约束、触发器、1.0 未覆盖提示。

### 5.4 Rust 引擎、FFI 与 DDL 计划闭环设计

所有表级属性修改与列/索引修改**共用同一份 `TableSchemaDraft`**，共享撤销栈、底部 DDL 预览抽屉、风险门控、漂移检测与关闭保护。

#### 1. 领域模型扩展（`engine/crates/domain/src/schema.rs`）

```rust
/// Draft specification for altering table-level properties (`MySQL` & `PostgreSQL`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftAlterTable {
    /// New table name when renaming (without schema/db prefix).
    pub new_name: Option<String>,
    /// `Some(None)` clears comment; `Some(Some(s))` sets comment; `None` unchanged.
    pub comment: Option<Option<String>>,
    /// MySQL-only table storage engine (e.g. `InnoDB`).
    pub engine: Option<String>,
    /// MySQL-only table default character set (e.g. `utf8mb4`).
    pub charset: Option<String>,
    /// MySQL-only table default collation (e.g. `utf8mb4_0900_ai_ci`).
    pub collation: Option<String>,
    /// MySQL-only: `false` -> `DEFAULT CHARACTER SET ...` (future columns only);
    /// `true` -> `CONVERT TO CHARACTER SET ...` (rewrites existing string columns, High risk).
    pub convert_existing_columns: bool,
    /// MySQL-only `ROW_FORMAT` (e.g. `DYNAMIC`, `COMPACT`, `COMPRESSED`, `REDUNDANT`).
    pub row_format: Option<String>,
    /// MySQL-only `AUTO_INCREMENT` next value.
    pub auto_increment: Option<u64>,
}
```

- `TableSchemaDraft` 新增字段：`pub alter_table: Option<DraftAlterTable>`（空草稿为 `None`）。
- `DialectTableMeta::MySql` 补充采集 `auto_increment: Option<u64>`（来自 `information_schema.TABLES.AUTO_INCREMENT`），便于检查器展示当前自增值并在用户修改时生成准确 diff。
- `DdlStepTargetKind` 新增枚举项：`AlterTable`。
- `compute_schema_snapshot_digest` 将 `table_meta`（engine、charset、collation、row_format、tablespace）纳入摘要计算，确保表级属性并发漂移可被 `apply_single_table_ddl_plan` 准确拦截。

#### 2. 确定性 DDL 生成与 1.0 风险分级（`engine/crates/runtime/src/schema/plan.rs`）

| 变更项 | MySQL 8.4 生成 SQL | PostgreSQL 17 生成 SQL | 风险等级 | 1.0 执行资格 |
| :--- | :--- | :--- | :-: | :--- |
| **修改表注释** | `ALTER TABLE \`db\`.\`t\` COMMENT = '...'` | `COMMENT ON TABLE "s"."t" IS '...'`（清空为 `IS NULL`） | `Low` | **`ExecutableWhitelist`**（可直接提交） |
| **修改 MySQL 表默认字符集 / 排序规则**（不转换已有列） | `ALTER TABLE \`db\`.\`t\` DEFAULT CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_ai_ci` | 不适用（UI 禁用） | `Low` | **`ExecutableWhitelist`**（仅改表元数据，不锁表重建数据） |
| **修改 MySQL `AUTO_INCREMENT` 起始值** | `ALTER TABLE \`db\`.\`t\` AUTO_INCREMENT = 1000` | 不适用 | `Low` | **`ExecutableWhitelist`** |
| **MySQL 转换已有列字符集**（勾选 `CONVERT TO`） | `ALTER TABLE \`db\`.\`t\` CONVERT TO CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_ai_ci` | 不适用 | `High` | **`PlanOnlyHighRisk`**（可能重建表、锁表或截断数据，发往 SQL 标签执行） |
| **修改存储引擎 / 行格式** | `ALTER TABLE \`db\`.\`t\` ENGINE = InnoDB` / `ROW_FORMAT = DYNAMIC` | 不适用 | `High` | **`PlanOnlyHighRisk`**（全表重建风险） |
| **重命名表** | `RENAME TABLE \`db\`.\`old\` TO \`db\`.\`new\`` | `ALTER TABLE "s"."old" RENAME TO "new"` | `High` | **`PlanOnlyHighRisk`**（影响所有引用方与视图/外键） |

> **步骤执行顺序保证**：
> 若同一次草稿既包含列/索引变更，又包含「重命名表」，`RENAME` 语句**必须排在最后一步**，避免前序 `ALTER TABLE` 找不到旧表名；且整份计划因含 `High` 风险步骤，整体降级为 `PlanOnlyHighRisk`，由用户在 SQL 标签审阅执行。

#### 3. 底部汇总、预览抽屉与关闭保护联动

- **底栏左侧汇总药丸**：`TableSchemaDraftState.summaryBadgeText` 增加表属性维度，例如：
  - 仅改表属性：`~表属性`
  - 同时改列与表属性：`+1 列 · ~表属性`
- **底部 DDL 预览抽屉**：
  - 支持展示 `AlterTable` 步骤摘要（如 `修改表注释`、`修改表默认字符集 (utf8mb4 / utf8mb4_0900_ai_ci)`、`重命名表 orders → orders_v2`）；
  - 点击该步骤可自动展开右侧检查器并聚焦「表属性」分区；
  - 支持点击单步撤销按钮（`↩`）将对应 `alter_table` 变更回退（或清空 `draft.alterTable`）。
- **关闭标签 / 刷新保护**：`TableSchemaDraftState.isEmpty` 自动纳入 `alterTable?.isEmpty != false`，确保未提交的表级属性修改受 `CloseProtectionDecision` 与 `⌘R` 刷新二次确认保护。

---

## 6. 文档同步与分阶段落地计划

按照 `AGENTS.md` 文档权威顺序与小步原子 Commit 原则，建议按以下 4 个阶段落地：

### 阶段 1：上游文档同步（Commit 1）
- 同步更新 `blueprint.md`（§7.2 白名单补充表注释与默认字符集元数据变更）、`DESIGN.md`（§4.2 结构页 7 列布局与统一单元格交互规范）、`docs/schema-designer-design.md`（补充 `DraftAlterTable` 契约）。

### 阶段 2：Rust 引擎与 FFI 扩展（Commit 2）
- `engine/crates/domain/src/schema.rs`：新增 `DraftAlterTable`、`DdlStepTargetKind::AlterTable`、`DialectTableMeta::MySql.auto_increment`，扩展 `TableSchemaDraft` 与 `compute_schema_snapshot_digest`。
- `engine/crates/mysql/src/schema.rs`：补充采集 `TABLES.AUTO_INCREMENT`。
- `engine/crates/runtime/src/schema/plan.rs`：实现 `emit_alter_table_sql`（MySQL 8.4 + PostgreSQL 17）、风险分级、`RENAME` 末位排序，补齐双引擎单元测试。
- `engine/crates/ffi/src/schema_types.rs` + `./scripts/gen-bindings.sh` + Swift Bridge 模型映射。

### 阶段 3：网格 `非空` Checkbox 改造与统一单元格交互（Commit 3）
- `GridTableViewViews.swift`：
  - `TableRayGridCellView` 新增居中原生 Checkbox（`setCheckbox(checked:enabled:onToggle:)`）与 `isPickerChevronHit(at:)` 热区判定；
  - `TableRayGridTableView` 传递点击坐标。
- `StructureGridRepresentable.swift` / `StructureGridCoordinator+Cells.swift` / `StructureGridCoordinator+Editing.swift`：
  - 主网格精简为 7 列（移除 `charsetCollation` 与 `foreignKey` 列），`nullable` 改为 `notNull`（「非空」，`56pt` 居中 Checkbox）；
  - 统一“单击文本/空白区仅聚焦；点 Checkbox 本体直接切换；点 `↕` 热区一步展开菜单（含 `数据类型`）；已聚焦枚举列再单击/双击/Enter/Space 展开菜单”。
- `IndexGridCoordinator+Editing.swift`：同步对齐相同的两段式聚焦 + `↕` 热区交互规则。

### 阶段 4：字符集/排序规则目录、表属性编辑弹窗与可编辑列属性检查器（Commit 4）
- 新增 `SchemaCharsetCatalog.swift`（MySQL 字符集→排序规则动态二级联动字典、PG 排序规则列表、字符串列类型判定器）。
- 新增 `TablePropertiesEditSheet.swift`（表名、表注释、引擎、独立字符集/排序规则二级联动、`CONVERT TO`、行格式、`AUTO_INCREMENT` + 实时 `ReadOnlySqlCodeView` DDL 预览 + 1.0 白名单直接应用 / 高风险发 SQL 标签闭环）。
- 升级 `ObjectBrowserOutlineView.swift` & `ConnectedWorkspaceView.swift`：左侧对象树表名右键菜单新增 **`设计表结构`** 与 **`编辑表属性…`**。
- 升级 `TableSchemaInspectorView.swift`：聚焦可编辑「选中列属性（含字段级字符集/排序规则覆写）」+ 顶部「编辑表属性…」快捷按钮 + 只读表约束。
- `TableBottomFooterControls.swift`：底栏表元信息摘要支持点击唤起 `TablePropertiesEditSheet`。
- 补齐 `SchemaDraftHelpersTests.swift` 单元测试，运行 `./scripts/check.sh` 与双库实时验收测试，更新 `docs/plan-m3.md`。

---

## 7. 验收检查清单

| 编号 | 验收场景 | 预期结果 |
| :-: | :--- | :--- |
| V1 | 结构页 `非空` Checkbox 对齐（MySQL & PG） | PK 行（禁用勾选态）与普通行 Checkbox 垂直中轴线 **0px 偏移**；点空白区仅聚焦，点勾选框本体直接切换 |
| V2 | 未选中单元格单击防误触 | 单击未选中的文本/枚举/Checkbox 空白区仅选中该行并高亮蓝色聚焦框，**绝不弹出菜单或误改值** |
| V3 | 右侧 `↕` 热区一步展开 | 单击 `数据类型`、`索引类型` 等任意列的右侧 `↕` 图标，立刻选中该格子并一步展开下拉菜单 |
| V4 | `数据类型` 双路径编辑 | 点 `↕` 一步选常用类型；双击 / `Enter` / 直接打字进入 `NSComboBox` 自由改精度（如 `varchar(128)`） |
| V5 | 主网格精简与零横向滚动 | 结构页仅展示 7 个核心列，`1280×800` 窗口完整展示无需横向滚动 |
| V6 | 左侧右键与底栏唤起表属性弹窗 | 左侧表名右键「编辑表属性…」、底栏表摘要点击、检查器顶部按钮均可直接弹出 `TablePropertiesEditSheet`（未打开表时也能自动拉取快照） |
| V7 | 表级字符集 & 排序规则独立联动 | 在弹窗中独立切换 MySQL 字符集（如 `utf8mb4` → `ascii`），排序规则列表自动过滤并重置为新字符集默认排序规则，底部 DDL 实时更新 |
| V8 | 字段级继承与覆写区分 | 右侧检查器仅对字符串列启用字段级字符集/排序规则覆写，与表默认一致时显示「继承表默认」；PG 隐藏字符集仅保留可排序列的 `COLLATE` |
| V9 | 表级属性 1.0 安全门控 | 仅改表注释 / 表默认字符集可在弹窗走 1.0 白名单直接应用并自动刷新快照；改表名 / 引擎 / 勾选 `CONVERT TO` 正确标为 `High` 并降级为「在 SQL 标签打开 DDL」 |
| V10 | 自动化门禁与双库实测 | `./scripts/check.sh` 100% 通过（0 SwiftLint 违规、0 Rust 告警、UniFFI 零漂移），MySQL 8.4 & PostgreSQL 17 实时 `ALTER TABLE` 验收通过 |
