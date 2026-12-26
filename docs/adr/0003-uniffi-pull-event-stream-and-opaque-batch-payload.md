---
status: accepted
---

# UniFFI 采用拉取式长轮询事件流与可演进结果批次载荷

Rust 核心引擎与 Swift 壳层之间不采用 Rust 持有 Swift 回调接口主动 Push 事件的模式，而是采用 **Swift 单 `Task` 拉取式长轮询 `async fn next_events(run_id, last_seq)`**（引擎在 Tokio 内等待事件到达并合并进度后批量返回）。同时，Swift `EngineClient` 对外固定强类型结果批次接口，底层 UniFFI `read_batch` 载荷封装为可按 `S2` 性能实测无缝切换的内部表示（默认先测结构化 UniFFI 记录，若宽表反序列化超 `40 ms` 预算则切为紧凑二进制 `Data` 帧 + Swift 解码，业务 ViewModel 零改动）。

## Considered Options

- **UniFFI Callback Interface 主动 Push**：事件延迟略低，但容易在跨语言边界引入 `Arc` 循环引用、跨 `@MainActor` 线程抖动以及 UI 渲染慢时的无界推送堆积。
- **拉取式长轮询 + 内部可换载荷（采纳）**：天然与 Swift `Task.cancel` 联动、零回调循环引用、背压与进度合并完全受控，且为 `S2` 宽表性能预留零返工优化通道。

## Consequences

- `tableray-ffi` 暴露的异步事件流接口必须支持幂等游标重取终态事件，并在通道空闲关闭时干净返回结束信号，避免 Swift 拉取循环空转。
- 业务 Swift ViewModel 严禁直接依赖 UniFFI 生成的原始批次类型，必须统一经由 `Services/EngineClient` 适配层消费。
