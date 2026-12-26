# TableRay 项目状态（status.md）

> 每次完成开发卡、技术尖刺或文档定型后同步更新本页。

## 当前阶段

- **阶段**：`M0 准备就绪`（顶层规范全部定型，尚未初始化代码骨架）
- **最近里程碑**：完成 `blueprint.md`、`DESIGN.md`、`dev-landing.md` 双引擎定型与仓库级 Agent 协作约定初始化
- **目标首版基线**：macOS 15+ Apple Silicon · MySQL 8.4（`mysql:8.4.4`）+ PostgreSQL 17（`postgres:17.2`）

## 已定型权威资产

- [blueprint.md](../blueprint.md) — `Blueprint V1.2`（已定型）
- [DESIGN.md](../DESIGN.md) — `Design System V1.1`（已定型）
- [dev-landing.md](../dev-landing.md) — `Dev Landing V1.2`（已定型）
- [GLOSSARY.md](../GLOSSARY.md) — 领域词汇表
- [AGENTS.md](../AGENTS.md) & [docs/agents/](agents/) — Agent 协作约定与分支指南
- [icon/](../icon/) — 正式程序图标资产（已与 `.gitignore` 中的 `TableRay-Light-Dark/` 解耦）
- `docs/adr/` — 已沉淀 4 份决策记录：
  - [ADR-0001](adr/0001-row-level-loaded-column-conflict-verification.md) 整行已加载列锁定复核
  - [ADR-0002](adr/0002-verification-items-and-object-write-gating.md) 统一待核实项与分级写入门控
  - [ADR-0003](adr/0003-uniffi-pull-event-stream-and-opaque-batch-payload.md) UniFFI 拉取式长轮询与可演进批次载荷
  - [ADR-0004](adr/0004-thin-xcodeproj-with-local-swiftpm-app-package.md) 薄 `.xcodeproj` + 本地 SwiftPM 业务包与资源归属

## 已知风险与待实测项（M0 硬准入）

- `S1`：本机 Xcode 工具链对 `icon/TableRay.icon` 双外观编译与系统切换实测（未验证）
- `S2`：UniFFI 宽表批次（`10 万行 × 20 列`）跨语言传输延迟与内存开销（未验证）
- `S3a`：`mysql_async` + `rustls` 对 `mysql:8.4.4` 认证、多结果、取消与只读会话实测（未验证）
- `S3b`：`tokio-postgres` + `rustls` 对 `postgres:17.2` Extended Query、OID 解码、取消与事务中止态实测（未验证）
- `S4`：`NSTableView` 在 `200 列 × 10 万行` + `8 MiB` 长值下的 60 Hz 滚动帧率（未验证）

## 下一步行动

1. 执行 **M0 · D00 仓库骨架初始化**：
   - 运行工具链体检（生成 `scripts/lib.sh`、`scripts/doctor.sh`）并锁定 `rust-toolchain.toml`；
   - 初始化 `engine/` Rust Workspace（`domain`、`transport`、`runtime`、`mysql`、`postgres`、`ffi`、`acceptance` 最小骨架）与 `engine/deny.toml`；
   - 初始化薄 `apps/macos/TableRay.xcodeproj` + `Packages/TableRayApp` / `TableRayBridge`，接入 `icon/` 资产与三渠道 `.xcconfig`；
   - 落地 `scripts/gen-bindings.sh`、`scripts/check-boundaries.sh`、`scripts/check.sh`、`scripts/build-macos.sh`、`scripts/dev-dbs.sh` 及 `.github/workflows/ci.yml`。
2. 逐项完成 **M0 必过尖刺 `S1 / S2 / S3a / S3b / S4`** 并沉淀至 `docs/adr/`，全部通过后进入 **M1（0.0 原型）**。
