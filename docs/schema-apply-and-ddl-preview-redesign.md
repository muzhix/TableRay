# 单表结构原位分层确认直执与 DDL 预览 Popover 设计方案

> 关联上游文档：[blueprint.md](../blueprint.md) §7.2、[DESIGN.md](../DESIGN.md) §4.2 / §6.1、[schema-designer-design.md](schema-designer-design.md)、[structure-grid-and-table-properties-design.md](structure-grid-and-table-properties-design.md)。

## 1. 背景与痛点

此前 1.0 单表结构设计器将所有已有列修改（哪怕仅改列默认值或注释）、删列、删索引、重命名表等一刀切划为 `PlanOnlyHighRisk` 并引导「在 SQL 标签打开」执行，带来三个明显体验断点：

1. **跨标签割裂与残留暂存**：在新建 SQL 标签执行完 `ALTER TABLE` 后，回到原表标签仍处于「未写入」暂存态且快照未刷新，用户被迫手动放弃草稿再刷新，极易产生是否生效的困惑。
2. **预览形态割裂**：底栏左侧只读 `DDL` 已采用点击外部即关的轻量 Popover（`TableDdlPopoverView`），而右侧 `DDL 预览` 仍使用占高 200+ pt 的底部内嵌抽屉，挤压主表网格高度且风格不统一。
3. **DDL 生成细节缺陷**：
   - 字符串列设置纯数字默认值（如 `varchar(32)` 填 `1`）未加单引号（`DEFAULT 1` 而非 `DEFAULT '1'`）；
   - MySQL 列未覆写字符集/排序规则时仍输出冗余的 `CHARACTER SET ... COLLATE ...`；
   - MySQL 列仅修改默认值时仍输出整列 `MODIFY COLUMN`，未能采用无锁 `INSTANT` 的 `ALTER COLUMN ... SET/DROP DEFAULT`。

## 2. 核心原则

- **全流程原位闭环，不提供「在 SQL 标签打开」**：结构页、索引页、DDL 预览气泡、只读 DDL 气泡与表属性弹窗均**移除「在 SQL 标签打开」**入口，仅保留轻量的 `复制 DDL` 供外部提单/留档。
- **分层风险确认 + 引擎 4 道硬护栏**：所有图形单表结构变更统一经引擎专用 `Apply` 会话原位执行，受以下 4 道硬护栏保护：
  1. 同表数据视图存在未提交 `EditDraft` 时硬阻断；
  2. 执行前重采 `TableSchemaSnapshot` 并校验 `config_revision` 与 `schema_digest`（漂移即作废旧计划并刷新最新结构）；
  3. 引擎层强制校验 `SafetyProfile`、`VerificationItem` 门控、`Protected` 目标库名确认以及中/高风险 `risk_confirmed` 显式勾选；
  4. `Write-Before-Act` 持久化 `task_jobs` 与 `execution_receipts`，断线未知提交自动落盘 `Object` 级 `VerificationItem`；成功后按 `post_apply_target`（含重命名表后的新表名）自动回读快照、清空本地草稿并刷新表格/对象树。

## 3. 单表 DDL 风险分级与执行资格矩阵

`DdlExecutionEligibility` 收敛为三态：

| 资格枚举 | 风险级别 | 覆盖变更 | `Standard` 环境 | `Protected` 环境 | `ReadOnlyGuard` |
|---|---|---|---|---|---|
| `DirectLowRisk` | `Low`（低风险） | 新增可空/有默认值列、新增常规 B-Tree 索引、仅改列注释、仅改列默认值、改表注释、MySQL 仅改表默认字符集/排序规则（不 `CONVERT`）、改 `AUTO_INCREMENT` | 点「提交修改 (`⌘↵`)」**原位直接执行** | 自动弹出 `DDL 预览` Popover，核对 SQL 并输入库名后原位执行 | `BlockedByPolicy` |
| `ConfirmRequired` | `Medium`（中风险） | 新增 `NOT NULL` 无默认值列、新增 `UNIQUE` / 非常规索引（`FULLTEXT` / `SPATIAL` / `GIN` / `GiST` / PG `CONCURRENTLY`）、修改列可空性（`NULL ↔ NOT NULL`）、修改列字符集/排序规则 | 自动弹出 `DDL 预览` Popover，展示风险提示并**勾选确认**后原位执行 | 同左 + 输入目标库名后原位执行 | `BlockedByPolicy` |
| `ConfirmRequired` | `High`（高风险） | 修改列数据类型、重命名列、删除列、删除索引、重命名表、切换存储引擎、MySQL `CONVERT TO CHARACTER SET`、修改行格式 | 自动弹出 `DDL 预览` Popover，显式警示不可逆/锁表风险，**勾选高风险确认**后原位执行 | 同左 + 输入目标库名后原位执行 | `BlockedByPolicy` |
| `BlockedByPolicy` | 任意 | `ReadOnlyGuard` 护栏 | — | — | 仅预览与复制 DDL，禁止执行 |

### 关键引擎行为

- **`WriteApproval.risk_confirmed`**：引擎在 `apply_single_table_ddl_plan_inner` 中对 `ConfirmRequired` 计划强制要求 `approval.risk_confirmed == true`，否则直接返回 `Permission` 错误拒绝执行。
- **PostgreSQL `CONCURRENTLY` 原生执行**：`DdlPlanStep` 新增 `requires_non_tx: bool`；执行阶段先在 PG 短事务内原子提交常规步骤，随后在事务外（autocommit）独立执行 `requires_non_tx == true` 的 `CONCURRENTLY` 步骤，并在 `transaction_notice` 显式告知「该步骤将在事务外执行，失败不会回滚且可能遗留 `INVALID` 索引」。
- **表重命名身份跟踪**：`SingleTableDdlPlan` 新增 `post_apply_target: ObjectIdentity`（表改名时指向新表名）；执行成功后按 `post_apply_target` 回读 `TableSchemaSnapshot`，前端同步更新已打开表标签的 `ObjectIdentity`、标签名及左侧对象树。

## 4. `DDL 预览` 轻量 Popover 与界面统一

- 移除底部抽屉 `TableDdlPreviewDrawer`，替换为锚定在底栏 `{} DDL 预览` 按钮上方的 **`TableDdlPreviewPopoverView`**（`.popover(..., arrowEdge: .top)`，点击外部或按 `Esc` 即关），尺寸 `760 × 440`。
- 视觉与左侧 `TableDdlPopoverView` 完全对齐：复用 `ReadOnlySqlCodeView`（13pt 等宽 + 行号槽 + 语法高亮）、统一 36pt 底栏与平铺按钮。
- **组件布局**：
  - 顶栏（32pt）：`{} DDL 预览` + 风险徽标（`低风险` / `中风险` / `高风险`）+ 一句话执行状态；
  - 主体：左侧 `232pt` 紧凑变更清单（点击高亮定位对应行、`↩` 单步撤销、展示风险原因）+ 右侧 `ReadOnlySqlCodeView`；
  - 条件确认区（仅 `ConfirmRequired` 或 `Protected` 显示）：风险说明 + 勾选框「我已核对上述 DDL，知晓潜在锁表或数据不可逆风险」+（`Protected` 时）目标库名输入框；
  - 底栏（36pt）：左侧仅保留 `复制 DDL`、`自动换行` + 方言事务简短提示；右侧唯一主按钮 `提交到「〈环境〉」` / `确认执行到「〈环境〉」`。
- **全表设计界面去「在 SQL 标签打开」**：
  - `TableSchemaFooterActions`：仅保留 `提交修改`（`DirectLowRisk + Standard`）或 `审查并提交`（`ConfirmRequired` 或 `Protected`，点击/`⌘↵` 弹出 `DDL 预览` Popover）；
  - `TablePropertiesEditSheet`：移除底部「在 SQL 标签打开 / 在 SQL 标签打开 DDL」，在预览区提供 `复制 DDL`，底部统一由 `取消` + `应用到「〈环境〉」` 原位执行（含中/高风险勾选与 `Protected` 库名确认）；
  - `TableDdlPopoverView`：移除「在 SQL 标签打开」，精简为 `复制`、`自动换行`、`刷新` + 右侧元数据摘要。

## 5. DDL 生成质量修复与手写 SQL 后台刷新

1. **列类型感知默认字面量引号**：仅对数值类（`int/bigint/smallint/tinyint/mediumint/decimal/numeric/float/double/real/bit`）与布尔类保留无引号字面量，其余类型（`varchar/char/text/enum/set/date/datetime/timestamp/time/json/uuid` 等）统一单引号转义输出。
2. **MySQL 继承字符集去噪**：`DraftAlterColumn` 新增 `charset_changed` / `collation_changed` 或在构造时对与表默认一致且未修改的字符集/排序规则置空，避免在 `MODIFY/CHANGE COLUMN` 中输出冗余 `CHARACTER SET ... COLLATE ...`。
3. **MySQL 仅改默认值无锁语法**：当列仅 `default_changed == true`（且未改名、类型、可空、字符集/排序规则、注释、extra）时，生成 `ALTER TABLE \`db\`.\`tbl\` ALTER COLUMN \`col\` SET DEFAULT ...`（清空时为 `DROP DEFAULT`），自动落入 `Low` / `DirectLowRisk`。
4. **独立 SQL 标签手写 DDL 后台刷新兜底**：在独立 SQL 标签执行含 `ALTER TABLE` / `CREATE INDEX` / `DROP INDEX` / `RENAME TABLE` / `COMMENT ON` / `CREATE TABLE` / `DROP TABLE` 的语句并成功后，后台静默刷新同库已打开且无本地草稿的表标签快照（若有本地草稿则保留草稿并提示「检测到外部结构更新」），同时按需刷新左侧对象树。
