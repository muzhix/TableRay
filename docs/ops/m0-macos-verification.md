# TableRay M0 本地 macOS 验证指南

> 面向 Apple Silicon（`arm64`）macOS 15.0+ 本机：逐步骤验证已合入 `main` 的 M0 第一波成果（Rust 核心引擎、双库 TLS/驱动尖刺 `S3a/S3b`、UniFFI Swift 绑定与 `XCFramework` 构建、`S2` Rust 侧基准），并给出在 macOS 实机补齐第二波准出项（`S1`、`S2 Swift 侧`、`S4` 与 `TableRay.app` 构建）的完整操作清单。

| 元信息 | 内容 |
|---|---|
| **适用阶段** | `M0 · 工程骨架与核心尖刺` |
| **目标环境** | Apple Silicon（`arm64`）· macOS `15.0+` |
| **依据文档** | [docs/plan-m0.md](../plan-m0.md) · [docs/acceptance/D00.md](../acceptance/D00.md) · [dev-landing.md](../../dev-landing.md) · [DESIGN.md](../../DESIGN.md) |
| **数据安全红线** | 全程仅使用 `fixtures/` 合成数据与本机 Docker/OrbStack 临时容器（`mysql:8.4.4` / `postgres:17.2`），**严禁访问个人数据库或读取个人 Keychain** |

---

## 0. 验证前总览：当前 `main` 上哪些可以直接跑通？

| 验证项 | 当前 `main` 状态 | 本机 macOS 验证命令 | 预期结果 |
|---|---|---|---|
| 工具链与 `icon/` 资产体检 | 已就绪 | `./scripts/doctor.sh` | 退出码 `0`（同时给出 `S1` 主图标方案建议） |
| Rust 格式 / Clippy / 许可 / DAG 边界 / UniFFI 零漂移 / 14 项单测 | 已就绪 | `./scripts/check.sh --engine-only` | 6/6 全绿 |
| `arm64` 静态库与 `TableRayCoreFFI.xcframework` 构建 | 已就绪 | `./scripts/gen-bindings.sh && ./scripts/gen-bindings.sh --check` | 产出 `.xcframework` 且绑定零漂移 |
| MySQL 8.4.4（`S3a`）+ PostgreSQL 17.2（`S3b`）真实双库集成 | 已就绪 | `./scripts/dev-dbs.sh up && ./scripts/test-dbs.sh --all` | `S3a` 5/5 + `S3b` 5/5 全绿 |
| `S2` Rust 侧 `10 万行 × 20 列` Release 基准 | 已就绪 | `cargo run --manifest-path engine/Cargo.toml --release -p tableray-acceptance -- --suite s2-rust` | 输出本机 Apple Silicon `P50 / P95 / Max` |
| 完整 `./scripts/check.sh`（含 SwiftLint / `swift test`）与 `./scripts/build-macos.sh` | **待 `M0-06` 实机建工程** | `./scripts/check.sh` / `./scripts/build-macos.sh` | 在 `M0-06` 创建 `TableRay.xcodeproj` 与 `TableRayApp` 前，脚本会**明确非零报错提示 `pending M0-06`**（符合反伪绿灯规范） |

---

## 1. 环境准备（一次性配置）

### 1.1 拉取最新 `main` 代码

```bash
git fetch origin
git checkout main
git pull --ff-only origin main
```

### 1.2 安装并校验本机工具链

1. **Xcode 16.2+（若测试 `icon/TableRay.icon` 双外观需 Xcode 26+）**：
   确保 `xcode-select` 指向完整的 `Xcode.app`，而非仅 CommandLineTools（`xcodebuild -create-xcframework` 依赖完整 Xcode）：
   ```bash
   xcode-select -p
   # 若输出为 /Library/Developer/CommandLineTools，请切换：
   # sudo xcode-select -s /Applications/Xcode.app/Contents/Developer
   xcodebuild -version
   swift --version
   ```
2. **Rust `1.101.0` 与 `aarch64-apple-darwin` target**（仓库根目录已含 `rust-toolchain.toml`，`rustup` 会自动识别）：
   ```bash
   rustup show
   rustup target add aarch64-apple-darwin
   ```
3. **质量守卫工具（`cargo-deny 0.22.3`、`swiftformat`、`swiftlint`）**：
   ```bash
   # 安装锁定版本 cargo-deny（或直接运行 .agents/setup.sh）
   ./.agents/setup.sh

   # 安装 Swift 格式与设计守卫工具
   brew install swiftformat swiftlint
   ```
4. **容器运行时（OrbStack 或 Docker Desktop）**：
   启动 OrbStack / Docker Desktop，确认 daemon 可达且镜像已就绪：
   ```bash
   docker info --format '{{.ServerVersion}}'
   docker pull mysql:8.4.4
   docker pull postgres:17.2
   ```

---

## 2. 第一部分：验证已合入 `main` 的 M0 第一波成果

按以下 5 步依次执行，每一步均应返回退出码 `0`：

### 步骤 1：运行环境与资产体检

```bash
./scripts/doctor.sh
```

**验收要点**：
- 输出 `Apple Silicon arm64 host detected`、`Pinned Rust 1.101.0 active`、`aarch64-apple-darwin target installed`、`cargo-deny installed (cargo-deny 0.22.3)`；
- 输出本机 Xcode / Swift / `swiftformat` / `swiftlint` 版本，以及 `icon/` 7 项资产全部 `[OK]`；
- 记录 Xcode 主版本对应的 `S1` 建议（Xcode 26+ 优先验证 `icon/TableRay.icon`，Xcode 16.x 提前准备 `icon/Classic.xcassets` 兜底）；
- 末尾显示 `doctor.sh completed with 0 blocking issues.`。

### 步骤 2：运行核心引擎权威门禁

```bash
./scripts/check.sh --engine-only
```

**验收要点（6/6 全绿）**：
1. `rustfmt --check` 零格式差异；
2. `cargo clippy --workspace --all-targets -- -D warnings` 零警告；
3. `cargo deny check` 显示 `advisories ok, bans ok, licenses ok, sources ok`（零 GPL/AGPL、零 `openssl-sys` / `native-tls`）；
4. `check-boundaries.sh` 通过 7-crate DAG、`tableray-domain` 纯无 I/O 与资产红线检查；
5. `gen-bindings.sh --check` 显示 `UniFFI Swift bindings are 100% in sync (zero drift).`；
6. `cargo test --workspace` 全部 14 个单元测试通过。

### 步骤 3：在 macOS 上实测构建 `arm64` 静态库与 `XCFramework`

Linux 远程环境无法执行 `xcodebuild -create-xcframework`，这一步是 macOS 本机的关键首验：

```bash
./scripts/gen-bindings.sh
./scripts/gen-bindings.sh --check
ls -la apps/macos/Packages/TableRayBridge/Binaries/TableRayCoreFFI.xcframework
```

**验收要点**：
- 成功编译 `aarch64-apple-darwin` 静态库 `libtableray_ffi.a` 并组装产出 `apps/macos/Packages/TableRayBridge/Binaries/TableRayCoreFFI.xcframework`；
- `./scripts/gen-bindings.sh --check` 报零漂移；
- 运行 `git status -s` 确认工作区干净（`Binaries/*.xcframework/` 已在 `.gitignore` 中排除，不会污染 Git，且 `TableRayBridge.swift` 与 Linux 生成物字节级一致）。

### 步骤 4：启动本机双库容器并跑通 `S3a` + `S3b` 真实集成验证

```bash
./scripts/dev-dbs.sh up
./scripts/dev-dbs.sh status
./scripts/test-dbs.sh --all
```

也可以按引擎单独运行复测：

```bash
./scripts/test-dbs.sh --mysql
./scripts/test-dbs.sh --pg
```

**验收要点**：
- `[S3a] PASS — all 5 MySQL 8.4.4 verification suites passed`：
  - `caching_sha2_password` 错密映射 `Auth`、`tableray_ro` 写拦截映射 `Permission`；
  - 四档 `tls_policy` 6 组正反例全部符合预期（`VerifyFull(127.0.0.1)` 与 `VerifyCa(untrusted CA)` 均 `BLOCKED`）；
  - `TypedValue` 精度矩阵、空表、`sp_multi_result_ok`、`sp_multi_result_partial_err`（保留第 1 结果集 + 捕获第 2 结果集错误）全过；
  - `KILL QUERY` 20 轮并发取消零误杀、`ReadOnlyGuard`（MySQL 1792）拦截写入。
- `[S3b] PASS — all 5 PostgreSQL 17.2 verification suites passed`：
  - `SCRAM-SHA-256`、四档 `tls_policy` 6 组正反例全过；
  - Extended Query `RowStream`、二进制 `NUMERIC`/`TIMESTAMPTZ`/`BYTEA`/`UUID`/`JSONB`、自定义枚举/复合类型未知 OID 保原字节、`public.orders` vs `audit.orders` 多 Schema 隔离全过；
  - 协议 `CancelToken` 20 轮 + `pg_cancel_backend` 回退、`InTransactionAborted (25P02)` + `ROLLBACK` 恢复、`ReadOnlyGuard (25006)` 全过。

验证完成后清理临时容器（不留后台残留）：

```bash
./scripts/dev-dbs.sh down
```

### 步骤 5：在 Apple Silicon 上运行 `S2` Rust 侧 Release 基准

```bash
cargo run --manifest-path engine/Cargo.toml --release -p tableray-acceptance -- --suite s2-rust
```

**验收要点**：
- 输出 `[S2-Rust] PASS — 100000 rows x 20 cols (196 batches/run, 20 rounds)`；
- 记录 Apple Silicon 本机首批（`512 × 20`）`P50 / P95 / Max` 与全量 10 万行耗时（对比参考：Linux x86_64 实测首批 `P95 = 1.37 ms`，远低于 `40 ms` 跨 FFI 总预算）。

### 步骤 6（可选）：核对反伪绿灯行为与远端 CI 状态

```bash
# 在 M0-06 尚未创建 TableRay.xcodeproj 前，build-macos.sh 必须明确非零退出而非假成功：
./scripts/build-macos.sh || echo "Expected failure until M0-06 creates TableRay.xcodeproj"

# 若已安装 gh CLI，可查看刚推送后触发的双轨 CI 状态：
gh run list --limit 5
```

---

## 3. 第二部分：在本地 macOS 完成 M0 第二波准出闭环（进 M1 前必做）

第一波 5 步全绿后，进入 M1 前只需在 Apple Silicon macOS 本机依次完成以下 4 张剩余卡（详见 [docs/plan-m0.md §3.3、§3.5、§4](../plan-m0.md)）：

| 顺序 | 卡片 / 尖刺 | 核心动作 | 量化准出门禁 | 必产 ADR / 证据 |
|---:|---|---|---|---|
| 1 | **`M0-06` + `S1`** | 用 Xcode 创建薄 `apps/macos/TableRay.xcodeproj`、`TableRayShell/`（含 `Debug` / `Beta` / `Release` 三份 `.xcconfig`）与 `Packages/TableRayApp/`（`Localizable.xcstrings`、`AppAssets.swift`、最小原生主窗/关于窗）；挂入 `icon/TableRayUI.xcassets` 与 `icon/TableRay.icon` 实测浅色/深色/自动切换（不兼容则切 `icon/Classic.xcassets` + `TableRayDockAppearance`） | `xcodebuild` 零报错、明暗外观正常切换、三渠道 Bundle ID / Keychain Service / 数据目录隔离单测全绿 | `docs/adr/0005-app-icon-toolchain-selection.md` + 明暗外观截图 |
| 2 | **`M0-07 (Swift 侧)` + `S2`** | 在 `TableRayApp/Services/EngineClient.swift` 接入 `TableRayBridge`，以 Release 构建跑 20 轮 `10 万行 × 20 列` 跨 FFI 拉取与 `next_events` 长轮询，使用 Instruments Leaks 检查 | 首批（`512 × 20`）跨 FFI 解码至 Swift 可用 **`P95 ≤ 40 ms`**，20 轮无内存泄漏、`Task.cancel` 干净退出；超预算则按 ADR-0003 切紧凑二进制帧 | `docs/adr/0006-uniffi-batch-encoding-and-polling.md` |
| 3 | **`M0-08` + `S4`** | 在隔离基准视图中绑定 AppKit `NSTableView`（`200 列 × 10 万行` + 含 `8 MiB Unloaded` 预览），连续 30 s 60 Hz 纵横滚动采样 | 主线程帧耗时 **`P95 ≤ 20 ms`**，全程零次 **`> 100 ms`** 停顿；不达标则启用虚拟列裁剪或立项局部自绘 | `docs/adr/0009-nstableview-wide-grid-performance.md` |
| 4 | **`M0-09` 收口** | 运行完整 `./scripts/check.sh`（含 `swiftformat`、`swiftlint --strict`、`swift test`）与 `./scripts/build-macos.sh`（Debug & `--release`），补全 [docs/acceptance/D00.md](../acceptance/D00.md) 与 [docs/plan-m0.md](../plan-m0.md) §7 台账 | 完整 `./scripts/check.sh`、`./scripts/test-dbs.sh --all`、`./scripts/build-macos.sh` 及 GitHub Actions `engine-linux` + `macos-app` 双轨全绿 | 更新 `docs/acceptance/D00.md` 与 `docs/plan-m0.md` |

---

## 4. 常见问题排查（macOS）

1. **`xcodebuild: error: tool 'xcodebuild' requires Xcode, but active developer directory '/Library/Developer/CommandLineTools' is a command line tools instance`**
   - 执行 `sudo xcode-select -s /Applications/Xcode.app/Contents/Developer`，再重跑 `./scripts/doctor.sh` 与 `./scripts/gen-bindings.sh`。
2. **`aarch64-apple-darwin` target 缺失导致 `./scripts/gen-bindings.sh` 失败**
   - 执行 `rustup target add aarch64-apple-darwin`（确保针对锁定工具链 `1.101.0` 安装）。
3. **本机 `13306` 或 `15432` 端口已被其他服务占用**
   - 可在启停与测试时通过环境变量临时覆盖端口：
     ```bash
     TABLERAY_TEST_MYSQL_PORT=23306 TABLERAY_TEST_PG_PORT=25432 ./scripts/dev-dbs.sh up
     TABLERAY_TEST_MYSQL_PORT=23306 TABLERAY_TEST_PG_PORT=25432 ./scripts/test-dbs.sh --all
     ./scripts/dev-dbs.sh down
     ```
4. **首次运行 `dev-dbs.sh up` 等待 MySQL/PG 超时或需要重置证书**
   - 运行 `./scripts/dev-dbs.sh reset` 清理旧容器与 `fixtures/.generated/certs/` 后重新生成证书并初始化。
5. **Docker 权限或 OrbStack 未启动**
   - 先启动 OrbStack / Docker Desktop 应用，确保 `docker ps` 正常返回，再执行 `./scripts/dev-dbs.sh up`。

---

## 5. 本机 macOS 验证记录回填模板

跑完第 2 节后，可将以下信息直接回填至 [docs/plan-m0.md §7.2](../plan-m0.md) 与 [docs/acceptance/D00.md](../acceptance/D00.md)：

```markdown
- **macOS 实机验证环境**：
  - 芯片与系统：Apple M_ / macOS 15.x (`uname -m`: arm64)
  - Xcode / Swift：Xcode __.__ / Swift 6.__
  - Rust / cargo-deny：rustc 1.101.0 / cargo-deny 0.22.3
  - 容器环境：OrbStack / Docker Desktop __.__
- **第一波本地复验结果**：
  - `./scripts/doctor.sh`：通过 / 失败（附说明）
  - `./scripts/check.sh --engine-only`：通过 / 失败
  - `./scripts/gen-bindings.sh && ./scripts/gen-bindings.sh --check`：XCFramework 产出通过，零漂移
  - `./scripts/test-dbs.sh --all`：S3a 5/5 (__s)，S3b 5/5 (__s)
  - `S2-Rust` Release（Apple Silicon）：首批 `P50=__ms / P95=__ms / Max=__ms`；全量 10 万行 `P50=__ms / P95=__ms`
```
