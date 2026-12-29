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
  本仓库尚未提供产品演示录像。
</p>

TableRay 是一款原生 macOS 数据库客户端，适合同时维护多套环境的场景：开发、预发与生产可以并排打开。连接配置为每一次浏览、草稿、比较和写入提供环境身份。无界面 Rust 引擎持有会话、类型化值、变更计划和回执。macOS 壳层保持键盘优先，并把工作区绑定在该身份上。

应用可离线启动，不依赖云端账号或本地守护进程。凭据保存在 macOS Keychain。图形修改先留在本地草稿中，直到你执行带目标环境名的显式提交。`⌘S` 只保存本地文件或草稿。

本仓库处于 1.0 之前。当前工程阶段是 M4。尚未发布安装包。工作区大部分标签目前以简体中文呈现；品牌文案包含英文与简体中文。

## 它做什么

- 管理连接配置、环境标签与安全护栏档位，并支持 TLS 策略与 SSH 隧道设置。
- 浏览 MySQL 8.4 与 PostgreSQL 17 对象。PostgreSQL 路径包含模式命名空间。
- 在独立查询会话中运行 SQL，支持取消、多结果集，以及 PostgreSQL 事务中止态处理。
- 在本地暂存表格编辑，再经审查、冲突核对后于短事务中提交。
- 设计单表结构、索引与表属性，并在对应风险核对后原位执行。
- 导出 CSV 或 JSON，并以全文件预检、遇错即停的分批方式导入 CSV。
- 追踪后台任务；写入结果未知时持久化待核实项。未知提交不会自动重放。

1.0 基线是 Apple Silicon 上的 macOS 15+，以及 MySQL 8.4 与 PostgreSQL 17。跨环境结构比较与迁移脚本导出计划在 M5。签名 `.dmg` 分发计划在 M6。Intel 构建、Windows 或 Linux 桌面客户端、SQLite、Redis 与跨方言比较不在 1.0 范围内。

## 安装

目前还没有 GitHub Release，也还没有 `TableRay-<版本>-macOS.dmg` 安装包。请从本仓库构建 `TableRay.app`。

需要：

- Apple Silicon（`arm64`）上的 macOS 15 或更高版本
- Xcode 16.2 或更高版本（双外观 `.icon` 优先使用 Xcode 26+）
- `rust-toolchain.toml` 锁定的 Rust 1.101.0
- `./scripts/check.sh` 所需的 `cargo-deny` 0.22.3

```bash
git clone https://github.com/muzhix/TableRay.git
cd TableRay
./scripts/doctor.sh
./scripts/build-macos.sh --release
open apps/macos/build/DerivedData/Build/Products/Release/TableRay.app
```

`build-macos.sh` 需要 macOS 与 Xcode。本地签名时，把 `apps/macos/TableRayShell/Config/LocalSigning.xcconfig.example` 复制为 `apps/macos/TableRayShell/Config/LocalSigning.xcconfig` 并填入 Team ID，或传入 `--team <TEAM_ID>`。没有签名身份时使用 `--unsigned`。

Debug、Beta、无签名构建及其余脚本入口见 [scripts/README.md](scripts/README.md)。

## 快速开始

```bash
./scripts/dev-macos.sh
```

该命令会构建并打开 Debug 版 `TableRay.app`。然后：

1. 首次启动时点击 **新建连接配置**。凭据保存在本机 Keychain。
2. 从连接中心打开该连接的工作窗口。
3. 从对象侧栏或 `⌘K` 打开一张表。按 `Space` 查看当前行。
4. 按 `⌘T` 新建 SQL 标签，再用 `⌘Return` 运行当前语句或选区。
5. 在网格中编辑带主键的表。变更留在本地草稿中，直到你点击 **提交修改**；若安全护栏要求二次核对，则点击 **审查并提交**。

`⌘S` 保存本地 SQL 文件或草稿，不会写入数据库。

## 功能

| 区域 | 可以做什么 |
| --- | --- |
| 连接 | 保存连接配置、环境标签、安全护栏、TLS 策略与 SSH 隧道设置 |
| 浏览 | 延迟加载对象树、稳定键分页、筛选、排序，以及按需拉取完整值 |
| SQL | 独立查询会话、运行语句或选区、取消，以及多结果集 |
| 编辑 | 本地草稿、撤销、SQL 预览、短事务提交与三值冲突审查 |
| 结构 | 单表结构、索引、表属性、新建表，以及带风险门控的原位执行 |
| 交换 | CSV / JSON 流式导出、CSV 预检导入，以及统一任务中心 |
| 安全 | 未知提交待核实项、对象级或库级写入门控，以及零泄露菜单栏 |

当前仓库尚未包含跨环境结构比较。1.0 的比较流程只导出迁移脚本与预检清单，不会向另一环境直接执行变更。

## 安全

- 每一次展示、草稿、比较与写入计划都绑定完整目标身份；PostgreSQL 在适用时包含 schema。
- 写入与冲突复核只使用原始类型化值，绝不由格式化后的单元格文本反推 SQL。
- 图形修改先留在本地，直到执行带目标环境名的显式提交。`Protected` 档位需要二次确认。
- 预览与审查不持有数据库写锁。真正提交时在短事务内回读已加载列。
- 写入失去回执时，TableRay 会保存待核实项，并且不会自行重试该次提交。
- 截断或不完整的结果会保持明确标注。菜单栏不展示主机、库名、SQL 或凭据。

## 开发

```bash
./scripts/check.sh
./scripts/dev-macos.sh --watch
```

`check.sh` 是本地与 CI 的门禁。在 Linux 上它运行 Rust 引擎检查。Swift 格式、lint 与测试在 Apple Silicon macOS 上运行。`--watch` 会在源码变更后重建并重新打开 Debug 构建。

真实 MySQL 8.4.4 与 PostgreSQL 17.2 测试只使用本机 Docker 容器和 `fixtures/` 数据：

```bash
./scripts/dev-dbs.sh up
./scripts/test-dbs.sh
./scripts/dev-dbs.sh down
```

细节见 [scripts/README.md](scripts/README.md)。产品规则以 [blueprint.md](blueprint.md) 为准。领域术语以 [GLOSSARY.md](GLOSSARY.md) 为准。

## 许可

本仓库目前没有发布 `LICENSE` 文件。Rust workspace 标记为 `LicenseRef-Proprietary`。第三方依赖许可见 [docs/ops/third-party-licenses.md](docs/ops/third-party-licenses.md)。
