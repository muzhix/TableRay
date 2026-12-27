# TableRay 第三方依赖开源许可证清单（Third-Party Licenses）

> 依据 `dev-landing.md §14` 与 `engine/deny.toml` 维护；独立商业分发红线：**严禁引入任何 GPL / AGPL / LGPL / SSPL 传染性许可组件**。

| 元信息 | 内容 |
|---|---|
| **核对日期** | `2026-12-26`（M0 基线） |
| **审计工具** | `cargo-deny 0.22.3`（`./scripts/check.sh` 每次提交强制门禁） |
| **当前审计结论** | `licenses ok` · `bans ok`（零 `openssl-sys` / 零 `native-tls`） · 零 GPL/AGPL |

## 1. 核心引擎直接依赖（Rust Workspace）

| Crate | 锁定版本 | 许可证 | 用途与合规说明 |
|---|---|---|---|
| `tokio` | `1.55.0`（锁定 `^1.43`） | `MIT` | 异步多线程运行时与有界通道 |
| `serde` / `serde_json` | `1.0.x` | `MIT OR Apache-2.0` | 领域结构序列化 |
| `thiserror` | `2.0.x` | `MIT OR Apache-2.0` | 结构化 `EngineError` 定义 |
| `tracing` | `0.1.x` | `MIT` | 白名单脱敏结构化日志 |
| `ulid` | `1.2.x` | `MIT` | 带前缀可排序主键生成 |
| `zeroize` | `1.9.x` | `Apache-2.0 OR MIT` | `EphemeralCredential` 握手凭据内存擦除 |
| `rustls` / `tokio-rustls` | `0.23.x` / `0.26.x` | `Apache-2.0 OR ISC OR MIT` | 纯 Rust 四档 TLS 校验（`ring` 后端） |
| `ring` | `0.17.x` | `Apache-2.0 AND ISC` | `rustls` 加密原语后端（避免 `aws-lc-sys` C++ 构建依赖） |
| `webpki-roots` | `0.26.x` | `CDLA-Permissive-2.0` | Mozilla 根证书信任库 |
| `mysql_async` | `0.36.x` | `MIT OR Apache-2.0` | MySQL 8.4 异步驱动（`rustls-tls` + `ring`） |
| `tokio-postgres` | `0.7.19` | `MIT OR Apache-2.0` | PostgreSQL 17 异步驱动（Extended Query） |
| `tokio-postgres-rustls` | `0.13.0` | `MIT` | `tokio-postgres` 的 `rustls 0.23` 适配层 |
| `futures-util` | `0.3.x` | `MIT OR Apache-2.0` | 异步流消费工具 |
| `uniffi` | `0.28.3` | **`MPL-2.0`** | Swift 绑定自动生成与 FFI 脚手架。**专项评估**：`MPL-2.0` 为文件级弱著佐权许可，静态链接进独立商业应用合规，只要不修改 `uniffi` 自身源码文件即可免除宿主闭源业务源码公开义务；TableRay 严禁修改 `uniffi` 源码，仅以未修改 crates.io 发行版接入。 |
| `tempfile`（仅测试/验收） | `3.27.x` | `MIT OR Apache-2.0` | 临时隔离 `data_dir` 目录 |

## 2. 桌面壳层依赖（macOS / SwiftPM）

- M0–M2 阶段桌面壳层保持零第三方 SwiftPM 外部依赖（仅本地 `TableRayBridge` 与 `TableRayApp` 包及系统 SwiftUI / AppKit / Security 框架）；
- M2 尖刺 `S6`（[ADR-0010](../adr/0010-textkit2-sql-editor-and-treesitter-highlighting.md)）实测采用自研零依赖双引擎 UTF-16 后台词法高亮器（`DualDialectSqlTokenizer`），避免引入上游许可不明的第三方 SQL Tree-sitter 语法包，保持离线确定性构建与零 GPL/AGPL 风险。

## 3. 安全通告追踪项（`engine/deny.toml`）

| Advisory ID | 受影响传递依赖 | 状态与退出条件 |
|---|---|---|
| `RUSTSEC-2026-0385` | `ctutils 0.4.2`（经 `tokio-postgres 0.7.19 → postgres-protocol 0.6.13 → digest 0.11`） | 已在 `engine/deny.toml` 显式登记带原因豁免；初建时受 `rustc 1.85.0` MSRV 约束（`ctutils >= 0.4.4` 要求 `rustc 1.87+`），现工具链已升至 `rustc 1.101.0`，待后续更新 `Cargo.lock` 升级 `ctutils` 时同步移除豁免（详见 [ADR-0008](../adr/0008-postgres-17-driver-and-extended-query.md)）。 |
