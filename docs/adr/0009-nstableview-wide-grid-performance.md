---
status: accepted
---

# S4：AppKit `NSTableView` 200 列 × 10 万行滚动优化与选型定案

## Context

`dev-landing.md §13.2` 要求在进入 M1 前验证 AppKit `NSTableView` 在 `200 列 × 100,000 行` + `8 MiB Unloaded` 长值预览下能否达到 `60 Hz` 连续滚动 `P95 ≤ 20 ms` 且无 `> 100 ms` 停顿。

## Decision

**采纳 AppKit `NSTableView` + 一级优化策略（无需另建自绘网格引擎）**：
1. 固定行高（`usesAutomaticRowHeights = false`，舒适档 `28 pt` / 紧凑档 `23 pt`）；
2. 开启图层合成（`scrollView.wantsLayer = true`、`tableView.wantsLayer = true`）与单行裁剪（`usesSingleLineMode = true`、`maximumNumberOfLines = 1`）；
3. **强制实施横向可视列裁剪**：在 `tableView(_:viewFor:row:)` 中仅对与 `tableView.visibleRect.insetBy(dx: -240, dy: 0)` 相交的列构建/更新复用视图，离屏列返回 `nil`，避免 200 列全量单元格排版；
4. 超长值严格以 `TypedValue::Unloaded` 摘要文本（如 `已省略 (8.0 MiB · 点击加载)`）渲染，渲染路径绝不触碰完整长文本。

## Measured Evidence

- 实测环境：Apple Silicon `arm64`，`macOS 26.2`，`Swift 6.3.3` Release（`swift test --package-path apps/macos/Packages/TableRayApp -c release`），`1280 × 720` 视口、`200 列 × 100,000 行` + 3 列 `8 MiB Unloaded`，连续 180 帧纵横滚动采样：
  - **优化前（无横向可视列裁剪）**：`P50 = 19.28 ms`、`P95 = 20.61 ms`、`Max = 25.68 ms`（略超 `20 ms` 门禁）；
  - **应用一级优化后（可视列裁剪 + 图层合成 + 单行复用）**：**`P50 = 2.14 ms`、`P95 = 2.31 ms`、`Max = 2.58 ms`**（较优化前提速约 **8.9×**，远低于 `20 ms` 帧预算且零次 `> 100 ms` 停顿）。

## Consequences

- `TableRayApp/DataGrid` 正式采用 AppKit `NSTableView` 配合上述四条优化规则作为 1.0 数据网格内核，保留原生列宽拖拽、键盘导航、VoiceOver 可访问性与中文 IME 兼容性。
