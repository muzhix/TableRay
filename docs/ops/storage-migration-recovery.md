# TableRay 本地 SQLite 存储迁移与故障救援手册（`M5-10`）

> 适用范围：TableRay macOS 桌面端及无界面核心引擎使用的本地单文件 SQLite 状态库（`tableray.db`）。
> 渠道隔离目录：
> - Debug：`~/Library/Application Support/TableRay-Debug/tableray.db`
> - Beta：`~/Library/Application Support/TableRay-Beta/tableray.db`
> - Release：`~/Library/Application Support/TableRay/tableray.db`

---

## 1. 格式版本演进与不可变迁移规则

- 每次格式演进仅追加新的不可变迁移脚本（`V001` ～ `V005`），绝不修改已发布的旧版脚本；
- 当前最新格式版本：`PRAGMA user_version = 5`（`V005__m5_schema_compare_indexes.sql`）；
- 安全护栏数据隔离承诺：任一端为 `Protected` 或 `ReadOnlyGuard` 的跨环境结构快照与迁移计划**不自动写入** `tableray.db`；连接凭据始终仅存 macOS Keychain，绝不入库。

| 版本 | 迁移脚本 | 主要增量 |
|---:|---|---|
| `v1` | `V001__init.sql` | 基础表（`connection_profiles`、`workspace_layouts`、`schema_snapshots`、`change_plans`、`task_jobs`、`execution_receipts`、`verification_items`、`query_history`、`format_migrations`） |
| `v2` | `V002__sidebar_queries_and_history_enrichment.sql` | 收藏查询、最近打开 SQL 文件与历史检索索引 |
| `v3` | `V003__m3_plan_and_receipt_indexes.sql` | 执行计划与回执索引、计划唯一性约束 |
| `v4` | `V004__m4_import_resume_metadata.sql` | CSV 导入续传元数据列 |
| `v5` | `V005__m5_schema_compare_indexes.sql` | 结构快照时间索引与跨环境迁移计划检索索引 |

---

## 2. 升级前自动备份机制

当启动检测到 `0 < PRAGMA user_version < CURRENT_SCHEMA_VERSION` 时：

1. 引擎在开启迁移事务前，自动在同目录复制完整备份文件：`tableray.db.bak-v<old>-<unix_ts>`，并强制设置文件权限为 `0600`；
2. 全部待升级版本脚本在单个 SQLite 事务内按序执行，写入 `format_migrations`（记录 `schema_version`、`applied_at`、`backup_uri`、SQL 文本 SHA-256 校验和）并原子更新 `PRAGMA user_version`；
3. 若任一步迁移失败，SQLite 事务完整回滚，`PRAGMA user_version` 维持原值，且 `tableray.db.bak-v<old>-<unix_ts>` 保持完好。

---

## 3. 降级保护（高版本库零改写拒写）

当用户回退安装旧版 TableRay 并指向由新版生成的 `tableray.db` 时：

1. 启动入口首先以 **`SQLITE_OPEN_READ_ONLY` 只读模式**读取 `PRAGMA user_version`（**早于任何读写打开或 `PRAGMA journal_mode = WAL` 切换**）；
2. 若检测到 `user_version > CURRENT_SCHEMA_VERSION`（例如 `v99`），立即报错拒绝打开并提示升级至新版 TableRay；
3. 原数据库文件保持**逐字节 SHA-256 零修改**，同目录不产生 `-wal` / `-shm` 伴生文件。

---

## 4. 人工故障救援步骤

若因磁盘空间耗尽或极端断电导致迁移中断：

1. **完全退出 TableRay**，确保无残留进程占用数据库文件；
2. 进入对应渠道数据目录，核对最新的 `tableray.db.bak-v<old>-<unix_ts>` 备份文件完整性：
   ```bash
   sqlite3 tableray.db.bak-v4-<ts> "PRAGMA integrity_check;"
   ```
3. 将异常主文件及 WAL 伴生文件移出归档（切勿直接删除以便排障）：
   ```bash
   mv tableray.db tableray.db.broken.$(date +%s)
   rm -f tableray.db-wal tableray.db-shm
   ```
4. 从备份恢复并确认 `0600` 权限：
   ```bash
   cp tableray.db.bak-v4-<ts> tableray.db
   chmod 600 tableray.db
   ```
5. 清理足够磁盘空间后重新启动 TableRay；如需导出无密码连接清单用于全新目录重建，可在恢复后使用「设置 / 连接中心 → 导出无密码配置包」。
