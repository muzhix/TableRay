# TableRay 脚本使用说明

本目录包含 TableRay 的本地开发、构建、绑定生成、质量门禁与测试脚本。所有脚本均在仓库根目录执行，并统一启用 `set -euo pipefail`。

## 脚本总览

| 脚本 | 用途 | 适用平台 |
|---|---|---|
| `dev-macos.sh` | 本地快速增量构建 + 自动重启 `TableRay.app`，支持 `--watch` 文件监听热重启 | macOS (Apple Silicon) |
| `build-macos.sh` | 编译并签名 `TableRay.app`（支持 Debug / Beta / Release 与按需跳过 Rust） | macOS (Apple Silicon) |
| `gen-bindings.sh` | 编译 `tableray-ffi`、生成 UniFFI Swift 绑定并组装 `TableRayCoreFFI.xcframework` | macOS / Linux |
| `check.sh` | 唯一权威验收门禁（Rust 格式/lint/许可/边界/单测 + Swift 格式/lint/单测） | macOS / Linux |
| `check-boundaries.sh` | 校验 Rust 7-crate 依赖 DAG、无 I/O 域边界与 Swift/资源红线 | macOS / Linux |
| `doctor.sh` | 检查芯片、OS、Xcode、Swift、Rust、Docker 与 `icon/` 资产完整性 | macOS / Linux |
| `dev-dbs.sh` | 启停本地 Docker `mysql:8.4.4` + `postgres:17.2` 测试容器并导入 `fixtures/` | macOS / Linux |
| `test-dbs.sh` | 运行真实 MySQL 8.4 + PostgreSQL 17 集成与故障注入测试 | macOS / Linux |
| `bench-results.sh` | 运行宽表、百万行流式导出与冷启动性能采样 | macOS / Linux |
| `bump_version.sh` | 一键同步调整整个项目的版本号（Rust workspace、`Cargo.lock` 与 macOS `Info.plist`） | macOS / Linux |
| `package-dmg.sh` | 构建 Release `TableRay.app` 并打包 `TableRay-<版本>-macOS.dmg` | macOS (Apple Silicon) |
| `lib.sh` | 公共辅助函数库（供其他脚本 `source`，不单独执行） | macOS / Linux |

---

## 1. macOS 日常开发与热重启（`dev-macos.sh`）

替代手动反复执行 `build-macos.sh --release` + `open ...`。默认使用 **Debug + `--auto-rust`**，仅在 Rust 或绑定源码变动时才重编 Rust，纯改 Swift UI 时通常数秒内完成增量编译并自动重启。

### 常用命令

```bash
# 监听文件变动，保存后自动增量编译并重启 Debug 版 TableRay.app（推荐）
./scripts/dev-macos.sh --watch

# 后台重启，不抢当前编辑器焦点（open -g）
./scripts/dev-macos.sh --watch --no-activate

# 仅监听 apps/macos 与 icon（忽略 engine/ 变动）
./scripts/dev-macos.sh --watch --swift-only

# 单次快速增量构建并重启
./scripts/dev-macos.sh

# 若需要以 Release 渠道运行并监听
./scripts/dev-macos.sh --release --watch
```

### 全部参数

| 参数 | 说明 |
|---|---|
| `-w`, `--watch` | 监听源码变动，防抖后自动增量编译并重启 `TableRay.app`（编译失败时保留旧窗口，不中断监听） |
| `--swift-only` | 在 `--watch` 模式下仅监听 `apps/macos/` 与 `icon/` |
| `--force-rust` | 首次构建强制执行 `gen-bindings.sh` |
| `--skip-rust` | 始终跳过 `gen-bindings.sh`（需已存在 `TableRayCoreFFI.xcframework`） |
| `--no-activate` | 使用 `open -g` 后台重启，不抢焦点 |
| `--debug` / `--beta` / `--release` | 选择构建配置（默认 `--debug`） |
| `--team <TEAM_ID>` / `--identity <NAME>` / `--unsigned` | 透传签名参数给 `build-macos.sh` |
| `-h`, `--help` | 查看帮助信息 |

> **渠道隔离提示**：`Debug`、`Beta` 与 `Release` 的 Bundle ID、Keychain Service 和数据目录互相独立（如 `TableRay-Debug` 与 `TableRay`）。首次从 Release 切到 Debug 开发时，需要单独配置或导入测试连接。

---

## 2. 构建 `TableRay.app`（`build-macos.sh`）

```bash
# 默认 Debug 构建（会刷新 Rust 绑定并校验签名）
./scripts/build-macos.sh

# 智能跳过未变动的 Rust 构建（推荐本地手动构建时使用）
./scripts/build-macos.sh --debug --auto-rust

# 强制跳过 Rust（仅重编 Swift / Xcode 工程）
./scripts/build-macos.sh --debug --skip-rust

# Release / Beta 构建
./scripts/build-macos.sh --release
./scripts/build-macos.sh --beta

# 无签名构建（CI 或未配置证书时使用）
./scripts/build-macos.sh --debug --unsigned
```

### 本地签名配置

复制 `apps/macos/TableRayShell/Config/LocalSigning.xcconfig.example` 为 `apps/macos/TableRayShell/Config/LocalSigning.xcconfig`（已 gitignore），填入自己的 `DEVELOPMENT_TEAM`（或通过 `--team <TEAM_ID>` / 环境变量 `TABLERAY_DEVELOPMENT_TEAM` 传入），可避免无签名构建反复触发 macOS Keychain 授权弹窗。

构建产物位于：
`apps/macos/build/DerivedData/Build/Products/<Debug|Beta|Release>/TableRay.app`

---

## 3. Rust 静态库与 UniFFI Swift 绑定（`gen-bindings.sh`）

```bash
# 生成 Debug 绑定与 TableRayCoreFFI.xcframework
./scripts/gen-bindings.sh

# 生成 Release 绑定与 TableRayCoreFFI.xcframework
./scripts/gen-bindings.sh --release

# 仅校验仓库内生成文件是否与 Rust FFI 同步（CI 漂移检查，不修改文件）
./scripts/gen-bindings.sh --check
```

**增量缓存机制**：
- 在 Apple Silicon macOS 上仅编译一次 `--target aarch64-apple-darwin`（同时生成 `dylib` 与 `staticlib`）。
- 仅在生成的 Swift / Header 内容有 `diff` 时才覆写 `apps/macos/Packages/TableRayBridge/Sources/TableRayBridge/Generated/`，避免破坏 Xcode 增量缓存。
- 仅在 `profile`、`libtableray_ffi.a` 或 `Headers/` 的 SHA-256 指纹变化时才重建 `TableRayCoreFFI.xcframework`（缓存指纹位于 `apps/macos/build/.xcframework-stamp`）。

---

## 4. 环境检查、质量门禁与双库测试

```bash
# 环境与工具链体检
./scripts/doctor.sh

# 全量质量门禁（交付前必跑）
./scripts/check.sh
./scripts/check.sh --engine-only   # 仅跑 Rust 侧检查

# 本地 Docker 双库测试环境（mysql:8.4.4 + postgres:17.2 + fixtures/）
./scripts/dev-dbs.sh up
./scripts/dev-dbs.sh down

# 运行真实双库集成与故障注入测试
./scripts/test-dbs.sh              # 全部
./scripts/test-dbs.sh --mysql      # 仅 MySQL 8.4
./scripts/test-dbs.sh --pg         # 仅 PostgreSQL 17

# 性能与内存基准采样
./scripts/bench-results.sh
```

---

## 5. 一键调整项目版本（`bump_version.sh`）

统一同步 Rust 引擎工作区（`engine/Cargo.toml` 的 `[workspace.package].version`，由 7 个 crate 共同继承并编译进 `EngineInfo.engine_version`）、`engine/Cargo.lock`（离线仅更新 workspace 条目，不升级外部依赖）与 macOS 壳层 `apps/macos/TableRayShell/Info.plist`（`CFBundleShortVersionString` 取 `MAJOR.MINOR.PATCH` 核心版本号，`CFBundleVersion` 默认自增 `+1`）。

```bash
# 查看当前各端版本号
./scripts/bump_version.sh show

# 校验 Cargo.toml / Cargo.lock / Info.plist 版本是否一致
./scripts/bump_version.sh --check

# 指定完整 SemVer 版本号（Info.plist 自动取核心三段，build 号默认 +1）
./scripts/bump_version.sh 0.4.0
./scripts/bump_version.sh 0.5.0-beta.1

# 按语义位递增（major / minor / patch），可附带 --pre 预发布标签
./scripts/bump_version.sh minor
./scripts/bump_version.sh minor --pre beta.1
./scripts/bump_version.sh patch --keep-build

# 仅递增 macOS CFBundleVersion（不改 SemVer）
./scripts/bump_version.sh build

# 预演改动，不写盘
./scripts/bump_version.sh 1.0.0 --build 100 --dry-run
```

---

## 6. 打包可供下载的 DMG（`package-dmg.sh`）

默认先执行 `./scripts/build-macos.sh --release`，再把 `TableRay.app` 与 `Applications` 快捷方式打进压缩 DMG。产物路径为 `dist/TableRay-<版本>-macOS.dmg`，版本号取自应用 `CFBundleShortVersionString`。

```bash
# 本地 Release 构建并打包
./scripts/package-dmg.sh

# CI / 无证书环境：无签名构建后打包
./scripts/package-dmg.sh --unsigned

# 已有 Release 产物时跳过重编
./scripts/package-dmg.sh --skip-build --version 0.1.0
```

GitHub 发布由 `.github/workflows/release.yml` 触发：推送 `x.x.x` 或 `vx.x.x` tag，或在 Actions 页面手动运行并填写已存在的同格式 tag。流水线会校验 tag 与工程版本一致，跑 `./scripts/check.sh`，再发布 DMG 到对应 GitHub Release。
