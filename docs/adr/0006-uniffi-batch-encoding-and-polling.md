---
status: accepted
---

# S2：UniFFI 结构化批次传输与拉取式长轮询跨语言实测（Apple Silicon）

## Context

[ADR-0003](0003-uniffi-pull-event-stream-and-opaque-batch-payload.md) 约定先以结构化 UniFFI `FfiTypedBatch`（`512 行 / 1 MiB` 封顶）配合拉取式长轮询 `async next_events(run_id, last_seq)` 实测 `10 万行 × 20 列`，若首批跨 FFI 解码至 Swift 可用 `P95 > 40 ms` 再切换紧凑二进制帧。

## Decision

1. **保留结构化 UniFFI `FfiTypedBatch` + `EngineClient` 隔离层，无需切换手写二进制帧**：
   - 实测 Apple Silicon Release 构建下首批（`512 行 × 20 列`）跨 FFI 解码至纯 Swift `Sendable` 模型仅 **`P50 = 5.79 ms`、`P95 = 6.03 ms`、`Max = 7.57 ms`**，远低于 `40 ms` 预算（为 UI 首帧布局留足约 `144 ms` 空间）。
2. **维持 `Services/EngineClient*` 唯一导入 `TableRayBridge` 边界**：
   - `TableRayBridge` 以 `.swiftLanguageMode(.v5)` 编译并链接 `SystemConfiguration.framework`（供 Rust 静态库内 `whoami` 解析主机名），`TableRayApp` 保持 Swift 6 严格并发模式，通过 `@preconcurrency import TableRayBridge` 隔离在 `Services/EngineClient*.swift`。

## Measured Evidence

- 实测环境：Apple Silicon `arm64`，`macOS 26.2`，`rustc 1.101.0`，`Swift 6.3.3`，Release 构建。
- Rust 侧组批基准（`tableray-acceptance --suite s2-rust`，20 轮，`100,000 × 20`）：
  - 首批（`512 × 20`）：`P50 = 0.18 ms`、`P95 = 0.20 ms`、`Max = 0.26 ms`；
  - 全量 10 万行流：`P50 = 50.98 ms`、`P95 = 51.64 ms`。
- Swift 侧跨 FFI 完整解码基准（`swift test --package-path apps/macos/Packages/TableRayApp -c release`，20 轮，`100,000 × 20`）：
  - 首批（`512 × 20`）：**`P50 = 5.79 ms`、`P95 = 6.03 ms`、`Max = 7.57 ms`**（远低于 `40 ms` 门禁）；
  - 全量 10 万行（196 批/轮）：`P50 = 1141.69 ms`，20 轮连续运行零崩溃、句柄正常关闭。

## Consequences

- M1/M2/M3 沿用 UniFFI 结构化记录与拉取式长轮询即可满足高性能要求；若后续出现超宽表（如 `> 500` 列）反序列化热点，仍可在 `EngineClient` 内部无缝替换载荷格式而不改动业务 ViewModel。
