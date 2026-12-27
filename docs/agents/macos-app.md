# macOS 桌面壳层开发指南

修改 `apps/macos/`、SwiftUI/AppKit 视图、`icon/` 引用、菜单栏或 SwiftLint 规则时遵守本指南。

## 工程结构与资源归属（[ADR-0004](../adr/0004-thin-xcodeproj-with-local-swiftpm-app-package.md)）

- **薄壳 + SwiftPM 业务包**：业务代码、状态模型与非 UI 单元测试全部写入 `apps/macos/Packages/TableRayApp/`（用 `swift test` 秒级运行）；`apps/macos/TableRay.xcodeproj` 仅维护应用入口、签名/Entitlements、三渠道 `.xcconfig`（`Debug` / `Beta` / `Release` 隔离 Bundle ID、Keychain Service 与数据目录）及 `icon/` 引用。
- **生成绑定只读**：`apps/macos/Packages/TableRayBridge/Sources/TableRayBridge/Generated/` 为自动生成产物，严禁手改；业务 ViewModel 一律通过 `Services/EngineClient` 消费引擎数据，不直接依赖原始生成批次类型。
- **资源 Bundle 二分**：
  - `icon/TableRay.icon`（或 `S1` 选定的 `icon/Classic.xcassets`）与 `icon/TableRayUI.xcassets` 仅挂载于主 target，统一经 `DesignSystem/AppAssets.swift` 从 `Bundle.main` 读取并附 SF Symbol 回退；
  - `Localizable.xcstrings` 文案与测试夹具归属 `TableRayApp` 包（`Bundle.module`）；
  - 严禁引用 `.gitignore` 中的 `TableRay-Light-Dark/`，严禁混用两套主应用图标。

## 交互、设计守卫与状态红线

1. **统一命令总线**：菜单、工具栏、快捷键与 `⌘K` 全部经单一 `CommandRegistry` 解析启用条件、禁用原因与动作；`⌘S` 仅绑定本地文件/草稿保存，写入须使用带环境名的显式提交动作。
2. **语义色与三元表达**：严格使用 macOS 系统语义色（SwiftLint 阻断业务视图硬编码 RGB/Hex）；环境标签、`SafetyProfile`、TLS 警示、增删改冲突均采用「符号 + 明确文字 + 语义色」三元呈现；品牌黑白标志仅用于视觉识别。
3. **高性能控件与主线程纪律**：大表网格用 `NSTableView`、对象树用 `NSOutlineView`、SQL 编辑器用 TextKit 2 `NSTextView`；主线程严禁阻塞 I/O 或全量解码超长值；刷新保留旧数据时显式标注「上次结果」。
4. **键盘、IME 与关闭保护**：
   - `⌘K` 后台刷新不改变当前键盘选中；输入法组合/选词态回车不触发打开或执行，单元格编辑态空格仍输入空格；`Esc` 逐层退出且关闭检查器后焦点回原单元格；
   - 同窗同一 `ObjectIdentity` 唯一对应一个表文档标签；
   - 关闭含活动事务/`InTransactionAborted`、未提交 `EditDraft`/`SchemaDraft` 或脏 SQL 标签以及退出应用时，强制弹出显式保护确认，绝不静默提交或静默丢弃。
5. **最小化菜单栏零泄露**：由应用级唯一 `StatusBarController` 管理单个 `NSStatusItem`（仅追踪工作窗口）；使用 18 pt 模板图（`isTemplate = true`，优先级 `Attention > Busy > Idle`）；菜单文本、Tooltip 与辅助说明严禁出现主机地址、库名、表名、SQL、结果行或凭据；恢复窗口不触发自动重连或重跑。
6. **系统安全桥接**：Keychain 读写由 `Services/KeychainStore` 独占完成，导入导出路径由 `NSOpenPanel` / `NSSavePanel` 授权后传入引擎；运行时 Dock 图标切换仅在 `Classic.xcassets` 方案下的唯一持久根视图启用。
