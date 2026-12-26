---
status: accepted
---

# S1：主应用图标采用 `icon/TableRay.icon` 双外观方案（Xcode 26.6 实测）

## Context

`DESIGN.md §2.2` 规定首选 `icon/TableRay.icon/`（Icon Composer 双外观应用图标），仅当构建工具链不支持时才回退 `icon/Classic.xcassets/` + 运行时 Dock 切换。M0 尖刺 `S1` 需在 Apple Silicon macOS 本机真实 Xcode 工具链下验证编译与打包结果。

## Decision

1. **采纳 `icon/TableRay.icon/` 作为主应用图标（`ASSETCATALOG_COMPILER_APPICON_NAME = TableRay`）**：
   - 在薄壳工程 `apps/macos/TableRay.xcodeproj` 中，仅挂载 `icon/TableRay.icon/` 与 `icon/TableRayUI.xcassets/` 于 `TableRay` 主 target（`Bundle.main`），严禁同时混入 `icon/Classic.xcassets/`（由 `scripts/check-boundaries.sh` CI 阻断校验）。
   - `TableRay.app` 禁止运行时覆写 `NSApp.applicationIconImage`（由 `.swiftlint.yml` 的 `no_direct_dock_icon_override` 规则阻断），浅色/深色/自动外观完全由 macOS 系统托管。
2. **资源 Bundle 严格二分（落实 ADR-0004）**：
   - `TableRayArtwork` 与三套 18 pt 菜单栏模板（`TableRayMenuTemplate` / `TableRayBusyTemplate` / `TableRayAttentionTemplate`）统一经 `DesignSystem/AppAssets.swift` 从 `Bundle.main` 读取并附 SF Symbol 安全回退；
   - `Localizable.xcstrings` 归属 `TableRayApp` SwiftPM 包，经 `DesignSystem/AppStrings.swift` 从 `Bundle.module` 读取。

## Measured Evidence

- 实测环境：Apple Silicon `arm64`，`macOS 26.2`，`Xcode 26.6 (Build 17F113)`，`Swift 6.3.3`。
- 构建命令：`xcodebuild -project apps/macos/TableRay.xcodeproj -scheme TableRay -configuration Release -arch arm64 CODE_SIGNING_ALLOWED=NO build` → **`** BUILD SUCCEEDED **`**（0 错误）。
- 产物验证（`TableRay.app/Contents/Resources/`）：成功产出 `Assets.car`（`7,156,872 B`）与 `TableRay.icns`（`84,371 B`），`Info.plist` 中 `CFBundleIconName = "TableRay"`、`CFBundleIconFile = "TableRay"`；三渠道 `.xcconfig`（`Debug` / `Beta` / `Release`）隔离校验单测通过。

## Consequences

- 无需引入 `App/TableRayDockAppearance.swift` 运行时 Dock 覆写逻辑；
- 若未来需在低于 Xcode 26 的旧工具链构建，须显式切换为 `icon/Classic.xcassets/` 并记录新 ADR。
