---
status: accepted
---

# macOS 端采用薄 `.xcodeproj` 壳层与本地 SwiftPM 业务包

`apps/macos/TableRay.xcodeproj` 仅作为极薄的应用打包壳层（承载应用入口、签名与 Entitlements 配置及 `icon/` 资产引用），将 99% 的 Swift 业务源码与单元测试放入本地 Swift Package（`apps/macos/Packages/TableRayApp/`），连同 UniFFI 绑定包 `TableRayBridge` 由主工程链接。

## Considered Options

- **全部 Swift 源码直接挂入 `.xcodeproj`**：传统 macOS 做法，但在单人 + AI 协作高频增删文件时极易引发 `project.pbxproj` UUID 冲突与漏加 target，且单元测试被迫依赖较重的 `xcodebuild`。
- **引入 `XcodeGen` 生成 `.xcodeproj`**：虽减少 `.pbxproj` 冲突，但增加外部工具链依赖，且单元测试仍需经由 `xcodebuild` 运行。
- **薄 `.xcodeproj` + 本地 SwiftPM 业务包（采纳）**：无需引入额外生成工具，日常增删 Swift 文件零 `.pbxproj` 改动，且非 UI 单元测试可直接经 `swift test` 在命令行与 CI 中秒级运行。

## Consequences

- 资源归属强制二分：`icon/TableRay.icon`（或 `Classic.xcassets`）与 `icon/TableRayUI.xcassets` 仅挂载于 `TableRay.xcodeproj` 主 target，统一经 `DesignSystem/AppAssets.swift` 通过 `Bundle.main` 读取并附 SF Symbol 回退；中英文 `Localizable.xcstrings` 文案及测试夹具归属 `TableRayApp` SwiftPM 包（`Bundle.module`）。
- 仅在涉及 App 入口、权限配置、签名或 `icon/` 主图标方案切换时才需修改 `TableRay.xcodeproj`。
