# ADR-0013: 方言 SQL 转储 SPI、多格式流式导出编解码槽与网格 Copy As 统一契约

- **状态**：已采纳（`2027-01-01`）
- **关联文档**：[blueprint.md](../../blueprint.md) §8、§11、§12 · [dev-landing.md](../../dev-landing.md) §5.1、§8.6 · [GLOSSARY.md](../../GLOSSARY.md) · [table-export-design.md](../table-export-design.md) · [ADR-0012](0012-schema-compare-spi-and-plan-only-boundary.md)

## 背景

TableRay 在 M3 交付了基于 `TypedValue`、有界背压与 `0600` 原子替换的流式 CSV / JSON 导出底座，但在真实日常研发与交付场景下仍存在三类高频短板：

1. 缺少针对 MySQL 8.4 与 PostgreSQL 17 的单表/多表 **SQL 脚本导出与快捷转储**（仅结构 / 仅数据 / 结构与数据、单行与批量 Extended Insert、一致性只读快照与未覆盖对象诚实声明）；
2. 数据网格 `Copy As` 仅支持单格原值与单行 JSON，且 `ExportScope::Selection` 在运行时未回读 `Unloaded` 超长单元格；
3. CSV / JSON 缺少 `UTF-8 BOM`、自定义分隔符/换行符、二进制 `Hex / Base64` 与 JSON Pretty Print 等常见交换选项，同时必须严守 7-Crate 单向依赖（`tableray-runtime` 绝不依赖任何数据库驱动 crate）。

## 决策

1. **在 `tableray-domain` 定义零 I/O 的 `DialectSqlDumpEmitter` SPI**：沿用 ADR-0012 的适配器注入模式，由 `tableray-mysql`（`MySqlSqlDumpEmitter`）与 `tableray-postgres`（`PostgresSqlDumpEmitter`）各自实现方言级 SQL 转储头文件、会话前置/收尾语句、单表 DDL（并返回 `UncoveredItem` 清单）、`TypedValue` 字面量精确转义、`INSERT`（单行 / 批量 Extended / 容错忽略）及 `Copy As` 的单行 `UPDATE` 语句；在 `tableray-ffi` 与 `tableray-acceptance` 启动时统一注入 `CoreEngineFacade`。
2. **多表全量导出采用只读可重复读快照而非表锁**：当导出范围为全表或多表且启用一致性快照时，在独立 `Browse` 会话分别开启 MySQL `SET SESSION TRANSACTION ISOLATION LEVEL REPEATABLE READ; START TRANSACTION WITH CONSISTENT SNAPSHOT, READ ONLY;` 与 PostgreSQL `BEGIN TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY;`，保证跨表时间点一致且不阻塞线上写入。
3. **坚持 `0600` 原子落盘与长值回读完整性，不提供不安全的原地 `Append`**：所有导出（CSV / TSV / JSON / NDJSON / SQL 脚本，含单表与多表合并单文件）统一经同目录 `0600` 临时文件 + `sync_all()` + 原子 `rename` 落盘；`ExportScope::Selection` 若携带 `unloaded_locators`，在写入前按 `RowIdentity` 经 `Browse` 会话补拉完整原始 `TypedValue`（行已删或缺失凭据则显式报错，绝不静默写出截断预览）。
4. **网格 `Copy As` 与文件导出共享同一引擎层 `TypedValue` 与方言编码逻辑**：新增 `format_rows_copy_as` 引擎接口，由 Rust 核心统一完成 SQL `INSERT` / `UPDATE`、TSV（三态）、CSV、JSON 与 Markdown 表格序列化，避免 Swift 壳层复制方言转义规则。

## 备选方案与取舍

- **把 SQL 导出拆分为无选项直出工具与独立数据传输向导两套 UI**：会割裂用户心智；TableRay 改为对象树右键提供「转储 SQL 文件（仅结构 / 结构与数据）」一键快捷预设，同时在统一渐进式 `ExportSheetView` 中开放细粒度 SQL 选项，两者复用同一条引擎流式管线。
- **在 Swift 壳层自行拼接 `Copy As -> SQL INSERT / UPDATE`**：会导致 MySQL 与 PostgreSQL 转义语义（如反斜杠、`\0`、`bytea`、大整数、`NULL` vs `""`）在双端漂移，故统一收口到引擎 SPI。
