# TableRay M2 阶段（0.1 只读自用）实机验收指南

> 面向 Apple Silicon（`arm64`）macOS 15.0+ 本机：逐步骤完成 M2 阶段（`S6` + `T01` + `T03`）的**命令行自动化门禁验收**、**双引擎真实契约回归**、**实体桌面完整只读交互验收**以及 **连续 7 天只读自用（`M2-10`）**，并给出进入 M3（0.3 编辑与导出 · 首卡 `D07`）前的最终 Go / No-Go 签收清单。

| 元信息 | 内容 |
|---|---|
| **适用阶段** | `M2 · 只读自用（0.1）`（含 `S6`、`T01`、`T03` 与 `M2-10` 7 天自用） |
| **目标环境** | Apple Silicon（`arm64`）· macOS `15.0+` · Xcode `26+` · Rust `1.101.0` · Docker/OrbStack |
| **依据文档** | [blueprint.md](../../blueprint.md)（§4–§6, §9–§10, §14 M2） · [DESIGN.md](../../DESIGN.md)（§3–§8） · [plan-m2.md](../plan-m2.md) · [ADR-0010](../adr/0010-textkit2-sql-editor-and-treesitter-highlighting.md) · [T01.md](../acceptance/T01.md) · [T03.md](../acceptance/T03.md) |
| **数据安全红线** | 第一、二部分验收全程仅使用离线合成数据与本机 Docker 临时容器（`mysql:8.4.4` / `postgres:17.2`），**严禁连接个人生产库或读取 TableRay 渠道服务之外的个人 Keychain 条目** |

---

## 0. M2 验收总览（5 大模块 + 达标红线）

| 验收模块 | 对应文档/卡片 | 验收方式 | 必过红线 |
|---|---|---|---|
| **1. 工程质量、SQLite 地基与零豁免审计** | `M2-01` / `M2-06` / `check.sh` | 自动化命令 | Rust 6 项全绿（`cargo-deny` 0 漏洞豁免、`domain` 零 `rusqlite`、31/31 单测）+ `swiftformat` + `swiftlint --strict` 0 违例（含 `no_cmd_s_for_db_commit`）+ 19/19 Swift 测试全绿 |
| **2. `S6` TextKit 2 编辑器基准** | `M2-00` / `ADR-0010` | 自动化 Release 基准 | 10,001 行 SQL 编辑 `P95 ≤ 16 ms`、可视区高亮 `P95 ≤ 40 ms`、`UndoManager` 零污染、中文 IME 组合态拦截 `⌘Return` |
| **3. 双库 `T01` / `T03` 契约全量回归** | `M2-02` / `M2-04` / `M2-07` / `M2-09` | 自动化命令（Docker 双库） | `./scripts/test-dbs.sh --all` 5 套全绿（`S3a` / `S3b` / `D02` / `D04` / `M2-T01/T03`），0 残留物理会话 |
| **4. 实体桌面只读完整闭环** | `M2-03` / `M2-05` / `M2-08` | 实体桌面操作（路径 A–D） | 连接中心五类诊断 + 四档 TLS 零降级 + 无密码导入导出；对象树延迟展开 + 10 次同名表消歧 + 稳定键分页 + 无损复制；多结果集部分失败保留 + PG `InTransactionAborted` 一键回滚 + 活动事务关闭保护 + `⌘S` 仅存本地文件 |
| **5. 连续 7 天日常只读自用与退回复盘** | `M2-10` | 7 个开发日实机自用 | 完整记录 7 天使用与全部切回旧工具的原因（`plan-m2.md §7.3`），无数据误写、凭据泄露或主线程冻结事故 |

---

## 1. 第一部分：命令行自动化验收（约 3 分钟）

请先确认 Docker Desktop 或 OrbStack 已启动，在仓库根目录依次执行以下 5 步，每步退出码必须为 `0`：

### 步骤 1：核对工具链与仓库资产

```bash
./scripts/doctor.sh
```

**核对要点**：
- `Apple Silicon arm64 host detected`、`Pinned Rust 1.101.0 active`、`cargo-deny installed`、`Xcode` / `Swift` / `swiftformat` / `swiftlint` 与 `icon/` 全部 7 项 `[OK]`；
- 末尾输出 `doctor.sh completed with 0 blocking issues.`。

### 步骤 2：重置并启动本机双引擎测试容器（含 `fixtures/m0` + `m1` + `m2`）

```bash
./scripts/dev-dbs.sh reset
./scripts/dev-dbs.sh status
```

**核对要点**：
- `tableray-m0-mysql`（`mysql:8.4.4`，`127.0.0.1:13306`）与 `tableray-m0-postgres`（`postgres:17.2`，`127.0.0.1:15432`）均为 `Up` 且已装载 `03-m2-init.sql` 夹具及临时 TLS 证书（`fixtures/.generated/certs/ca.crt` 与 `untrusted-ca.crt`）。

### 步骤 3：运行唯一权威门禁（Rust + macOS Swift 全轨）

```bash
./scripts/check.sh
```

**核对要点**：
1. `1/6 rustfmt`、`2/6 clippy -D warnings`；
2. `3/6 cargo-deny`：**`advisories ok, bans ok, licenses ok, sources ok`**（`engine/deny.toml` 已清零所有漏洞豁免）；
3. `4/6 check-boundaries.sh`（7-crate DAG、`tableray-domain` 零 `rusqlite`/`tokio`/`rustls`、`EngineClient*` 唯一 `TableRayBridge` 导入、`Bundle.main` 图标边界）；
4. `5/6 gen-bindings.sh --check`（UniFFI Swift 绑定 100% 零漂移）；
5. `6/6 cargo test --workspace`（**31/31** Rust 单元测试通过，含 SQLite 9 表建库、`0600` 权限、高版本 `v99` 拒写、修订号分级、无密码脱敏导出、双引擎词法切分）；
6. `swiftformat --lint`、`swiftlint lint --strict`（**46 个文件 `0 violations`**，覆盖 `no_cmd_s_for_db_commit` 等 4 条设计守卫）；
7. `swift test`（**19/19** 测试通过，含 `M2-00 S6`、`M2-03/M2-05` 及 M0/M1 回归）。

### 步骤 4：运行真实双库契约全量验收（含 `M2-T01/T03`）

```bash
./scripts/test-dbs.sh --all
```

> 也可单独复跑 M2 套件：`./scripts/test-dbs.sh --m2`

**核对要点（5 套全绿）**：
- `[S3a] PASS`、`[S3b] PASS`、`[D02] PASS`、`[D04] PASS`（M0/M1 零回归）；
- **`[M2/MySQL] PASS`**：五类 `test_connection` 诊断、`ReadOnlyGuard` 能力矩阵封顶、`sales_dev.orders` / `sales_test.orders` 10 轮消歧、keyset 稳定键分页、`UInt64::MAX` / `350.000100` / `>9 KiB` 多行中文 JSON 回读、无主键表 `UnstableNoPrimaryKey`、空表 vs `Permission` 区分、`sp_multi_ok` / `sp_multi_partial_fail` 多结果集部分失败保留、`USE` 与事务隔离、`Protected` 不落盘历史；
- **`[M2/Postgres] PASS`**：五类 `test_connection` 诊断、3 层延迟元数据（`database → schema → object`）、`tableray_m2.orders` / `audit_m2.orders` 10 轮消歧、keyset 分页与 `>9 KiB` JSON 回读、`$$` 与嵌套注释多语句部分失败保留 + `failed_line = 3`、`DO $$` 不误判事务、显式事务报错 `InTransactionAborted (25P02)` → `rollback_tx` 恢复、`search_path` 会话隔离；
- **`[M2-T01/T03] PASS`**（结束时活跃会话归零）。

### 步骤 5：构建 Release 应用并复测 `S6` Release 性能基准

```bash
./scripts/build-macos.sh --release
swift test --package-path apps/macos/Packages/TableRayApp -c release --filter S6SqlEditorTests
```

**核对红线**：
- `build-macos.sh (Release) succeeded`；
- `[S6-TextKit2] 10001 lines (20 rounds)`：`edit P95 ≤ 16.0 ms` 且 `highlight P95 ≤ 40.0 ms`，4/4 通过。

---

## 2. 第二部分：实体桌面交互验收（约 8～10 分钟）

保持 `./scripts/dev-dbs.sh reset` 容器运行，启动 Release 版原生应用：

```bash
open apps/macos/build/DerivedData/Build/Products/Release/TableRay.app
```

> **测试容器连接参数速查**（均属本机临时合成库）：
> - **MySQL 8.4.4**：主机 `127.0.0.1` · 端口 `13306` · 只读账号 `tableray_ro` / `tableray_m0_ro_pass` · 读写账号 `tableray_rw` / `tableray_m0_rw_pass` · 默认库 `tableray_m2`
> - **PostgreSQL 17.2**：主机 `127.0.0.1` · 端口 `15432` · 只读账号 `tableray_ro` / `tableray_m0_ro_pass` · 读写账号 `tableray_rw` / `tableray_m0_rw_pass` · 默认库 `tableray_m0`
> - **测试 CA 证书**：有效 CA `fixtures/.generated/certs/ca.crt` · 不可信 CA `fixtures/.generated/certs/untrusted-ca.crt`

按以下 4 条实体桌面路径逐项核对：

### 路径 A：`T01` 欢迎首屏、连接中心、五类诊断与无密码导入导出

1. **首次启动欢迎首屏**：无配置时确认显示 `TableRayArtwork`、官方标语与 4 个离线入口（「新建连接配置」「打开本地 SQL 文件」「导入无密码清单」「进入合成演示」）。
2. **五类连通诊断与四档 TLS 零降级**：
   - 点击「新建连接配置」，填入 MySQL 8.4（`127.0.0.1:13306`、`tableray_ro`）：
     - 故意输入错误密码，TLS 选 `Disabled`，点击 **「测试连接」** → **预期**：诊断卡明确归因 **`认证凭据错误`** 并给出排查建议；
     - 改回正确密码 `tableray_m0_ro_pass`，TLS 选 `VerifyCA`，点「选择自定义 CA 证书」载入 `fixtures/.generated/certs/untrusted-ca.crt`，点「测试连接」 → **预期**：被严格阻断并归因 **`TLS 证书或主机名校验失败`**（绝不静默降级）；
     - 换载入有效 CA `fixtures/.generated/certs/ca.crt`，点「测试连接」 → **预期**：绿色通过并显示 `MySQL 8.4 · 8.4.4（已通过 1.0 基线版本核验）`。
   - 将主机改为远程域名（如 `db.example.invalid`）并切到 `Disabled` → **预期**：未勾选「我确认向远程主机使用明文传输」前，测试/保存/打开按钮均被禁用。
3. **`config_revision` 分级与无密码清单**：
   - 改回本机有效配置，环境模板选 `测试`，安全护栏选 `只读护栏`，点击「保存配置」 → 侧栏显示 **`r1`**；
   - 仅修改连接名称或分组并再次保存 → **预期**：提示「已保存展示字段（配置修订号保持 `r1`）」；
   - 将安全护栏改为 `受保护` 并保存 → **预期**：提示「配置修订号递增至 `r2`」；
   - 再新建一条 PostgreSQL 17（`127.0.0.1:15432`、`tableray_rw` / `tableray_m0_rw_pass`、默认库 `tableray_m0`、`开发` / `常规`、`Disabled`）并保存；
   - 点击左下角 **「导出无密码连接清单」** 存至临时路径，打开该 JSON 文件确认 **零 `password` 与零 `credential_ref` 字段**；可再测试点击「导入无密码清单」验证导入后自动提示补录 Keychain 密码。

### 路径 B：`T01` 延迟对象树、同窗唯一标签、稳定键分页、三态分离与无损复制

1. **MySQL 2 层延迟对象树 + 稳定键分页 + 三态分离**：
   - 选中 MySQL 连接点击 **「打开工作窗口」**；
   - 观察左侧对象树仅默认展开 `tableray_m2`，其他库（`sales_dev`、`sales_test`）保持折叠「展开以延迟加载…」；
   - 双击 `tableray_m2 → paged_orders`：
     - 核对底部显示 `稳定主键：id`、`本页 100 行`（或用筛选条选 `status = paid` 点「应用筛选」验证参数化筛选生效，再点「重置」恢复）；
     - 选中第 1 行 `payload_json`（显示 `已省略`），点击右上角 **「精确复制」**，在任意编辑器粘贴验证为完整 `> 9 KiB` 多行中文 JSON（含 `中文多行JSON`，绝非省略预览文本）；
     - 再次双击侧栏中的 `paged_orders` → **预期**：直接聚焦已有标签，**不会**重复打开第二个 `paged_orders` 标签，且保留当前筛选/排序状态；
   - 双击 `audit_logs_no_pk` → **预期**：顶部展示黄色提示条「当前表无主键，翻页期间如有并发写入可能导致行重复或遗漏」；
   - 双击 `empty_invoices` → **预期**：展示 `表为空（0 行）`；
   - 双击 `restricted_payroll`（使用 `tableray_ro` 连接）→ **预期**：展示 **`当前账号无权查看该对象`**（与空表严格区分）。
2. **PostgreSQL 3 层命名空间对象树 + 同名表消歧**：
   - 点击右上角「连接中心」，打开 PostgreSQL 17 连接工作窗口；
   - 展开 `tableray_m0`，确认展示 **`库 → Schema → 对象`** 三层结构（且 `pg_catalog` / `information_schema` 系统模式默认不污染用户列表）；
   - 依次展开 `tableray_m2` 与 `audit_m2`，分别双击打开 `tableray_m2.orders` 与 `audit_m2.orders` → **预期**：标签栏同时清晰展示 `tableray_m2.orders` 与 `audit_m2.orders`，数据分别为 `PG-PUBLIC-0001` 与 `PG-AUDIT-0001`，反复交替切换零混串。

### 路径 C：`T03` TextKit 2 编辑器、中文 IME、双引擎词法与多结果集部分失败

在已打开的 **PostgreSQL 17** 工作窗口按 **`⌘T`** 新建独立 SQL 标签：

1. **中文 IME 防误触**：切换 macOS 中文拼音输入法，输入 `SELECT '订单` 后输入 `ceshi` 停留在候选词面板，按 **`⌘Return`** 或 **`Return`** → **预期**：仅确认候选词上屏，**绝不误触发 SQL 执行**。
2. **未支持元命令与未闭合边界保护**：
   - 输入 `\dt public.*` 并按 `⌘Return` → **预期**：明确报错拦截「检测到不支持的 psql 客户端元命令 `\dt`」，绝不静默忽略；
   - 输入 `SELECT $$unclosed` 并按 `⌘Return` → **预期**：明确提示未闭合美元引号所在行列并停止自动拆分。
3. **PG `$$` + 嵌套注释 + 多结果集部分失败保留 + 点击报错跳转**：
   - 粘贴并全选运行（`⌘A` → `⌘Return`）：
     ```sql
     /* outer /* nested */ comment */
     SELECT $$hello;pg$$ AS msg;
     SELECT * FROM tableray_m2.nonexistent_table_boom;
     SELECT 999;
     ```
   - **预期**：
     - 下方结果区保留 **`结果 1（1 行）`**（值为 `hello;pg`）；
     - 报错横幅明确展示错误原因，右侧出现 **「定位第 3 行第 1 列」** 按钮，点击后编辑器光标精准跳至第 3 行报错语句。
4. **MySQL 多结果集部分失败**（切回 MySQL 工作窗口按 `⌘T`）：
   - 运行 `CALL tableray_m2.sp_multi_ok();` → 确认顶部结果标签可切换 `结果 1（3 行）` 与 `结果 2（0 行）`（含完整 3 列头）；
   - 运行 `CALL tableray_m2.sp_multi_partial_fail();` → 确认保留 `结果 1（2 行）` 且展示第 2 结果集报错信息。

### 路径 D：`T03` 四态事务（PG 中止态）、关闭保护、`⌘S` 本地保存与历史门控

在 **PostgreSQL 17（`tableray_rw`）** 的 SQL 标签中依次操作：

1. **`DO $$` 不误判事务**：运行 `DO $$ BEGIN PERFORM 1; END $$;` → **预期**：执行成功且**不出现**「活动事务」提示。
2. **PG `InTransactionAborted` 检测与一键回滚**：
   - 全选运行：
     ```sql
     BEGIN;
     SELECT 1 / 0;
     ```
   - **预期**：顶部立即弹出高对比警示横幅 **「当前查询会话事务已中止（需先回滚才能继续执行）」** 与 **「一键回滚事务」** 按钮；
   - 此时若尝试运行 `SELECT 1;` → 返回 `25P02` 错误且横幅持续保持；
   - 点击 **「一键回滚事务」** → 横幅消失，再运行 `SELECT 42 AS ok;` 立即成功返回 `42`。
3. **活动事务关闭保护（绝不静默提交）**：
   - 运行 `BEGIN;` 使标签进入「活动事务」态；
   - 点击该 SQL 标签右侧的 `×` 关闭按钮 → **预期**：弹出强保护警告「当前查询会话存在未提交事务」，仅提供 **「回滚并关闭」** 与 **「取消关闭」**（绝无「提交并关闭」）；
   - 点「取消关闭」保留标签，再按 **`⌘S`** 验证仅弹出系统文件保存面板（保存到本地 `.sql` 文件，绝不向数据库提交）；
   - 修改文本触发标签标题 `•` 脏标后点「回滚」再点 `×` 关闭 → **预期**：弹出「本地 SQL 文件有未保存修改」（`保存为文件` / `不保存关闭` / `取消`）。
4. **`SafetyProfile` 查询历史门控**：
   - 在 `常规 (Standard)` 的 PG 连接点击右上角「历史」→ 可见刚才执行的 SQL 记录；
   - 切至 `受保护 (Protected)` 或 `只读护栏 (ReadOnlyGuard)` 的 MySQL 连接执行查询后点击「历史」→ **预期**：明确显示「查询历史默认不落盘」提示且列表不记录该连接新执行的 SQL。
5. **窄窗断点核查**：将工作窗口缩至 `1024 × 700 pt`，确认左侧对象栏自动收起、主区域与环境徽标/安全护栏/核心按钮始终完整可见。

---

## 3. 第三部分：连续 7 天只读自用（`M2-10`）与退回复盘

`blueprint.md §14 M2` 要求完成 **连续 7 个开发日的真实只读自用**，方可正式准入 M3：

1. **使用渠道隔离**：用 Release/Beta 版 `TableRay.app`（其 Bundle ID、Keychain Service 与 `Application Support/TableRay` 目录与 Debug 完全隔离）承担日常只读查表、排查数据与手写只读分析查询；
2. **退回必记原则**：凡在 7 天内因任何原因切回旧工具（TablePlus / DataGrip / `mysql` / `psql`），必须当天在 [plan-m2.md §7.3](../plan-m2.md) 与 `docs/acceptance/M2-dogfooding.md` 记录：日期、方言、任务、退回原因分类（缺功能 / 交互摩擦 / Bug）及处置结论；
3. **截图补录**：自用期间用**合成数据**补齐 M1/M2 三断点（`1440×900` / `1280×800` / `1024×700`）明暗外观截图（严禁截入任何真实业务数据）。

---

## 4. 第四部分：测试环境清理与 M2 最终 Go / No-Go 签收清单

### 4.1 清理本机临时测试容器

```bash
./scripts/dev-dbs.sh down
docker ps -a --filter "name=tableray-m0-"
```

### 4.2 M2 最终 Go / No-Go 签收清单（进入 M3 · `D07` 前逐项勾选）

- [ ] `./scripts/doctor.sh` 0 blocking issues
- [ ] `./scripts/check.sh` 全绿（Rust 6 项含 `cargo-deny` 0 豁免 + `swiftformat` + `swiftlint --strict` 0 违例 + 19/19 Swift 测试）
- [ ] `./scripts/test-dbs.sh --all` 5 套全绿（`S3a` + `S3b` + `D02` + `D04` + `M2-T01/T03`）
- [ ] `./scripts/build-macos.sh --release` 成功且 `S6` Release 基准达标（编辑 `≤ 16 ms`、高亮 `≤ 40 ms`）
- [ ] 实体桌面走通路径 A（五类诊断、四档 TLS 零降级、`config_revision` 分级、无密码导入导出）
- [ ] 实体桌面走通路径 B（延迟对象树、10 次同名表消歧、同窗唯一表标签、稳定键分页、无主键警示、三态分离、无损精确复制）
- [ ] 实体桌面走通路径 C（TextKit 2 中文 IME、元命令与未闭合保护、双库多结果集部分失败保留与报错跳转）
- [ ] 实体桌面走通路径 D（`DO $$` 不误判、PG `InTransactionAborted` 一键回滚、活动事务/脏文件关闭保护、`⌘S` 仅存本地文件、`SafetyProfile` 历史门控、窄窗适配）
- [ ] 完成 `M2-10` 连续 7 天只读自用并在 [plan-m2.md §7.3](../plan-m2.md) 与 `docs/acceptance/M2-dogfooding.md` 归档退回复盘（零 P0 数据/安全/冻结事故）
- [ ] 已执行 `./scripts/dev-dbs.sh down` 清理容器

---

## 5. 常见验收排查

1. **执行 `./scripts/test-dbs.sh --m2` 报错找不到 `tableray_m2` 库或 `audit_m2` 模式**
   - 说明本地容器仍是 M1 阶段启动的旧容器，尚未装载 `fixtures/m2/`。运行 `./scripts/dev-dbs.sh reset` 重建容器即可。
2. **测试连接本机 `127.0.0.1` 时使用 `VerifyFull` 报主机名不匹配**
   - 临时证书 SAN 为 `DNS:localhost`，属于预期安全阻断（验证零静默降级）。本机 IP 直连请选 `VerifyCA` + `fixtures/.generated/certs/ca.crt`，或将主机填写为 `localhost` 配合 `VerifyFull`。
3. **本机 `13306` / `15432` 端口冲突**
   - 命令行验收可通过环境变量覆盖：`TABLERAY_TEST_MYSQL_PORT=23306 TABLERAY_TEST_PG_PORT=25432 ./scripts/dev-dbs.sh reset && TABLERAY_TEST_MYSQL_PORT=23306 TABLERAY_TEST_PG_PORT=25432 ./scripts/test-dbs.sh --all`。
4. **希望清除本地 Debug/Release 验收期生成的 SQLite 状态库重测首次启动欢迎页**
   - 退出 TableRay 后移除对应渠道的 `Application Support/TableRay-Debug` 或 `Application Support/TableRay` 目录下的 `tableray.db*` 文件即可恢复干净冷启动态。
