# TableRay M1 阶段（0.0 原型验证）实机验收指南

> 面向 Apple Silicon（`arm64`）macOS 15.0+ 本机：逐步骤完成 M1 阶段（`D01–D06`）的**自动化门禁验收**、**双引擎并发与百万行性能基准复测**以及**实体桌面原生交互与 `R1` 视觉评审**，并给出进入 M2 前的最终 Go / No-Go 签收清单。

| 元信息 | 内容 |
|---|---|
| **适用阶段** | `M1 · 原型验证（0.0）`（含 `D01–D06` 与 `R1` 查表评审） |
| **目标环境** | Apple Silicon（`arm64`）· macOS `15.0+` · Xcode `26+` · Rust `1.101.0` · Docker/OrbStack |
| **依据文档** | [blueprint.md](../../blueprint.md)（§14 M1） · [DESIGN.md](../../DESIGN.md)（§6–§8.2 R1） · [plan-m1.md](../plan-m1.md) · [D06.md](../acceptance/D06.md) |
| **数据安全红线** | 全程仅使用离线合成数据与本机 Docker 临时容器（`mysql:8.4.4` / `postgres:17.2`），**严禁连接个人数据库或读取个人 Keychain** |

---

## 0. M1 验收总览（5 大模块 + 达标红线）

| 验收模块 | 对应文档/卡片 | 验收方式 | 必过红线 |
|---|---|---|---|
| **1. 工程质量与架构守卫** | `check.sh` | 自动化命令 | Rust 6 项全绿 + `swiftformat` + `swiftlint --strict` 0 违例 + Swift 10/10 单测通过 |
| **2. 双库契约与百轮并发取消** | `D02` / `D04` | 自动化命令（Docker 双库） | MySQL 8.4.4 与 PostgreSQL 17.2 均通过 `S3a/S3b/D02` 及 **100 轮**双标签并发取消零误杀、零残留连接 |
| **3. 百万行导出、宽表与冷启动** | `D05` | 自动化基准脚本 | 双库 100 万行导出峰值 RSS $\le 128\text{ MiB}$ 且行数/边界全一致；`S2` $\le 40\text{ ms}$；`S4` $\le 20\text{ ms}$；冷启动中位数 $\le 1.5\text{ s}$ / 空闲内存 $\le 180\text{ MiB}$ |
| **4. 查表键盘路径、IME 与双源统一** | `D01` / `D03` | 实体桌面操作 | `⌘K → 选测试环境 → Space 看完整 8 MiB JSON → Esc 回原单元格` 零误选；中文 IME 选词不误触发；合成源与真实 Docker 双库共用同一界面 |
| **5. 最小化菜单栏、`S1` 图标与 `R1` 视觉** | `D01` / `R1` | 实体桌面目视 + 截图 | 双窗最小化仅现 1 个 18 pt 模板图标、恢复最后一窗隐藏、菜单零敏感信息；三断点明/暗/高对比度排版完好 |

---

## 1. 第一部分：命令行自动化验收（约 3 分钟）

请先确认 Docker Desktop 或 OrbStack 已启动，并在仓库根目录依次执行以下 5 步，每步退出码必须为 `0`：

### 步骤 1：核对工具链与图标资产

```bash
./scripts/doctor.sh
```

**核对要点**：
- 输出 `Apple Silicon arm64 host detected`、`Pinned Rust 1.101.0 active`、`cargo-deny installed`、`Xcode` / `Swift` / `swiftformat` / `swiftlint` 版本及 `icon/` 全部 7 项 `[OK]`；
- 末尾提示 `doctor.sh completed with 0 blocking issues.`。

### 步骤 2：启动本机双引擎测试容器（含 `fixtures/m0` 与 `fixtures/m1`）

```bash
./scripts/dev-dbs.sh up
./scripts/dev-dbs.sh status
```

**核对要点**：
- `tableray-m0-mysql`（`mysql:8.4.4`，`127.0.0.1:13306`）与 `tableray-m0-postgres`（`postgres:17.2`，`127.0.0.1:15432`）均为 `Up` 且已启用测试 TLS 证书。
- 如本机端口冲突，可加前缀覆盖：`TABLERAY_TEST_MYSQL_PORT=23306 TABLERAY_TEST_PG_PORT=25432 ./scripts/dev-dbs.sh up`。

### 步骤 3：运行唯一权威门禁（Rust + macOS Swift 全轨）

```bash
./scripts/check.sh
```

**核对要点**：
1. `1/6 rustfmt`、`2/6 clippy -D warnings`、`3/6 cargo-deny`（`advisories ok, bans ok, licenses ok, sources ok`）；
2. `4/6 check-boundaries.sh`（7-crate DAG、`tableray-domain` 纯无 I/O、`rustls` 唯一栈、`EngineClient` 唯一 `TableRayBridge` 导入、`Bundle.main` 图标边界）；
3. `5/6 gen-bindings.sh --check`（UniFFI Swift 绑定 100% 零漂移）；
4. `6/6 cargo test --workspace`（17/17 单元测试通过）；
5. `swiftformat --lint`、`swiftlint lint --strict`（25 个 Swift 文件 `0 violations`，覆盖 4 条 `DESIGN.md` 自定义规则）；
6. `swift test`（10/10 测试通过，包含 `D01` 键盘闭环、`MenuBar` 零泄露、`S2`、`S4` 及 `D03` Swift 直连真实 Docker 双库测试）。

### 步骤 4：运行真实双库契约与 100 轮并发取消压测

```bash
./scripts/test-dbs.sh --all
```

**核对要点（4 套全绿）**：
- `[S3a] PASS`（MySQL 8.4.4 认证、四档 TLS 零降级、精度/多结果集、20 轮 `KILL QUERY`、`ReadOnlyGuard 1792`）；
- `[S3b] PASS`（PostgreSQL 17.2 `SCRAM-SHA-256`、四档 TLS 零降级、Extended Query + 未知 OID、20 轮 `CancelToken`、`InTransactionAborted 25P02`、`ReadOnlyGuard 25006`）；
- `[D02] PASS`（双库动态/重复列按序号索引、`128 KiB Unloaded → Full` 按需回读、空表 3 列 0 行、`Permission` 错误区分、200 列宽表、`run_tag` 清理）；
- `[D04] PASS`（MySQL 8.4.4 与 PostgreSQL 17.2 **各自完成 100/100 轮** Tab A 连续取消 + 数千次并行 Tab B 校验零误杀 + 自然结束竞态 + 关闭后 0 残留会话）。

### 步骤 5：构建 Release 应用并运行全量性能基准

```bash
./scripts/build-macos.sh --release
./scripts/bench-results.sh --all
```

> 可选：单独复测 Release 模式下 20 轮完整 `S2` 与 `S4` Swift 基准：
> ```bash
> swift test --package-path apps/macos/Packages/TableRayApp -c release
> ```

**核对预算红线（每项必须满足）**：
- `[D05-MySQL-1M]` & `[D05-Postgres-1M]`：均导出 **`1,000,000` 行**（约 `233.4 MiB`），`cancel-atomic=OK`、`tmp-cleaned=OK`，Peak Process RSS **$\le 128.00\text{ MiB}$**；
- `[D05-Wide]`：双库 200 列首批延迟 `P95` 远低于 `150 ms`，`128 KiB` 长值回读在毫秒级；
- `[S2-Swift]`（Release 20 轮）：首批跨 FFI 解码 **`P95 ≤ 40.0 ms`**；
- `[S4-NSTableView]`（200 列 × 10 万行）：180 帧滚动 **`P95 ≤ 20.0 ms`** 且 **`Max ≤ 100.0 ms`**；
- `[Cold-Start]`（10 轮 Release `TableRay.app`）：中位数 **$\le 1500\text{ ms}$**，空闲物理内存 **$\le 180\text{ MiB}$**。

---

## 2. 第二部分：实体桌面交互与 `R1` 视觉验收（约 5～8 分钟）

先保持 `./scripts/dev-dbs.sh up` 容器处于运行状态，然后启动刚构建的 Release 版原生应用：

```bash
open apps/macos/build/DerivedData/Build/Products/Release/TableRay.app
```

按以下 5 条路径逐项操作确认：

### 路径 A：`D01` 双环境查表主键盘路径与中文 IME 防误触

1. **确认初始环境识别**：观察顶部标题栏显示三元徽标（符号 + `开发` + 系统蓝色）与显式 **`演示数据`** 标签，当前表为 `开发 · sales · orders`。
2. **唤起 `⌘K` 并验证中文输入法（IME）安全**：
   - 按 **`⌘K`**（或点击右上角「快速打开 (⌘K)」）；
   - 切换为 macOS 系统中文拼音输入法，输入 `ceshi` 停留在候选词面板，按 **`Return`** 确认候选词 → **预期**：仅上屏汉字，**不会误打开任意表**；
   - 清空后输入 `orders`，确认列表清晰展示同名表消歧：
     - `开发 · sales · orders`（MySQL 8.4）
     - `测试 · sales · orders`（MySQL 8.4）
     - `测试 · sales · public · orders`（PostgreSQL 17）
     - `测试 · sales · audit · orders`（PostgreSQL 17）
3. **打开测试库表并核对哨兵与精度**：
   - 方向键选 **`测试 · sales · orders`**，按 **`Return`** 打开；
   - 核对第 1 行：`id = 18446744073709551615`（大整数无精度丢失）、`amount = 4520.000100`（尾零保留、右对齐等宽数字）、`payload_json = 已省略 (8.0 MiB · 点击加载)`；
   - 核对第 2 行：`customer_note = 空字符串`、`payload_json = NULL`（与空字符串明显区分）。
4. **`Space` 检查器、8 MiB 长 JSON 与 `Esc` 焦点恢复**：
   - 点击网格第 1 行（非编辑态），按 **`Space`** → 右侧滑出 `320 pt` 整行检查器，左侧网格焦点不丢失（按 `↓` / `↑` 可直接切换行并联动右侧字段）；
   - 回到第 1 行，在检查器顶部搜索框输入 `payload`，仅过滤出 `payload_json` 字段；
   - 点击 **「加载完整值 (8.0 MiB)」** → 立即加载完成且界面不卡顿；点击 **「复制原值」**，在任意编辑器粘贴验证内容包含 `测试环境超长中文JSON样本` 且总长度约 `8 MiB`；
   - 连按两次 **`Esc`**：第 1 次清空检查器搜索框，第 2 次收起检查器并将键盘焦点**精准归还到网格原行**（直接按 `↓` 可选中第 2 行）。

### 路径 B：4+1 诚实异常态与 200 列宽表

1. 点击顶部工具栏 **「状态演示」** 下拉菜单，依次切换并核对：
   - **加载中（保留上次结果）**：旧数据仍在下方，顶部明确展示 `上次结果（刷新中）` 横幅；
   - **空表（0 行）**：显示 `表为空（0 行）`（区别于无权限）；
   - **无权限（Permission）**：显示 `当前账号无权查看该对象` 锁盾图标与原因；
   - **连接断开**：显示 `连接已断开（点击手动重连）`，不会后台静默重连；
   - **结果截断（10,000 行）**：顶部常驻 `已读取 10,000 行，结果不完整`。
2. 切回「正常数据」，按 `⌘K` 打开 **`wide_200_cols`**，用触控板/滚轮快速纵横拖动，确认流畅无掉帧，且 `col_005` / `col_050` / `col_150` 仅展示 `已省略 (8.0 MiB · 点击加载)`。

### 路径 C：`D03` 切换真实本机 Docker 双库（双源共用同一界面）

1. 点击顶部工具栏 **「切至本机 Docker 双库」**（标题栏「演示数据」标签消失）；
2. 按 `⌘K` 依次打开并验证：
   - **`Docker MySQL 8.4 (测试)` → `sales_test.orders`**：成功加载 3 行真实 MySQL 8.4.4 数据，底部状态条显示首批毫秒耗时（应远低于 `150 ms`）；按 `Space` 对第 2 行 `payload_json` 点击「加载完整值」，确认经 `fetch_cell_full_value` 真实回读 `128 KiB` 完整 JSON；
   - **`Docker PostgreSQL 17 (测试)` → `sales_test.orders`**：确认标题栏展示 PG 三层命名空间（`测试 · tableray_m0 · sales_test · orders`），成功加载 3 行真实 PostgreSQL 17.2 数据；
   - **`Docker PostgreSQL 17` → `wide_200_cols`**：确认 200 列真实 PG 宽表加载流畅；
   - **`Docker MySQL 8.4` → `restricted_secrets`**：确认真实 `tableray_ro` 权限被 MySQL 拒绝，界面如实展示 **`当前账号无权查看该对象`**（绝不误报空表）。

### 路径 D：`DESIGN.md §7` 最小化菜单栏三态、双窗口与零泄露

1. 在 TableRay 内按 **`⌘N`** 打开第二个工作窗口；
2. 分别对两个工作窗口按 **`⌘M`** 最小化至 Dock：
   - **预期**：macOS 顶部菜单栏**仅出现 1 个** TableRay 18 pt 模板图标（浅色与深色菜单栏下由系统自动反色）；
3. 点击该菜单栏图标检查下拉菜单：
   - **预期**：仅含 `显示 TableRay`、`工作窗口 1`、`工作窗口 2`、`退出 TableRay`；
   - **红线核查**：菜单标题与鼠标悬停 Tooltip 中**绝不出现** `localhost`、`13306`、`sales_test`、`orders`、`SELECT` 或任何凭据字符；
4. 先点击 `工作窗口 1` 恢复第 1 个窗口（此时菜单栏图标仍保留），再点击 `显示 TableRay` 恢复第 2 个窗口 → **预期**：最后一个最小化工作窗口恢复后，菜单栏图标自动隐藏，且窗口内不会触发自动重连或重跑查询。

### 路径 E：`S1` 主图标外观与 `R1` 三断点视觉截图留存

1. **主图标与品牌资产（`S1`）**：
   - 在 Finder 查看 `apps/macos/build/DerivedData/Build/Products/Release/TableRay.app` 及 Dock 图标；
   - 切换 macOS「系统设置 → 外观」的 **浅色 / 深色 / 自动**，确认 `TableRay.icon` 随系统外观自动切换且 16/32 px 尺寸下三层数据行留白清晰；
   - 在应用菜单打开「关于 TableRay」，核对浅/深外观下的 `TableRayArtwork` 与中英文官方标语一致。
2. **`R1` 三断点响应式与可访问性**：
   - 依次将工作窗口调整至 **`1440 × 900`**、**`1280 × 800`**、**`1024 × 700 pt`**，确认 `1024 × 700` 窄窗下自动收起右侧检查器，但顶部始终保留环境徽标、护栏与主按钮，不缩小全局字号；
   - 在浅色、深色与「辅助功能 → 显示 → 提高对比度」下快速核对文字与语义徽标清晰可读，按需留存合成数据截图（**严禁截入任何个人业务数据**）。

---

## 3. 第三部分：验收后环境清理与签收清单

### 3.1 清理临时测试容器（不留后台残留）

```bash
./scripts/dev-dbs.sh down
```

确认无残留容器：

```bash
docker ps -a --filter "name=tableray-m0-"
```

### 3.2 M1 最终 Go / No-Go 签收清单

全部勾选即代表 M1 正式验收通过，可进入 **M2（0.1 只读自用，首个前置尖刺 `S6`：TextKit 2 + IME + Tree-sitter）**：

- [ ] `./scripts/doctor.sh` 0 blocking issues
- [ ] `./scripts/check.sh` 全绿（Rust 6 项 + SwiftFormat + SwiftLint 0 违例 + Swift 10/10 单测）
- [ ] `./scripts/test-dbs.sh --all` 全绿（`S3a` + `S3b` + `D02` + `D04` 双库 100 轮并发取消）
- [ ] `./scripts/bench-results.sh --all` 全绿（百万行 RSS $\le 128\text{ MiB}$、冷启动 $\le 1.5\text{ s}$ / $\le 180\text{ MiB}$）
- [ ] `./scripts/build-macos.sh --release` 成功产出 `TableRay.app`
- [ ] 实体桌面走通路径 A（`⌘K` + 中文 IME + `Space` + `8 MiB JSON` + `Esc` 焦点恢复）
- [ ] 实体桌面走通路径 B（4+1 诚实异常态 + 200 列宽表滚动）
- [ ] 实体桌面走通路径 C（切至本机 Docker 双库，MySQL + PG + 权限拦截共用同一界面）
- [ ] 实体桌面走通路径 D（双窗最小化 1 图标、恢复最后一窗隐藏、菜单零泄露）
- [ ] 实体桌面走通路径 E（`TableRay.icon` 浅深外观切换 + 三断点窄窗与高对比度核查）
- [ ] 已执行 `./scripts/dev-dbs.sh down` 清理容器，且已按需更新 [D01.md](../acceptance/D01.md) / [D06.md](../acceptance/D06.md) 截图记录

---

## 4. 常见验收排查

1. **点击「切至本机 Docker 双库」提示连接失败**
   - 确认先执行了 `./scripts/dev-dbs.sh up` 且 `./scripts/dev-dbs.sh status` 显示两个容器均为 `Up`；若使用了自定义端口，保持默认 `13306` / `15432` 再测试桌面切换。
2. **`./scripts/bench-results.sh --cold-start` 提示找不到 Release `TableRay.app`**
   - 先运行 `./scripts/build-macos.sh --release`，再运行 `./scripts/bench-results.sh --all`。
3. **本机 `13306` 或 `15432` 端口被其他进程占用**
   - 仅命令行验证时可加环境变量覆盖：`TABLERAY_TEST_MYSQL_PORT=23306 TABLERAY_TEST_PG_PORT=25432 ./scripts/dev-dbs.sh up && TABLERAY_TEST_MYSQL_PORT=23306 TABLERAY_TEST_PG_PORT=25432 ./scripts/test-dbs.sh --all`。
4. **希望恢复干净初始状态重新验证**
   - 运行 `./scripts/dev-dbs.sh reset` 重新生成临时证书并初始化双库容器。
