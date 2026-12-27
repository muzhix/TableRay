---
status: accepted
---

# ADR-0010: TextKit 2 SQL 编辑器与双引擎可视区后台词法高亮（S6 尖刺结论）

## Context

`dev-landing.md §13.2` 与 `plan-m2.md §3.1` 要求在进入 M2 正式 SQL 编辑器开发前完成 `S6` 尖刺，验证 Apple Silicon macOS 15+ 下：
1. TextKit 2 `NSTextView(usingTextLayoutManager: true)` 在 `10,000` 行 SQL 文档中的编辑与滚动流畅度；
2. 中文输入法（IME）组合态（`hasMarkedText()` / `markedRange()`）不因高亮重绘跳动、不误触发 `⌘Return` 执行；
3. 高亮着色绝不污染 `UndoManager` 撤销栈；
4. 畸形/未闭合 SQL（如未闭合 `$$`、未闭合嵌套 `/* /*`）平滑降级且不卡死；
5. 引入任何第三方语法包须零 GPL/AGPL 许可风险且不破坏离线构建与 `macos-app` CI 确定性。

## Decision

1. **编辑器宿主**：采用纯 AppKit TextKit 2 `SqlTextKit2TextView`（`NSTextView(usingTextLayoutManager: true)`），关闭智能引号、智能破折号与自动拼写替换；在 `keyDown` 顶部检查 `hasMarkedText()`，中文 IME 选词组合态期间严禁拦截 `⌘Return` / `Esc`。
2. **零撤销栈污染渲染通道**：所有语法高亮颜色一律通过 TextKit 2 `NSTextLayoutManager.setRenderingAttributes(_:for:)` 施加临时渲染属性，绝不改写 `NSTextStorage` 属性或触发 `UndoManager`；当 `hasMarkedText() == true` 时显式跳过与 `markedRange()` 相交的高亮片段；所有颜色严格取自 `DesignSystem/SemanticTokens.swift` 中的 macOS 系统语义色（通过 `no_raw_color_literals` SwiftLint 守卫）。
3. **后台高亮策略（`SqlTokenizing` 协议 + `DualDialectSqlTokenizer` 首发实现）**：
   - 经 `SqlTokenizing` 协议解耦分词后端与后台 `BackgroundSqlHighlighter` actor（保留 1.x 按需接入外部 Tree-sitter AST 的扩展槽）；
   - M2 首发采用零外部依赖、完全离线可构建、无 GPL/AGPL 风险的自研确定性双引擎 UTF-16 词法扫描器 `DualDialectSqlTokenizer`（原生支持 MySQL 8.4 反引号/`#`/转义与 PostgreSQL 17 `$$...$$`/`$tag$` 美元引号、`E'...'` 及任意层级嵌套 `/* /* ... */ */` 块注释，未闭合构造标为 `.unterminated` 不阻塞编辑）；
   - 大文件自动降级阶梯：超过 `5,000` 行或 `512 KiB` 自动切换为「仅扫描可视区 + 上下 8 KiB 缓冲」；超过 `4 MiB` 自动平滑降级纯等宽文本。

## Benchmark Evidence (Apple Silicon `arm64`, macOS 26.2, Swift 6.3.3, Release)

执行 `swift test --package-path apps/macos/Packages/TableRayApp -c release --filter S6SqlEditorTests`：

| 验证维度 | 门禁预算 | 实测结果 | 结论 |
|---|---:|---:|---|
| 10,001 行 SQL 连续 20 轮编辑延迟 | `P95 ≤ 16.0 ms` | **`P95 = 1.05 ms`**（Debug `0.90 ms`） | 通过 |
| 10,001 行 SQL 后台可视区增量高亮 | `P95 ≤ 40.0 ms` | **`P95 = 3.99 ms`**（Debug `4.33 ms`） | 通过 |
| TextKit 2 渲染属性与 `UndoManager` | 0 条虚假撤销记录 | 5 轮重绘后单次 `undo()` 完整回退唯一输入 | 通过 |
| 中文 IME `markedRange` + `⌘Return` 拦截 | 0 次误执行、保留组合态 | 组合态拦截 `⌘Return`，高亮后仍保留 `hasMarkedText()` | 通过 |
| PG `$$` / 嵌套注释与畸形 SQL 降级 | 零崩溃、零挂起 | 正确识别 `.dollarString` / `.comment` / `.unterminated` | 通过 |

## Consequences

- `TableRayApp` SwiftPM 包保持零第三方远程网络依赖，离线构建与 `macos-app` CI 秒级可复现，零开源许可证传染风险；
- `M2-08` 正式 SQL 编辑器直接复用 `SqlTextKit2TextView`、`SqlEditorViewRepresentable` 与 `BackgroundSqlHighlighter`；
- 未来若在 1.x 需要完整 SQL AST 驱动的高级重构/格式化，可在不改编辑器视图的前提下新增符合 `SqlTokenizing` 的 Tree-sitter 实现。
