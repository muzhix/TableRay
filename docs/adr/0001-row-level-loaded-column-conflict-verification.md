---
status: accepted
---

# 图形编辑并发提交采用整行已加载列复核

在图形表格批量提交（`RowChangePlan`，含修改行与删除行，适用于 1.0 双引擎 MySQL 8.4 InnoDB 与 PostgreSQL 17 主键表）时，核心引擎在独立短事务内按主键升序执行 `SELECT <已加载非生成列> FROM <qualified_table> WHERE <pk> FOR UPDATE` 回读当前行，并在引擎侧按 `TypedValue` 原始语义逐列复核该行**所有已加载非生成列**（仅跳过用户未修改的 `Unloaded` 超长列）；全部一致后仅对被修改列执行 `UPDATE <qualified_table> SET <changed_cols> WHERE <pk>`，对删除行执行 `DELETE FROM <qualified_table> WHERE <pk>`。任一行不匹配（或目标行已被他会话提前删除，报 `RowAlreadyDeleted`）即回滚整批，并直接用回读到的当前值返回三值冲突记录。

## Considered Options

- **仅复核被修改列**：可减少由 `updated_at` 等高频字段引发的冲突提示，但会遗漏跨字段业务冲突（例如用户编辑订单 `remark` 期间，另一会话已将该订单 `status` 改为 `cancelled`），导致在错误业务状态下静默写入。
- **单条 `UPDATE ... WHERE <all_loaded_cols>` 靠受影响行数判定**：将宽表全部列拼入 `WHERE` 子句在 `FLOAT/DOUBLE/JSON/NULL` 上易受 SQL 隐式类型转换干扰，且冲突时无法直接获取当前值，仍需额外查询。
- **事务内主键 `SELECT ... FOR UPDATE` 回读 + 引擎侧 `TypedValue` 全已加载列比对 + 仅更新改动列（采纳）**：兼顾跨字段冲突捕获、跳过未修改超长列、规避 SQL 隐式比较误差，并一次拿到三值冲突所需的实时 `current_value`。

## Consequences

- 数据库客户端无需猜测业务字段间的因果依赖，能稳定兜住 T02 跨字段并发冲突场景。
- 当表存在后台高频更新字段（如心跳时间戳、浏览计数）时，用户更可能遇到冲突弹窗；界面需清晰展示具体发生变化的列名及原值/当前值/拟写值，让用户快速判断并刷新重编辑。
