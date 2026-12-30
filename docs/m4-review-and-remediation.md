# TableRay M4 阶段增量实现全面审查报告与整改建议

> **审查对象**：`main` 分支 `6a01e28..2b9ae9b`（共 9 个提交，60 个文件变更），对照 [plan-m4.md](plan-m4.md)、[blueprint.md](../blueprint.md)、[DESIGN.md](../DESIGN.md)、[ADR-0011](adr/0011-openssh-tunnel-and-askpass.md) 及既有 M1–M3 标杆实现。
> **审查维度**：① 功能实现完整性、正确性、安全红线与优化空间；② macOS UI 视觉一致性、排版布局、留白与交互合理性（含数据导出界面专项剖析）。
> **审查日期**：`2026-12-29`

---

## 0. 审查总览与核心结论

本轮 M4 增量交付在**底层领域模型与核心算法骨架**上推进较快（7-crate 依赖边界完好、UniFFI 生成零漂移、SwiftLint 严格零违例），但与 `plan-m4.md` 执行台账中「`M4-01 ~ M4-09 已完成`」的标注相比，**真实可交付状态存在明显落差**，主要集中在四大方面：

1. **桌面主入口大面积未接线（功能“孤岛化”）**：`CreateTableSheet`、`ImportWizardSheet`、`ScriptRunReportView`、`SqlCompletionEngine`、`WindowCloseGuardSummary` 五个核心组件**在业务代码中零调用**，仅存在于自身文件与单元测试中；SSH 口令绑定传参为 `.constant("")` 且 Keychain / `Apply` 会话未透传，导致带口令的 SSH 连接全链路不可用。
2. **Rust 引擎存在若干 P0/P1 级稳定性与安全缺陷**：OpenSSH `AskpassBundle` 存在阻塞线程与密钥泄漏死锁风险、并发申请同隧道租约会覆盖前一条导致孤儿 `ssh` 进程、PG 经 SSH 隧道无法取消查询、CSV 导入 Phase 2 存在越界 panic 与任务卡死 `running`、`CreateTable` 存在合法输入生成非法 PG SQL 及回读失败任务卡死等问题；此外 `S5` 尚未做真实 `/usr/bin/ssh + sshd` 验收（仅用 `/bin/sleep` 模拟）。
3. **UI 弹窗体系风格割裂，多页存在“大片死白 + 表单错位 + 白底融白底”**：以用户指出的 `ExportSheetView` 为典型代表，以及新建的 `ImportWizardSheet`、`CreateTableSheet`，未能复用 `ConnectionFormView` / `TablePropertiesEditSheet` 已沉淀的 macOS 原生弹窗骨架，导致观感与产品其余部分格格不入。
4. **M4 双库集成验收套件尚未编写**：`plan-m4.md` 规划的 `s5_ssh_tunnel.rs`、`m4_t04_t06_script.rs`、`fixtures/ssh/` 及 `scripts/test-dbs.sh --m4` 均尚未落地。

### M4 开发卡真实落地度核对表

| 卡号 | 能力域 | 台账宣称状态 | 真实审查结论 | 关键差距摘要 |
|---|---|---|---|---|
| `M4-01` | S5 OpenSSH 隧道 | 已完成 | **部分完成（有 P0 缺陷）** | FIFO `O_WRONLY` 阻塞线程/密钥泄漏；并发租约覆盖产生孤儿进程；缺 `--` 防选项注入；无真实 `sshd` 验收 |
| `M4-02` | SSH 全链路 + TLS 负向 | 已完成（待复跑） | **未闭环** | `connect_request_from_profile_with_ssh` 零调用；PG 经 SSH 无法取消查询；无密码导出丢弃 SSH 拓扑；缺 TLS 负向矩阵 |
| `M4-03` | `CreateTable` + DDL 故障注入 | 已完成（引擎+单测） | **引擎可用但有高危边角** | PG 可空非主键自增生成非法 SQL；建表后重采失败致任务永久 `running`；预检吞掉网络/权限错；缺双库故障注入用例 |
| `M4-04` | CSV 流式预检与分批导入 | 已完成（引擎+单测） | **核心扎实但有 Panic/语义错** | Phase 2 越界 panic；中途中断任务卡死；允许 `NOT NULL DEFAULT` 映射 `NULL` 致预检假阳性；把 JSON 写入 `verification_guide`；同步 IO 阻塞 async worker |
| `M4-05` | `ScriptRun` 三段报告 | 已完成（引擎+单测） | **基础可用但有缺失** | 运行中无法取消单条长查询；`USE db` 后断线待核实库名过期；缺 `get_script_run_report`；`sql_lexer` 未补 UTF-16 列号与 `SOURCE`/`\"`；`script.rs` 0 单测 |
| `M4-06` | UniFFI 与 `EngineClientM4` | 已完成 | **缺 SSH 口令参数** | `apply_row_changes` / `apply_single_table_ddl_plan` / `start_csv_import` / `start_export` / `probe_verification` 均未透传 `ssh_password` |
| `M4-07` | SSH 表单与复合徽标 | 已完成 | **未接线且徽标逻辑错乱** | `sshPasswordInput` 传 `.constant("")` 丢失输入；未存 Keychain；标题栏/列表行把 SSH 隧道内明文染成红色告警 |
| `M4-08` | 新建表与 CSV 导入 UI | 已完成 | **孤岛视图 + 明显 UI/功能缺口** | 均未接入工作区入口；新建表缺默认值输入/未复用下拉组件；导入页非向导形态且首屏 400pt 大片空白、无法忽略列/选分隔符 |
| `M4-09` | 脚本报告、补全与整窗保护 | 已完成 | **均未接线** | `ScriptRunReportView` 未接入 `SqlTabWorkspaceView`；未实现补全浮窗 `SqlCompletionPopover`；未挂接 `windowShouldClose` / `applicationShouldTerminate` |
| `M4-10` / `M4-11` | 双库集成与 R3 验收 | 未验证 / 待人工 | **尚未开始** | 缺测试套件与实机视觉验收 |

---

## 第一部分：功能实现深度审查

### 1.1 工作区主入口与全链路接线缺口（P0 · 用户完全触达不到功能）

经全局检索确认，M4 新增的 5 个关键 Swift 能力与 1 条凭据链路目前处于“写了组件但未接入宿主”状态：

1. **SSH 口令 Keychain 全链路断裂（静默丢输入）**
   - [ConnectionCenterView.swift:92-113](file:///Users/hanbd/Code/project-tableray/TableRay/apps/macos/Packages/TableRayApp/Sources/TableRayApp/ConnectionCenter/ConnectionCenterView.swift#L92-L113) 调用 `ConnectionFormView` 时未传入 `sshPasswordInput`，回退到了默认参数 `.constant("")`（[ConnectionFormView.swift:31](file:///Users/hanbd/Code/project-tableray/TableRay/apps/macos/Packages/TableRayApp/Sources/TableRayApp/ConnectionCenter/ConnectionFormView.swift#L31)）——用户在表单中敲入的每个 SSH 口令字符都会被**静默丢弃**。
   - [ConnectionCenterView+Actions.swift:175-285](file:///Users/hanbd/Code/project-tableray/TableRay/apps/macos/Packages/TableRayApp/Sources/TableRayApp/ConnectionCenter/ConnectionCenterView+Actions.swift#L175-L285) 在保存、删除、测试连接、打开工作区时均只处理了 `draft.credentialRef`（DB 密码），完全未读写/删除 `sshPolicy.credentialRef`。
   - [ConnectedWorkspaceController.swift:180](file:///Users/hanbd/Code/project-tableray/TableRay/apps/macos/Packages/TableRayApp/Sources/TableRayApp/Services/ConnectedWorkspaceController.swift#L180) 中 `makeConnectRequest` 硬编码 `sshPassword: nil`。
   - 底层 FFI 全部独立写入/导出/核验入口（[ffi/src/lib.rs:832-1038](file:///Users/hanbd/Code/project-tableray/TableRay/engine/crates/ffi/src/lib.rs#L832-L1038)）及 Rust 运行时 5 个调用点（`grid/apply.rs:99`、`schema/apply.rs:91`、`transfer/import.rs:593`、`transfer/export.rs:381`、`task/verification.rs:179`）均调用了 `connect_request_from_profile` 而非 `connect_request_from_profile_with_ssh`，导致带口令的 SSH 隧道在行提交、DDL、导入、全量导出、待核实回读时全部失败。
2. **`CreateTableSheet` 零入口接线**
   - [ObjectBrowserOutlineView.swift:229-234](file:///Users/hanbd/Code/project-tableray/TableRay/apps/macos/Packages/TableRayApp/Sources/TableRayApp/ObjectBrowser/ObjectBrowserOutlineView.swift#L229-L234) 数据库/Schema 右键菜单中无「新建表…」。
   - [ConnectedWorkspaceView+M3Sheets.swift](file:///Users/hanbd/Code/project-tableray/TableRay/apps/macos/Packages/TableRayApp/Sources/TableRayApp/Workspace/ConnectedWorkspaceView+M3Sheets.swift) 与 [ConnectedQuickOpenSheet.swift](file:///Users/hanbd/Code/project-tableray/TableRay/apps/macos/Packages/TableRayApp/Sources/TableRayApp/Workspace/ConnectedQuickOpenSheet.swift) 均未挂载 `CreateTableSheet`，也未实现建表后刷新对象树并打开新表标签的闭环逻辑。
3. **`ImportWizardSheet` 零入口接线**
   - 侧栏表右键菜单、表底栏、工具栏、`⌘K` 命令面板均未提供「导入 CSV…」入口，`ConnectedWorkspaceView` 也未挂载该 Sheet；导入完成后的当前表刷新与任务中心同步也尚未接入。
4. **`ScriptRunReportView` 与 `executeScriptRun` 零接线**
   - [SqlTabWorkspaceView.swift:127-146](file:///Users/hanbd/Code/project-tableray/TableRay/apps/macos/Packages/TableRayApp/Sources/TableRayApp/SqlEditor/SqlTabWorkspaceView.swift#L127-L146) 的「运行全部语句」仍走 M2 的 `executeSqlMulti(explicitScope: .allStatements)`，未新增「运行整份脚本 (`⌘⇧↵`)」动作调用 `executeScriptRun`，`SqlTabDocumentState` 未持有 `lastScriptReport: AppScriptRunReport?`，结果区未渲染 `ScriptRunReportView`。
5. **SQL 补全未实现浮窗且未接入编辑器**
   - 仅实现了纯函数 `SqlCompletionEngine.suggest`，规划中的 `SqlCompletionPopover.swift` 尚未创建；[SqlEditorTextView.swift](file:///Users/hanbd/Code/project-tableray/TableRay/apps/macos/Packages/TableRayApp/Sources/TableRayApp/SqlEditor/SqlEditorTextView.swift) 未绑定 `⌃Space`、`.`/输入防抖触发、`↑/↓/Tab/Enter` 选词、`Esc` 最内层优先关闭以及已缓存表/列元数据源。
6. **整窗关闭与应用退出拦截零接线**
   - `WindowCloseGuardSummary` 未被 [TableRayAppScenes.swift](file:///Users/hanbd/Code/project-tableray/TableRay/apps/macos/Packages/TableRayApp/Sources/TableRayApp/App/TableRayAppScenes.swift)、[AppRuntime.swift](file:///Users/hanbd/Code/project-tableray/TableRay/apps/macos/Packages/TableRayApp/Sources/TableRayApp/App/AppRuntime.swift) 或 [TableRayEntry.swift](file:///Users/hanbd/Code/project-tableray/TableRay/apps/macos/TableRayShell/TableRayEntry.swift) 调用；当前关闭工作窗口或 `⌘Q` 退出应用时，**不会拦截**未提交的 `EditDraft`/`SchemaDraft`、活动事务或运行中的导入/脚本任务（直接触发 `.onDisappear -> closeAllSessions()` 静默丢弃草稿）。
   - 同时，`WindowCloseGuardSummary.evaluate` 也漏掉了 `plan-m4.md §3.6.2` 要求的「运行中 `ScriptRun` / `Import` 后台任务」汇总检查。

---

### 1.2 Rust 核心引擎与安全/正确性缺陷清单

#### P0 · 阻断级缺陷（安全、泄漏、崩溃或核心功能失效）

| 编号 | 模块与位置 | 问题描述与影响 | 整改方向 |
|---|---|---|---|
| **R-01** | `transport/src/ssh.rs:172-208, 361` | **FIFO `open(O_WRONLY)` 永久阻塞导致线程与内存密钥泄漏**：`spawn_blocking` 中阻塞打开 FIFO 写端；一旦 `ssh` 提前退出（如主机密钥阻断/网络错）、超时，或 `ssh-agent` 免密通过未调用 askpass，`Drop` 的 `handle.abort()` 无法打断内核阻塞 syscall，该阻塞线程永久泄漏且其中的 `EphemeralCredential` 永不擦除。 | 改用 `plan-m4.md` 原设计的 `0600` 本机 Unix Domain Socket（带异步 `tokio::select!` 取消监听），或在 `Drop` 中以 `O_RDONLY \| O_NONBLOCK` 唤醒 FIFO 读端并加总超时，确保任何退出路径 100% 退出并 `zeroize`。 |
| **R-02** | `transport/src/ssh.rs:242-264, 364-377` | **并发 `acquire_lease` 竞态覆盖隧道导致孤儿进程与误杀**：`connectInitialSessions()` 并发或连续打开多个会话时，锁在启动 `ssh` 前释放，后完成者直接 `tunnels.insert(key, ref_count: 1)` 覆盖前者（前一个 `ActiveTunnel` 无 `Drop`，变孤儿 `ssh`），且两份 `lease_id` 映射到 `ref_count == 1` 的同一条目，释放其一即杀死另一会话的隧道。 | 按 `TunnelPoolKey` 引入 `in_flight` 协作者（`tokio::sync::OnceCell` / `Notify` 或 per-key `AsyncMutex`），合并同一 key 的并发建隧请求；同时为 `ActiveTunnel` 与池实现同步清理 `Drop` 兜底。 |
| **R-03** | `postgres/src/session.rs:212, 272, 1057-1075` | **PostgreSQL 经 SSH 隧道取消查询必然失败**：隧道连接走 `cfg.connect_raw(stream, tls)`，但 `PostgresCancelHandle::cancel_query` 仍调 `token.cancel_query(tls)` 而非拨号 `127.0.0.1:local_port` + `token.cancel_query_raw(stream, tls)`。 | 在 `PostgresCancelHandle` 中持有隧道端点（或租约引用），隧道模式下拨号 `127.0.0.1:local_port` 并调用 `token.cancel_query_raw(stream, tls)`。 |
| **R-04** | `runtime/src/transfer/import.rs:766` | **CSV 导入 Phase 2 未检查切片下标导致 Panic 崩溃**：若 CSV 文件在预检与执行间被改动或截短，`&rec.cells[csv_idx]` 直接触发越界 panic 崩掉整个应用。 | 改用 `.get(csv_idx)`，越界时转入 `finish_import_failed` 优雅失败并记录精确行号。 |
| **R-05** | `acceptance/` + `docs/adr/0011` | **S5 硬前置尖刺与 M4 验收套件缺失**：`transport/src/ssh.rs:804` 仅用 `/bin/sleep 30` 冒充 50 次 SSH 开关，`s5_ssh_tunnel.rs`、`m4_t04_t06_script.rs`、`fixtures/ssh/` 均不存在，但 `ADR-0011` 与台账已标注完成，违反诚实交付红线。 | 补建 `fixtures/ssh/` 确定性测试 `sshd` 容器配置与 `s5_ssh_tunnel.rs`、`m4_t04_t06_script.rs` 真实双库测试，并将 `ADR-0011` 中未实机验证项如实标注直至实跑通过。 |

#### P1 · 严重缺陷（状态卡死、非法 SQL、取消失效、数据污染）

| 编号 | 模块与位置 | 问题描述与影响 | 整改方向 |
|---|---|---|---|
| **R-06** | `transport/src/ssh.rs:343, 460-505` | **SSH 命令行选项注入**：`user@host` 参数前未加 `--`，且校验未禁止 `-` 开头或含空白/控制字符，恶意配置 `-oProxyCommand=...` 可被 `ssh` 当作参数执行。 | 在目标参数前强制加 `--`；校验 `bastion_user`、`bastion_host` 不以 `-` 开头、不含空白/换行/控制字符，并对 `identity_file` / `known_hosts_path` 做路径安全校验。 |
| **R-07** | `transport/src/ssh.rs:581, 608-610` | **2FA 检测与超时诊断失效**：`read_child_stderr_nonblocking` 是返回空串的空桩；且 2FA 二次唤起 `askpass.sh` 时 FIFO 无写端会死等到 10 s 超时，全部退化为泛化超时错误，无法给出 `blueprint.md` 要求的 2FA 引导。 | 后台异步任务持续排空 `child.stderr` 到有界环形缓冲，实时匹配 `Host key` / `verification code` / `keyboard-interactive` 并立即终止子进程返回精准 `ErrorCategory::Auth`。 |
| **R-08** | `runtime/src/schema/plan.rs:1141-1182` | **CreateTable 在 PG 生成非法 DDL**：当列设为 `nullable: true, is_primary_key: false, auto_increment_or_identity: true` 时，PG 生成 `"col" bigint NULL GENERATED BY DEFAULT AS IDENTITY`，被 PG 17 报错拒绝；也未校验 MySQL 多列自增或非键自增。 | 在 `build_create_table_ddl_plan` 中强制：勾选自增/Identity 的列隐式为 `NOT NULL`（或在计划阶段校验报错），并校验 MySQL 仅允许单列整数型主键/索引列自增、PG 不允许 `serial` 叠加 `IDENTITY`。 |
| **R-09** | `runtime/src/schema/apply.rs:102-120, 255-265` | **CreateTable 建表后回读失败致任务永久 `running`，且预检吞错**：建表成功后若 `capture_table_schema_snapshot` 失败，函数直接 `return Err(err)`，既未将 `change_plans` 标记完成也未结束 `task_jobs`；此外防重预检把任何 `Err`（含网络/权限错误）都误当“表不存在”，并发重名建表也未映射为 `Conflict`。 | 建表成功但回读失败时复用 M3「已提交、回读失败」语义（落终态 `Succeeded` + 回读失败提示，绝不卡死 `running`）；防重预检区分「对象不存在」与其他错误，并识别 MySQL `1050` / PG `42P07` 映射为 `Conflict`。 |
| **R-10** | `runtime/src/transfer/import.rs:514-529` | **CSV 预检假阳性（`NOT NULL DEFAULT` 列映射 `NULL`）**：预检对 `has_default \|\| is_auto_increment_or_identity` 跳过了 `NullInNotNullColumn` 检查，但 Phase 2 仍显式绑定 `SQL NULL`，导致预检通过而实际导入必然报 `NOT NULL` 约束错误。 | 明确语义二选一（推荐后者）：要么在预检阶段对显式映射了 `NULL` 的 `NOT NULL` 列报错；要么允许用户勾选「空值使用列默认值」并在 SQL 生成阶段对这类列跳过或写入 `DEFAULT`。 |
| **R-11** | `runtime/src/transfer/import.rs:698-711, 758, 768` | **导入中途读文件/解析错误致任务永久 `running` 且丢失断点**：Phase 2 遇到 I/O 或 UTF-8/类型解析错误直接 `?` 返回，未关闭 `apply_sess`、未注销 `cancel_flag`、未更新 `task_jobs` 终态，也丢失了已提交批次与剩余行导出所需的 `ImportReceiptDetail`。 | 所有 Phase 2 错误统一收敛到 `finish_import_failed`，始终关闭会话、注销取消句柄并保留精确断点。 |
| **R-12** | `runtime/src/transfer/import.rs:734, 923, 992, 1111` | **把内部恢复 JSON 塞进用户可见 `verification_guide`**：导致任务中心展开回执时直接显示 `{"csv_path":...}` 原始 JSON。 | 在 `task_jobs` / `execution_receipts` 增加专用结构化字段（如 `resume_payload_json`，经新增 SQLite 不可变迁移脚本），保持 `verification_guide` 为人类可读中文建议。 |
| **R-13** | `runtime/src/query/script.rs:69, 95-152, 285-305` | **`ScriptRun` 三项核心缺陷**：① 运行中只支持语句间取消，无法经 `KILL QUERY`/`CancelToken` 取消正在执行的慢语句；② `current_database` 仅在脚本开始前采样一次，若脚本含 `USE other_db` 后断线，生成的库级 `VerificationItem` 绑定到旧库；③ `Protected`/`ReadOnlyGuard` 下断线落盘的 `VerificationItem` 包含未脱敏 `sql_preview`。 | ① 为 `ScriptRun` 接入 `start_query` + `cancel_run` 防竞态取消；② 每条语句执行后用 `multi.current_database` 刷新 `active_database`；③ 非 `Standard` 档位落盘 `VerificationItem` 时按 `SafetyProfile` 脱敏仅保留语句序号、起止行列与首关键字。 |
| **R-14** | `domain/src/sql_lexer.rs` | **词法切分边界未按 M4 方案补齐**：① 列号为 UTF-8 字符计数而非 UTF-16，遇 Emoji 等非 BMP 字符时 macOS `NSTextView` 跳转偏移；② MySQL 默认模式下 `"a\"b;c"` 未处理反斜杠转义导致错误切分；③ 未拦截 MySQL `SOURCE` 客户端指令。 | 补充 UTF-16 列号（或由前端按 UTF-8 字节偏移转 UTF-16）、补齐 MySQL 双引号反斜杠转义及 `SOURCE` 显式报错。 |

#### P2 · 优化项与架构卫生

- **阻塞异步线程池**：`preview_csv_import` 与 `start_csv_import` 的大文件同步读盘直接运行在 Tokio worker 线程（`runtime/src/lib.rs:833`、`import.rs:617, 758`），大 CSV 会拖慢心跳/取消响应，应迁入 `tokio::task::spawn_blocking`。
- **预检校验深度不足**：`import.rs:265-308` 未对 `date`/`datetime`/`timestamp`/`time` 做基础格式检查，也未对 `tinyint`/`smallint`/`int4` 做窄整数范围校验，且未阻断重复映射同一目标列。
- **`InsertIgnore` 统计失真**：`import.rs:802-838` 丢弃了驱动返回的 `affected_rows`，把跳过重复行也算作 `committed_rows`，应拆分 `processed_rows`（用于断点续导）与 `inserted_rows`（用于诚实回执）。
- **`MySqlCancelHandle` 凭据驻留**：`mysql/src/session.rs:92-104` 整个会话生命周期持有明文 `password` 和 `ssh_credential`（违反 `rust-engine.md` 握手后擦除要求），控制连接应按需传入或复用安全通道。
- **无密码导出丢失 SSH 拓扑**：`domain/src/connection.rs:138-167` 中 `SanitizedProfileExport` 完全未包含脱敏后的 `ssh_policy`（保留 `bastion_host/port/user/identity_file`，仅置 `credential_ref: None`），导出再导入会静默丢失跳板机配置。
- **缺失 API 与单测补强**：补齐 `get_script_run_report(task_id)`（或把三段报告持久化到任务回执以便切换标签/重开任务中心查看），并为 `runtime/src/query/script.rs` 补齐 mock-driver 单元测试；`FfiImportOutcome::FailedPartial` 应保留完整 `FfiError` 而非降级为纯字符串 `error_message`。
- **隧道就绪探测噪音**：`ssh.rs:576` 通过直连 `127.0.0.1:local_port` 探测就绪会向目标数据库产生一次无握手即断的 TCP 连接（增加 MySQL `Aborted_connects` 计数），且 `drop(listener)` 后存在短暂端口竞争，建议结合 `-o ControlMaster` 或检查本地监听套接字归属进程。

---

## 第二部分：UI 界面与交互规范审查

### 2.1 全站弹窗视觉分裂的根因诊断

横向对比仓库内全部 macOS 模态窗口后，发现界面风格分裂的根本原因是**没有抽离统一的 Sheet 容器与表单排版原语**，导致同一产品内并存两套截然不同的视觉质量：

| 维度 | 标杆弹窗（`ConnectionFormView`、`TablePropertiesEditSheet`） | 问题弹窗（`ExportSheetView`、`CreateTableSheet`、`ImportWizardSheet`、`VerificationProbeSheet`） |
|---|---|---|
| **窗口骨架** | 三段粘性结构：`Sticky Header` + `Divider` + `ScrollView` + `Divider` + `Sticky Footer`，**零死白** | 无粘性栏或无 `ScrollView` 直接套固定高 `.frame(width:height:)`；内容短时整块内容垂直居中或底部留出 200–400 pt 死白 |
| **表单对齐** | 统一固定右对齐标签列（`ConnectionFormRow` 76 pt / `formRow` 88 pt），所有输入控件左缘笔直对齐 | 直接裸用 SwiftUI `Picker("标签")` + `.frame(width:)` + 随意 `HStack`，导致每行标签左右飘移呈阶梯状 |
| **卡片容器** | `controlBackground` / `subtleSurface` + `10 pt` 圆角 + `separator.opacity(0.6)` 描边，明暗模式层次分明 | `controlBackground` **无描边**直接贴在 `windowBackground` 上，浅色模式白底融白底，视觉界限完全消失 |
| **环境与护栏** | 顶栏清晰展示 `EnvironmentBadge` + 目标全路径 + 规范中文术语（「受保护环境」） | `ExportSheetView` 缺环境徽标；`CreateTableSheet`/`ImportWizardSheet` 混写英文 `"Protected 环境"`；SSH 隧道内明文被错染为危险红 |

---

### 2.2 重点剖析：`ExportSheetView`（数据导出界面 — 对照实机截图）

结合实机截图与源码 [ExportSheetView.swift:80-217](file:///Users/hanbd/Code/project-tableray/TableRay/apps/macos/Packages/TableRayApp/Sources/TableRayApp/TransferTasks/ExportSheetView.swift#L80-L217)，该页面存在 **6 处肉眼可见的严重 UI 缺陷**：

1. **上下各约 90 pt 巨大死白（垂直居中灾难）**
   - 代码第 117 行给无 `Spacer`/无 `ScrollView` 的 `VStack` 硬编码 `.frame(width: 640, height: 590)`。常态内容高仅 ~410 pt，SwiftUI 将整块 UI 悬空居中，顶栏离窗口顶缘、底栏离窗口底缘各空出一大截，视觉观感极差。
   - **反面隐患**：一旦用户选中「全量流式读取导出」展开 SQL 确认框，因外层无 `ScrollView`，内容反而会撑爆或裁切！
2. **「格式」「CSV 模式」「NULL 哨兵」三行阶梯错位**
   - 第 155–180 行：`Picker("格式")` 被塞进 `.frame(width: 180)` 向右缩进 ~24 pt；`Picker("CSV 模式")` 贴左 0 pt；`Picker("NULL 哨兵")` 被塞进 `.frame(width: 240)` 又缩进 ~15 pt。三行标签左不齐、右不齐，右侧控件起跑线也各不相同，毫无 macOS 原生表单的秩序感。
3. **预览框浅色模式下“隐身”，造成第三块假性大片空白**
   - 第 205 行预览区仅设 `.background(SemanticTokens.controlBackground)` **无边框**，浅色模式下与窗口白底融为一体。`height: 108` 的框内只渲染了 4 行等宽样本，下方空出约 50 pt 空白后才突然出现橙色 info 提示，看上去像排版坏掉的浮空文字。
4. **顶部缺少环境上下文，标题栏与全站不统一**
   - 仅显示 `targetLabel`（截图中为 SQL 标签名「查询警告」，无连接名/环境标签/数据库上下文），未采用与其他弹窗一致的 `subtleSurface` 顶栏 + `EnvironmentBadge` 组合；用户发起全量导出时无法一眼核对环境与护栏档位。
5. **缺少分组卡片层级与底部排版拥挤**
   - 范围选择、格式配置、编码预览三块内容直接裸堆在同一背景上，没有卡片边界；底栏一行 38 字长提示（`"导出先写入同目录 0600 临时文件…"`）和两个按钮挤在同一行，视觉失衡。
6. **选项交互边界细节粗糙**
   - 当 `selectionRowCount == 0` 时，单选项「当前选中 0 行」仍可被选中，仅禁用提交按钮且无说明；当 `scopeChoice == .fullQuery` 时，CSV 分隔符等高级选项未支持折叠，且自定义 `NULL` 哨兵输入框横插在同排导致跳动。

#### `ExportSheetView` 重构目标布局示意

```text
┌────────────────────────────────────────────────────────────────────┐
│ [图标] 导出数据                   [测试 · 常规]  sales.orders       │  ← 粘性 subtleSurface 顶栏（高 ~52pt）
├────────────────────────────────────────────────────────────────────┤
│  ┌─ 导出范围 ────────────────────────────────────────────────────┐  │  ← 统一带描边分组卡片（spacing: 12）
│  │  (•) 当前选中 1 行                                            │  │
│  │  ( ) 当前已读结果 10 行                                       │  │
│  │  ( ) 发起全量流式读取导出（无分页上限）                       │  │
│  │      [仅选中全量自定义 SQL 时平滑展开带描边 SQL 核对块]       │  │
│  └───────────────────────────────────────────────────────────────┘  │
│  ┌─ 格式与编码 ──────────────────────────────────────────────────┐  │  ← 统一 84pt 右对齐标签列（AppFormRow）
│  │     导出格式  [ CSV | JSON ]                                  │  │
│  │     CSV 模式  [ RFC 4180 原始无损交换（默认） ▾ ]  [✓] 包含表头│  │
│  │    NULL 哨兵  [ 未加引号空字段 ▾ ]  [ \N (仅自定义时显现) ]   │  │
│  └───────────────────────────────────────────────────────────────┘  │
│  ┌─ 编码语义实时预览 ────────────────────────────────────────────┐  │  ← 带 0.75pt separator 边框 + textBackground
│  │  id,note,amount                                               │  │     紧凑自适应高度（minHeight: 88, maxHeight: 112）
│  │  18446744073709551615,,-42.50                                 │  │
│  │  2,"",100.00                                                  │  │
│  │  3,"=SUM(A1:A2)","""中文""",0.01                              │  │
│  └───────────────────────────────────────────────────────────────┘  │
│  ⓘ RFC 4180 原始无损交换模式：NULL 输出为未加引号空字段…           │  │  ← 轻量 tinted callout 条
├────────────────────────────────────────────────────────────────────┤
│ ⓘ 原子 0600 临时文件落盘，取消或磁盘满零损毁    [ 取消 ] [导出…]   │  ← 粘性 subtleSurface 底栏（绝不浮空）
└────────────────────────────────────────────────────────────────────┘
  窗口宽度 620pt，高度随内容自然适配（minHeight: 480, idealHeight: 内容高度, maxHeight: 680）或内置 ScrollView 顶部对齐
```

---

### 2.3 M4 新增页面与相关页面逐页 UI 体检

#### A. `ImportWizardSheet.swift` & `+Sections.swift`（CSV 导入向导）
1. **首屏 400+ pt 巨大死白（严重破坏第一印象）**：外层固定 `.frame(width: 800, height: 600)`，未选文件前只有顶部约 130 pt 的文件/格式卡片，下方整整 2/3 窗口空空如也。
2. **名为向导，实为杂乱长表单**：未按 `plan-m4.md §3.6.2` 设计清晰的四步指示条（`① 选择文件与格式 → ② 列映射与策略 → ③ 全文件预检 → ④ 执行与回执`），所有模块垂直叠加，文件选完+预检完后窗口过长，需要反复滚动才能点到底部按钮。
3. **表单排布拥挤且缺关键选项**：
   - 第 147–158 行把 2 个长文案 Checkbox 与 `NULL 哨兵` 输入框硬挤在同一行 `HStack`；
   - 第 160–172 行把超长枚举文案的 `冲突策略` 下拉（`"跳过重复行（INSERT IGNORE / ON CONFLICT DO NOTHING）"`）、`每批行数`、`全文件预检` 按钮全塞一行，极易截断；
   - 缺少 **分隔符选择**（`,` / `\t` / `;`）。
4. **列映射与预检预览排版缺陷**：
   - 映射行无法勾选“跳过/忽略某列”，修改 `首行为表头` 后不会重新解析列；
   - 预览标题写着 `"前 \(rows.count) 行解析预览"`（实际 20 行）但循环写死 `rows.prefix(6)`，图文不符；
   - 预览单元格用无定宽胶囊拼接，**各列上下完全不对齐**，且没有列头行；
   - 问题清单只硬截断前 12 条，未提示剩余条数也无滚动区。
5. **交互与规范细节**：
   - 出现英文 `"Protected 环境"`（应统一为「受保护环境」）；
   - `ReadOnlyGuard` 下无任何禁用原因横幅；
   - 导入执行中无进度指示和「取消导入」按钮；
   - 错误提示 `statusMessage` 藏在 `ScrollView` 最底部且用灰色小字，极易漏看。

#### B. `CreateTableSheet.swift`（新建表弹窗）
1. **列定义区缺表头且遗漏核心字段「默认值」**：
   - `ForEach($columns)` 上方没有列头栏，用户不知各框与复选框含义；
   - 模型 `AppDraftCreateColumn` 已有 `defaultValue`，但 UI **漏做了默认值输入列**；
   - 数据类型退化为裸 `TextField`，未复用已有的 `SchemaDataTypeComboBox`；
   - 表级属性（MySQL 引擎/字符集）同样退化为裸 `TextField`，未复用 `TablePropertiesEditSheet` 已沉淀的 `SchemaCharsetCatalog` 联动下拉（含排序规则 `collation`）。
2. **联动状态 Bug**：勾选 `PK` 后仅 `.disabled(col.nullable)` 却没把 `col.nullable` 同步置 `false`，导致出现「灰掉但打着勾的“可空”复选框」，产生强烈误导。
3. **固定高度留白与视觉割裂**：
   - 默认 2 列在 `height: 560` 窗口下出现较大底部留白；
   - 顶栏/底栏未用 `subtleSurface` 背景（与 `TablePropertiesEditSheet` 不统一）；`EnvironmentBadge` 夹在标题文字与库名中间，不如放顶栏右侧整洁；
   - `columnsSection` 用无边框 `subtleSurface`，`protectedConfirmSection` 混用英文 `"Protected 环境"`，错误提示沉底。

#### C. `ConnectionTlsCard.swift` & SSH/TLS 复合徽标（跨 4 个文件）
1. **四处展示互相矛盾（严重视觉 Bug）**：
   - 启用 SSH 隧道 + 远程 `TLS = Disabled` 时：
     - `ConnectionTlsCard.swift:71` 显示青色护盾「SSH 隧道加密，隧道内明文」；
     - **`ConnectionFormHeader`（`ConnectionFormSections.swift:77`）却显示红色开锁「明文传输」**；
     - **`ConnectionLauncherRow`（`ConnectionLauncherRow.swift:269`）与 `WorkspaceContextCapsule`（`WorkspaceToolbarView.swift:106`）**因仅判断 `tlsPolicy == .disabled`，把「SSH 隧道加密，隧道内明文」**错误染成危险红 + 警示三角**；
     - **`WorkspaceConnectionDetailsPopover`（`WorkspaceToolbarView.swift:208-246`）**完全不显示 SSH 跳板机信息，且仍写「明文传输 · 高风险」。
2. **SSH 表单细节与主表单不对齐**：
   - `ConnectionTlsCard.swift:115` 跳板机地址与端口输入框直接并排，缺少与上方主机地址行一致的 `ConnectionFormFieldLabel("端口", isRequired: true)`，且端口无数字校验反馈；
   - SSH 口令行右侧缺少与数据库密码行等宽对齐的 `keychainIndicatorPill`；
   - `syncSshFromPolicy()` 只挂在 `.onAppear`，切换编辑不同连接复用表单时（依赖 `formResetToken`）状态不会重置；
   - `ConnectionFormView.canProbeConnection` 未校验启用 SSH 时的必填跳板机地址/用户名，`hasUnsavedChanges` 漏判 `!sshPasswordInput.isEmpty`。

#### D. `ScriptRunReportView.swift`（脚本三段报告视图）
1. **段落编号与视觉顺序错乱**：渲染顺序为「失败语句（无编号） → 第一段 · 已执行 → 第三段 · 未执行」，跳过了“第二段”且第一段排在中间，建议调整为明确的三段式顺序（或顶部摘要卡片置顶错误快捷跳转，下方按 `第一段：已执行 → 第二段：失败位置 → 第三段：未执行` 严格顺排）。
2. **缺少 PG 事务中止态提示与待核实一键核验入口**：未渲染 `report.finalTransactionState == .inTransactionAborted` 的红色回滚横幅；断线未知态仅展示文本 `verificationId`，缺少直达 `VerificationProbeSheet` 的按钮。
3. **信息密度与交互可提升**：第一段未显示 `SELECT` 返回行数 `resultRowCount`，已执行/未执行行不支持点击跳转到对应 SQL 行。

#### E. 关联旧弹窗顺带排查（统一收口避免补丁式修补）
- **`TaskCenterView.swift`**：① 任务卡片使用无描边 `controlBackground`（浅色模式边界模糊）；② 仅允许取消 `taskKind == .export`，导致 M4 新增的 `ScriptRun` 和 `Import` 运行中任务在任务中心**无取消按钮**；③ 展开导入回执会暴露原始 JSON。
- **`VerificationProbeSheet.swift`**：固定 `.frame(width: 620, height: 500)` 在未点击核验前中间有约 220 pt 空洞空白，建议同步接入统一弹窗骨架。

---

## 第三部分：系统化整改建议与分阶段落地计划

### 3.1 抽象统一的 macOS Sheet 设计系统原语（彻底根治 UI 不协调）

在 `apps/macos/Packages/TableRayApp/Sources/TableRayApp/DesignSystem/` 下新增 `ModalSheetDesignSystem.swift`，供 **全部弹窗**（`ExportSheetView`、`CreateTableSheet`、`ImportWizardSheet`、`TablePropertiesEditSheet`、`VerificationProbeSheet`、`TaskCenterView`）共享：

1. **`AppModalSheetScaffold`（统一三段粘性骨架）**：
   - 顶栏（`subtleSurface` + `16×12 pt` 内边距 + 左侧图标/标题/等宽上下文路径 + 右侧 `EnvironmentBadge`）；
   - 内容区（顶部对齐 `ScrollView` + `16 pt` 内边距 + `12 pt` 卡片间距，**严禁无 `ScrollView` 的裸 `VStack` 在大固定高度中居中**；支持 `minHeight / idealHeight / maxHeight` 或按步骤切换内容，杜绝大面积死白）；
   - 底栏（`subtleSurface` + `16×10 pt` 内边距 + 左侧状态/安全提示或内联错误 + 右侧标准 `取消` + 主操作 `.borderedProminent` 按钮）。
2. **`AppFormGroupCard`（统一分组卡片）**：
   - `SemanticTokens.controlBackground`（或暗色 `subtleSurface`）+ `RoundedRectangle(cornerRadius: 10)` + `strokeBorder(SemanticTokens.separator.opacity(0.6), lineWidth: 0.75)` + `14×12 pt` 内边距，彻底解决浅色模式“白底融白底”问题。
3. **`AppFormRow`（统一右对齐固定标签列）**：
   - 复用 `ConnectionFormRow` 思路（默认标签列宽 `84 pt`，右对齐，`10 pt` 列间距，所有 `Picker` 均带 `.labelsHidden()`），彻底消除 `ExportSheetView` 等界面的阶梯错位。
4. **`AppCodePreviewBox`（统一代码/预览容器）**：
   - 使用 `SemanticTokens.textBackground` + `0.75 pt` `SemanticTokens.separator.opacity(0.7)` 描边 + 等宽字体 + 可选右上角「复制」按钮，用于导出预览、SQL 核对与 DDL 预览。
5. **统一状态徽标与中文术语**：
   - 封装 `ConnectionChannelBadge` 统一表达 4 种通道态：正常 TLS（灰锁）、证书未校验（橙三角）、远程明文（红开锁）、**SSH 隧道加密·隧道内明文（青色护盾 `network.badge.shield.half.filled`）**，在 `ConnectionFormHeader`、`ConnectionLauncherRow`、`WorkspaceContextCapsule`、`WorkspaceConnectionDetailsPopover` 四处一处定义、全局复用；
   - 全站统一中文术语「受保护环境」，清除散落的英文 `"Protected 环境"`。

---

### 3.2 按优先级排期的整改执行清单

#### 第一批（P0 · 引擎安全/稳定红线 + 全链路 SSH 透传）

1. **修复 `transport/src/ssh.rs` 三大隐患**：
   - 改写 `AskpassBundle` 消除 `O_WRONLY` 阻塞线程与密钥泄漏（改用带异步取消的 `0600` Unix Domain Socket 或非阻塞唤醒）；
   - 用 per-key 协作者修复 `acquire_lease_inner` 并发覆盖竞态，并为 `ActiveTunnel` 加 `Drop` 兜底；
   - 命令行增加 `--` 与参数合法性校验，落地异步 stderr 读取以精准识别 2FA 与主机密钥变更。
2. **修复 `postgres/src/session.rs` 隧道查询取消**：
   - 让 `PostgresCancelHandle` 在隧道模式下通过 `127.0.0.1:local_port` 调用 `cancel_query_raw`。
3. **打通 SSH 口令全链路（Rust FFI + Swift Keychain + Controller）**：
   - 扩展 `apply_row_changes`、`apply_single_table_ddl_plan`、`start_csv_import`、`start_export`、`probe_verification` 接收可选 `ssh_password: Option<String>`，底层统一改调 `connect_request_from_profile_with_ssh`；
   - `ConnectionCenterView` 持有 `@State sshPasswordInput` 传入 `ConnectionFormView`，在保存/编辑/删除/测试/打开工作区时通过 `KeychainStore` 托管独立 `ssh_cred_<uuid>`；`ConnectedWorkspaceController` 按需加载并透传 `sshPassword`；
   - `SanitizedProfileExport` 保留脱敏 `ssh_policy`（清空 `credential_ref`）。
4. **修复引擎崩溃与任务卡死**：
   - `transfer/import.rs` 修复 `&rec.cells[csv_idx]` 越界 panic、将所有 Phase 2 异常收敛到 `finish_import_failed`、将同步读文件迁入 `spawn_blocking`、修复 `NOT NULL DEFAULT` 映射 `NULL` 假阳性、将 `ImportReceiptDetail` 移出 `verification_guide`；
   - `schema/plan.rs` 与 `schema/apply.rs` 修复 PG 可空自增非法 SQL、建表后回读失败卡死 `running` 及防重预检吞错；
   - `query/script.rs` 与 `domain/src/sql_lexer.rs` 补齐运行中语句取消、`active_database` 追踪、`Protected` 脱敏、UTF-16 坐标与 `SOURCE`/`\"` 边界。

#### 第二批（P1 · 桌面主入口全量接线 + 重点 UI 重构）

5. **落地统一 Sheet 设计原语并重构 `ExportSheetView`**：
   - 用 `AppModalSheetScaffold` + `AppFormGroupCard` + `AppFormRow(labelWidth: 84)` + `AppCodePreviewBox` 重写 `ExportSheetView`，彻底消除上下死白、标签错位、白底隐身框；
   - 补齐 `EnvironmentBadge` 顶栏、禁用 0 行选区误选、`ScrollView` 防止全量 SQL 展开溢出。
6. **重构并接线 `ImportWizardSheet`**：
   - 改造为真正的**四步向导**（顶部步骤条 + 上一步/下一步，消除未选文件时 400 pt 死白）；
   - 增加分隔符选择、列映射「启用/忽略」开关与表头联动刷新、表格式等宽对齐预览（修复“前 20 行 vs 6 行”不一致）、进度条与取消按钮、受保护中文术语及只读护栏横幅；
   - 接入侧栏表右键菜单、表底栏菜单、`⌘K` 与 `ConnectedWorkspaceView`，导入后自动刷新表数据与任务中心。
7. **重构并接线 `CreateTableSheet`**：
   - 改用统一弹窗骨架与列头对齐表格，补齐「默认值」编辑列，复用 `SchemaDataTypeComboBox` 与 `SchemaCharsetCatalog`（MySQL 引擎/字符集/排序规则联动下拉），修复勾选 `PK` 同步取消 `nullable`；
   - 接入侧栏库/Schema 右键菜单、`⌘K` 与 `ConnectedWorkspaceView`，建表成功后自动刷新对象树并打开新表标签。
8. **接线 `ScriptRunReportView`、SQL 补全浮窗与整窗关闭保护**：
   - `SqlTabWorkspaceView` 增加「运行整份脚本 (`⌘⇧↵`)」调用 `executeScriptRun`，在结果区支持切换/渲染修正后的三段式 `ScriptRunReportView`（含 PG 事务中止回滚横幅与待核实一键核验入口）；
   - 新建 `SqlCompletionPopover.swift` 接入 `SqlEditorTextView.swift`（`⌃Space` / 防抖触发 / `↑↓TabEnter` / `Esc` 优先关闭 / 严格 `hasMarkedText()` 零干扰）；
   - 在 `AppRuntime` / `WorkspaceSceneHost` / `TableRayShellAppDelegate` 接入 `NSWindowDelegate.windowShouldClose` 与 `applicationShouldTerminate`，调用扩展后的 `WindowCloseGuardSummary`（纳入运行中 `ScriptRun`/`Import` 任务）弹出单一汇总确认框；
   - 修复 `TaskCenterView` 允许取消运行中的 `ScriptRun` 和 `Import` 任务；统一全站 `ConnectionChannelBadge` 消除 SSH 隧道内明文红警矛盾。

#### 第三批（P2 · 真实双库集成与实机视觉验收）

9. **补齐 `M4-10` 自动化双库验收与 `S5` 真实 `sshd` 验证**：
   - 新增 `fixtures/ssh/`、`engine/crates/acceptance/src/s5_ssh_tunnel.rs`、`engine/crates/acceptance/src/m4_t04_t06_script.rs` 与 `scripts/test-dbs.sh --m4`；
   - 实跑双库（`mysql:8.4.4`、`postgres:17.2`）验证：真实 SSH 隧道 + `SSH_ASKPASS` 零残留 + 50 次开关零孤儿进程 + `known_hosts` 篡改阻断 + TLS 负向矩阵 + `CreateTable` + DDL 并发漂移/断线 + CSV 往返/中断/剩余行导出 + `ScriptRun` 断线待核实；
   - 为 `runtime/src/query/script.rs` 补充 mock-driver 单元测试。
10. **完成 `M4-11` 实机 `R3` 视觉复核与台账诚实回写**：
    - 在 `1440×900`、`1280×800`、`1024×700` 三断点及浅色/深色/高对比度下，逐页截屏复核重构后的 `ExportSheetView`、`CreateTableSheet`、`ImportWizardSheet`、`ConnectionFormView`、`ScriptRunReportView` 与 `TablePropertiesEditSheet`；
    - 补录 M3 遗留的 `./scripts/bench-results.sh` 与 `--release` 构建证据，更新 `docs/plan-m4.md` 台账后解锁 M5。
