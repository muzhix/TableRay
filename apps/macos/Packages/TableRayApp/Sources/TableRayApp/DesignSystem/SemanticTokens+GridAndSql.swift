import AppKit
import SwiftUI

/// Dual-track typography, AppKit grid/draft cell colors, unified SQL syntax palette,
/// and dynamic appearance helpers extending `SemanticTokens` (`DESIGN.md §3.1–§3.2`).
public extension SemanticTokens {
    // MARK: - Dual-Track Typography (DESIGN.md §3.2)

    static let monoFont: Font = .system(.body, design: .monospaced)
    static let contextCapsuleMonoFont: Font = .system(size: 11.5, weight: .medium, design: .monospaced)
    static let sidebarSegmentFont: Font = .system(size: 12, weight: .medium)
    static let footerLabelFont: Font = .system(size: 11.5, weight: .regular)
    static let footerMetricFont: Font = .system(size: 11.5, weight: .regular).monospacedDigit()

    static func tabTitleFont(isActive: Bool) -> Font {
        .system(size: 12, weight: isActive ? .medium : .regular)
    }

    @MainActor static func gridCellNSFont(size: CGFloat = 12) -> NSFont {
        NSFont.monospacedSystemFont(ofSize: size, weight: .regular)
    }

    @MainActor static func gridSentinelNSFont(size: CGFloat = 11.5) -> NSFont {
        NSFont.monospacedSystemFont(ofSize: size, weight: .regular)
    }

    @MainActor static let gridHeaderNSFont: NSFont = .systemFont(ofSize: 12, weight: .semibold)
    @MainActor static let gridRowNumberNSFont: NSFont = .monospacedSystemFont(ofSize: 11, weight: .regular)
    @MainActor static let gridRowNumberSelectedNSFont: NSFont = .monospacedSystemFont(
        ofSize: 11,
        weight: .medium
    )
    @MainActor static let sidebarIdentifierNSFont: NSFont = .monospacedSystemFont(ofSize: 12, weight: .regular)
    @MainActor static let sidebarSectionNSFont: NSFont = .systemFont(ofSize: 11.5, weight: .semibold)

    @MainActor static let monoCellNSFont: NSFont = gridCellNSFont()
    @MainActor static let italicNullNSFont: NSFont = gridSentinelNSFont()

    @MainActor static func sqlEditorNSFont(size: CGFloat = 13) -> NSFont {
        NSFont.monospacedSystemFont(ofSize: size, weight: .regular)
    }

    @MainActor static func sqlGutterNSFont(size: CGFloat = 11, isCurrentLine: Bool = false) -> NSFont {
        NSFont.monospacedSystemFont(ofSize: size, weight: isCurrentLine ? .medium : .regular)
    }

    // MARK: - AppKit Grid & Draft Cell Tokens (DESIGN.md §3.1.3)

    @MainActor static let gridLineNSColor = dynamicNSColor(
        light: NSColor(white: 0.0, alpha: 0.07),
        dark: NSColor(white: 1.0, alpha: 0.10),
        highContrastLight: NSColor(white: 0.0, alpha: 0.22),
        highContrastDark: NSColor(white: 1.0, alpha: 0.24)
    )

    @MainActor static let gridInsertDividerNSColor = dynamicTintNSColor(
        .systemGreen,
        light: 0.42,
        dark: 0.58,
        highContrastLight: 0.72,
        highContrastDark: 0.80
    )

    @MainActor static let gridDraftAddedNSColor = dynamicTintNSColor(
        .systemGreen,
        light: 0.08,
        dark: 0.14,
        highContrastLight: 0.18,
        highContrastDark: 0.22
    )

    @MainActor static let gridDraftAddedEditedNSColor = dynamicTintNSColor(
        .systemGreen,
        light: 0.16,
        dark: 0.22,
        highContrastLight: 0.26,
        highContrastDark: 0.30
    )

    @MainActor static let gridDraftModifiedNSColor = dynamicTintNSColor(
        .systemBlue,
        light: 0.14,
        dark: 0.20,
        highContrastLight: 0.24,
        highContrastDark: 0.28
    )

    @MainActor static let gridDraftModifiedAccentNSColor = dynamicTintNSColor(
        .systemBlue,
        light: 0.72,
        dark: 0.88,
        highContrastLight: 0.90,
        highContrastDark: 0.96
    )

    @MainActor static let gridDraftDeletedNSColor = dynamicTintNSColor(
        .systemRed,
        light: 0.14,
        dark: 0.20,
        highContrastLight: 0.24,
        highContrastDark: 0.28
    )

    @MainActor static let gridDraftMissingNSColor = dynamicTintNSColor(
        .systemOrange,
        light: 0.18,
        dark: 0.24,
        highContrastLight: 0.28,
        highContrastDark: 0.32
    )

    @MainActor static let gridDraftConflictNSColor = dynamicTintNSColor(
        .systemOrange,
        light: 0.22,
        dark: 0.28,
        highContrastLight: 0.32,
        highContrastDark: 0.36
    )

    @MainActor static let gridDraftConflictAccentNSColor = dynamicTintNSColor(
        .systemOrange,
        light: 0.85,
        dark: 0.92,
        highContrastLight: 0.95,
        highContrastDark: 1.0
    )

    @MainActor static let sqlGutterBackgroundNSColor = dynamicNSColor(
        light: NSColor(white: 0.0, alpha: 0.03),
        dark: NSColor(white: 1.0, alpha: 0.035),
        highContrastLight: NSColor(white: 0.0, alpha: 0.06),
        highContrastDark: NSColor(white: 1.0, alpha: 0.07)
    )

    @MainActor static let gridSelectedRowActiveNSColor = dynamicTintNSColor(
        .controlAccentColor,
        light: 0.10,
        dark: 0.16,
        highContrastLight: 0.18,
        highContrastDark: 0.24
    )

    @MainActor static let gridSelectedRowInactiveNSColor: NSColor =
        .unemphasizedSelectedContentBackgroundColor.withAlphaComponent(0.55)

    @MainActor static let gridSelectedCellActiveNSColor = dynamicTintNSColor(
        .controlAccentColor,
        light: 0.16,
        dark: 0.24,
        highContrastLight: 0.24,
        highContrastDark: 0.32
    )

    @MainActor static let gridSelectedCellInactiveNSColor: NSColor =
        .unemphasizedSelectedContentBackgroundColor.withAlphaComponent(0.35)

    @MainActor static let gridSelectedCellBorderNSColor: NSColor = .controlAccentColor
    @MainActor static let gridSelectedCellInactiveBorderNSColor: NSColor =
        .controlAccentColor.withAlphaComponent(0.40)

    // MARK: - Single-Source SQL Syntax Palette (DESIGN.md §3.1.3)

    static var sqlPlainNSColor: NSColor { .labelColor }
    static var sqlKeywordNSColor: NSColor { .systemBlue }
    static var sqlStringNSColor: NSColor { .systemRed }
    static var sqlDollarStringNSColor: NSColor { .systemOrange }
    static var sqlIdentifierNSColor: NSColor { .systemTeal }
    static var sqlCommentNSColor: NSColor { .secondaryLabelColor }
    static var sqlNumberNSColor: NSColor { .systemPurple }
    static var sqlErrorNSColor: NSColor { .systemRed }
    static var sqlErrorBackgroundNSColor: NSColor {
        dynamicTintNSColor(
            .systemRed,
            light: 0.14,
            dark: 0.24,
            highContrastLight: 0.24,
            highContrastDark: 0.32
        )
    }

    static func sqlSyntaxNSColor(for kind: SqlHighlightKind) -> NSColor {
        switch kind {
        case .keyword: sqlKeywordNSColor
        case .string: sqlStringNSColor
        case .dollarString: sqlDollarStringNSColor
        case .identifier: sqlIdentifierNSColor
        case .comment: sqlCommentNSColor
        case .number: sqlNumberNSColor
        case .unterminated: sqlErrorNSColor
        }
    }

    // MARK: - Dynamic Appearance Helpers

    static func semanticTintColor(
        _ base: NSColor,
        light: CGFloat,
        dark: CGFloat,
        highContrastLight: CGFloat,
        highContrastDark: CGFloat
    ) -> Color {
        Color(
            nsColor: dynamicTintNSColor(
                base,
                light: light,
                dark: dark,
                highContrastLight: highContrastLight,
                highContrastDark: highContrastDark
            )
        )
    }

    /// Four-tier value matrix for dynamic Light / Dark / High-Contrast resolution.
    internal struct AppearanceTierValues<Value: Sendable>: Sendable {
        let light: Value
        let dark: Value
        let highContrastLight: Value
        let highContrastDark: Value
    }

    internal static func dynamicTintNSColor(
        _ base: NSColor,
        light: CGFloat,
        dark: CGFloat,
        highContrastLight: CGFloat,
        highContrastDark: CGFloat
    ) -> NSColor {
        let values = AppearanceTierValues(
            light: light,
            dark: dark,
            highContrastLight: highContrastLight,
            highContrastDark: highContrastDark
        )
        return NSColor(name: nil) { appearance in
            let alpha = resolvedAppearanceValue(for: appearance, values: values)
            return base.withAlphaComponent(alpha)
        }
    }

    internal static func dynamicNSColor(
        light: NSColor,
        dark: NSColor,
        highContrastLight: NSColor,
        highContrastDark: NSColor
    ) -> NSColor {
        NSColor(name: nil) { appearance in
            resolvedAppearanceValue(
                for: appearance,
                values: AppearanceTierValues(
                    light: light,
                    dark: dark,
                    highContrastLight: highContrastLight,
                    highContrastDark: highContrastDark
                )
            )
        }
    }

    /// Resolves a four-tier appearance value (Light / Dark / High-Contrast Light / High-Contrast Dark),
    /// honoring both `NSAppearance.bestMatch` and `NSWorkspace.shared.accessibilityDisplayShouldIncreaseContrast`.
    internal static func resolvedAppearanceValue<Value>(
        for appearance: NSAppearance,
        values: AppearanceTierValues<Value>,
        increaseContrastOverride: Bool? = nil
    ) -> Value {
        let match = appearance.bestMatch(from: [
            .accessibilityHighContrastDarkAqua,
            .accessibilityHighContrastAqua,
            .darkAqua,
            .aqua,
        ])
        let isDark = match == .darkAqua || match == .accessibilityHighContrastDarkAqua
        let isHighContrast = increaseContrastOverride
            ?? (match == .accessibilityHighContrastDarkAqua
                || match == .accessibilityHighContrastAqua
                || NSWorkspace.shared.accessibilityDisplayShouldIncreaseContrast)
        switch (isDark, isHighContrast) {
        case (true, true): return values.highContrastDark
        case (false, true): return values.highContrastLight
        case (true, false): return values.dark
        case (false, false): return values.light
        }
    }
}
