<p align="center">
  <a href="README.md">English</a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="icon/TableRay.icon/Assets/TableRay-Dark.png">
    <img src="icon/TableRay.icon/Assets/TableRay-Light.png" width="96" alt="TableRay">
  </picture>
</p>

<h1 align="center">TableRay</h1>

<p align="center">
  <strong>一款由 Rust 驱动，兼具专业能力与优雅体验的 macOS 原生数据库管理工具。</strong><br>
  面向同时维护多套环境的后端与全栈开发者。
</p>

<p align="center">
  <a href="https://github.com/muzhix/TableRay/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/muzhix/TableRay/ci.yml?branch=main&style=flat-square&label=ci"></a>
  &nbsp;
  <img alt="状态" src="https://img.shields.io/badge/status-pre--1.0-C9842A?style=flat-square">
  &nbsp;
  <img alt="平台" src="https://img.shields.io/badge/platform-macOS%2015%2B%20Apple%20Silicon-3E4C59?style=flat-square">
  &nbsp;
  <img alt="Swift 6" src="https://img.shields.io/badge/swift-6-C9842A?style=flat-square&logo=swift&logoColor=white">
  &nbsp;
  <img alt="Rust 1.101.0" src="https://img.shields.io/badge/rust-1.101.0-3E4C59?style=flat-square&logo=rust&logoColor=white">
</p>

<p align="center">
  本仓库还没有产品演示录像。
</p>

TableRay 是一款原生 macOS 数据库客户端，适合同时开着多套环境的人：开发、预发、生产可以并排打开。连接配置带着环境身份，浏览、草稿、比较、写入都认这份身份。会话、类型化值、变更计划和回执放在无界面的 Rust 引擎里。macOS 界面以键盘为主，工作区也跟着这份身份走。

应用可以离线启动，不需要云账号，也不起本地守护进程。凭据存在 macOS Keychain。表格里改的数据先留在本地草稿，等你做带目标环境名的提交，才会写进数据库。`⌘S` 只保存本地文件或草稿。

仓库还没到 1.0，当前做到 M4。公开的 GitHub Release 还没发布。工作区大部分标签现在是简体中文；品牌文案有英文和简体中文。

## 能力范围

- 管理连接配置、环境标签和安全护栏，也能配 TLS 策略和 SSH 隧道。
- 浏览 MySQL 8.4 和 PostgreSQL 17 的对象。PostgreSQL 路径带模式命名空间。
- 在独立查询会话里跑 SQL，可以取消，支持多结果集，也能处理 PostgreSQL 的事务中止。
- 表格编辑先存在本地，审查并核对冲突后，再在短事务里提交。
- 改单表的结构、索引和表属性，按风险核对后在原表执行。
- 导出 CSV 或 JSON。导入 CSV 时先整文件预检，再按批写入，出错就停。
- 后台任务进任务中心。写入结果不清楚时留下待核实项，不会自动重放。

1.0 面向 Apple Silicon 上的 macOS 15+，数据库是 MySQL 8.4 和 PostgreSQL 17。跨环境结构比较和迁移脚本导出放在 M5。签名 `.dmg` 分发放在 M6。Intel 构建、Windows 或 Linux 桌面端、SQLite、Redis、跨方言比较，都不在 1.0 范围里。

## 安装

公开的 GitHub Release 还没发布。仓库有 `v0.1.0` 这个 tag，但还没有可下载的 `TableRay-<版本>-macOS.dmg`。签名分发仍放在 M6。现在可以从本仓库构建 `TableRay.app`，也可以在本地打一份磁盘映像。

需要：

- Apple Silicon（`arm64`）上的 macOS 15 或更高版本
- Xcode 16.2 或更高版本（双外观 `.icon` 优先用 Xcode 26+）
- `rust-toolchain.toml` 锁定的 Rust 1.101.0
- `./scripts/check.sh` 要用的 `cargo-deny` 0.22.3

```bash
git clone https://github.com/muzhix/TableRay.git
cd TableRay
./scripts/doctor.sh
./scripts/build-macos.sh --release
open apps/macos/build/DerivedData/Build/Products/Release/TableRay.app
```

本地打包磁盘映像：

```bash
./scripts/package-dmg.sh
```

产物是 `dist/TableRay-<版本>-macOS.dmg`。没有签名身份就加 `--unsigned`。推送版本 tag，或手动运行并指定已有 tag 后，`.github/workflows/release.yml` 可以把同一份未签名 DMG 发到 GitHub Release。Developer ID 签名与公证仍是 M6 门禁。未签名构建第一次打开时，macOS 可能要求右键 → 打开。

`build-macos.sh` 要在 macOS 上跑，并且需要 Xcode。本地签名时，把 `apps/macos/TableRayShell/Config/LocalSigning.xcconfig.example` 复制为 `apps/macos/TableRayShell/Config/LocalSigning.xcconfig`，填上 Team ID；也可以传 `--team <TEAM_ID>`。没有签名身份就加 `--unsigned`。

Debug、Beta、无签名构建、DMG 打包，以及其他脚本，见 [scripts/README.md](scripts/README.md)。

## 快速开始

```bash
./scripts/dev-macos.sh
```

这条命令会编出 Debug 版 `TableRay.app` 并打开。然后：

1. 第一次启动时点 **新建连接配置**。凭据存在本机 Keychain。
2. 从连接中心打开这个连接的工作窗口。
3. 从对象侧栏或 `⌘K` 打开一张表。按 `Space` 查看当前行。
4. 按 `⌘T` 新建 SQL 标签，再用 `⌘Return` 运行当前语句或选区。
5. 在网格里编辑带主键的表。改动先留在本地草稿，点 **提交修改** 才写库；安全护栏要求再核对一次时，点 **审查并提交**。

`⌘S` 保存本地 SQL 文件或草稿，不会写数据库。

## 功能

| 区域 | 可以做什么 |
| --- | --- |
| 连接 | 保存连接配置、环境标签、安全护栏、TLS 策略和 SSH 隧道设置 |
| 浏览 | 延迟加载对象树、按稳定键分页、筛选、排序，以及按需拉取完整值 |
| SQL | 独立查询会话、运行语句或选区、取消，以及多结果集 |
| 编辑 | 本地草稿、撤销、SQL 预览、短事务提交，以及三值冲突审查 |
| 结构 | 单表结构、索引、表属性、新建表，以及按风险核对后在原表执行 |
| 交换 | CSV / JSON 流式导出、CSV 预检导入，以及统一任务中心 |
| 安全 | 未知提交的待核实项、对象级或库级写入门控，以及不泄露业务信息的菜单栏 |

当前仓库还没有跨环境结构比较。1.0 的比较只导出迁移脚本和预检清单，不会直接改另一套环境。

## 安全

- 展示、草稿、比较、写入计划都绑完整目标身份。PostgreSQL 有 schema 时一并带上。
- 写入和冲突复核只用原始类型化值，不会拿格式化后的单元格文本去拼 SQL。
- 表格里的修改先留在本地，直到你做带目标环境名的提交。`Protected` 档位要再确认一次。
- 预览和审查不加数据库写锁。真正提交时，在短事务里回读已加载的列。
- 写入后如果没收到回执，TableRay 会记下待核实项，不会自己再提交一次。
- 结果被截断或不完整时，界面会标明。菜单栏不显示主机、库名、SQL 和凭据。

## 开发

```bash
./scripts/check.sh
./scripts/dev-macos.sh --watch
```

`check.sh` 是本地和 CI 的门禁。Linux 上跑 Rust 引擎检查。Swift 格式、lint 和测试要在 Apple Silicon 的 macOS 上跑。`--watch` 会在源码改动后重新编译，并重新打开 Debug 构建。

真实的 MySQL 8.4.4 和 PostgreSQL 17.2 测试，只用本机 Docker 容器和 `fixtures/` 数据：

```bash
./scripts/dev-dbs.sh up
./scripts/test-dbs.sh
./scripts/dev-dbs.sh down
```

细节见 [scripts/README.md](scripts/README.md)。产品规则看 [blueprint.md](blueprint.md)。领域术语看 [GLOSSARY.md](GLOSSARY.md)。

## 许可

仓库目前没有 `LICENSE` 文件。Rust workspace 标的是 `LicenseRef-Proprietary`。第三方依赖许可见 [docs/ops/third-party-licenses.md](docs/ops/third-party-licenses.md)。
