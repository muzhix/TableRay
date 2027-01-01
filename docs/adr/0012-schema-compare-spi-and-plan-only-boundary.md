# ADR-0012: 跨环境结构比较的方言 SPI、T04/T05 边界与 `PlanOnly` 离线一致性契约

- **状态**：已采纳（`2027-01-01`）
- **关联文档**：[blueprint.md](../../blueprint.md) §1.2、§7 · [dev-landing.md](../../dev-landing.md) §5.1、§8.5 · [GLOSSARY.md](../../GLOSSARY.md) · [plan-m5.md](../plan-m5.md)

## 背景

TableRay 在 M3/M4 已交付通过全量回归的单表结构设计执行管线（`TableSchemaDraft → SingleTableDdlPlan`，`runtime/src/schema/plan.rs`），在 M5 需进一步交付跨环境结构比较（`T05`，MySQL 8.4 ↔ 8.4、PostgreSQL 17 ↔ 17）。同时必须满足三项工程约束：

1. 仓库 7-Crate DAG 严格禁止 `tableray-runtime` 依赖 `tableray-mysql` 或 `tableray-postgres`；
2. 同一份序列化 `DatabaseSchemaSnapshot` 经桌面端（UniFFI）与无界面 `tableray-acceptance` 产出的规范化差异、风险分级、依赖顺序与迁移 SQL（去时间戳）必须字节级一致；
3. 跨环境比较涉及生产/只读环境（`Protected` / `ReadOnlyGuard`），1.0 禁止跨环境直写，且不得因展示字段变更或本地落盘违反安全护栏承诺。

## 决策

1. **方言规范化与迁移 SQL 发射收敛为 `tableray-domain` 纯同步 SPI**：在 `tableray-domain` 定义零 I/O 的 `DialectNormalizer` 与 `DialectSqlEmitter` trait，由 `tableray-mysql` 与 `tableray-postgres` 各自实现，并在 `tableray-ffi` 与 `tableray-acceptance` 初始化 `CoreEngineFacade` 时统一注入；通用差异树、候选改名配对、依赖排序与迁移包渲染全部由 `tableray-runtime` 单源编排，Swift 侧只读消费与回传勾选 ID。
2. **1.0 保持 T04 与 T05 共享快照和 SQL 原语，不强行重写 T04 编排**：保留 M3/M4 已验证的 `SingleTableDdlPlan` 原位执行链路零破坏，抽离标识符引用、默认值格式化、列定义片段等共享方言原语；T05 独立采用 `DatabaseSchemaSnapshot → DialectNormalizer → SchemaDiff → MigrationPlan` 管线，避免在 0.9 阶段为重写 1,400+ 行既有 DDL 编排引入回归风险。
3. **严格版本门控、身份/展示分离与双绑定模式**：
   - `diff_snapshots` 入口硬拒绝跨异构方言与跨主次版本（仅放行 MySQL `8.4.x ↔ 8.4.x`、PostgreSQL `17.x ↔ 17.x` 补丁号差异）；
   - 将 `CompareEndpointIdentity`（纯身份/修订号/方言版本锚点）与 `CompareEndpointDisplay`（名称/环境标签/安全护栏）解耦，展示属性不参与结构摘要与离线字节级比对；
   - `prepare_migration_plan` 显式区分 `PlanBindingMode::OnlineProfiles`（校验实时 `config_revision`）与 `PlanBindingMode::OfflineSnapshots`（离线黄金样本无库纯函数校验）；
   - `MigrationPlan` 固定 `PlanOnly`（`ExportOnly`），且任一端点为 `Protected` 或 `ReadOnlyGuard` 时禁止自动将快照与计划写入本地 SQLite。

## 备选方案与取舍

- **在 M5 将 T04 重构合流进 `SchemaDiff → MigrationPlan`**：概念更单一，但 T04 存在原位短事务直执、重命名表后身份切换、`TableSchemaDraft` 字段级变更标记等强耦合交互，M5 重写收益远小于回归成本；保留共享原语并在未来 1.x 开放跨环境受控执行时再评估统一编排。
- **在 `tableray-runtime` 内硬编码 MySQL/PG 规范化逻辑**：会复制双驱动内省语义并与 7-Crate 分层冲突，未来新增方言无法扩展，故改走 `tableray-domain` SPI。
