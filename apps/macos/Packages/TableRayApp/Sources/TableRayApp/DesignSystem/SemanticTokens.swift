import AppKit
import SwiftUI

/// Centralized macOS semantic color, layout, and dual-track typography tokens (DESIGN.md §3).
public enum SemanticTokens {
    public static let spacingXS: CGFloat = 4
    public static let spacingSM: CGFloat = 8
    public static let spacingMD: CGFloat = 12
    public static let spacingLG: CGFloat = 16

    public static let comfortableRowHeight: CGFloat = 28
    public static let defaultGridRowHeight: CGFloat = 26
    public static let compactRowHeight: CGFloat = 23
    public static let defaultSidebarWidth: CGFloat = 232
    public static let defaultInspectorWidth: CGFloat = 320
    public static let bottomBarHeight: CGFloat = 30

    public static let windowBackground = Color(nsColor: .windowBackgroundColor)
    public static let sidebarBackground = Color(nsColor: .tertiarySystemFill)
    public static let chromeBarBackground = Color(nsColor: .tertiarySystemFill)
    public static let subtleSurface = Color(nsColor: .quaternarySystemFill)
    public static let textBackground = Color(nsColor: .textBackgroundColor)
    public static let controlBackground = Color(nsColor: .controlBackgroundColor)
    public static let separator = Color(nsColor: .separatorColor)
    public static let primaryText = Color(nsColor: .labelColor)
    public static let secondaryText = Color(nsColor: .secondaryLabelColor)
    public static let tertiaryText = Color(nsColor: .tertiaryLabelColor)
    public static let quaternaryFill = Color(nsColor: .quaternaryLabelColor)

    public static let environmentDev = Color(nsColor: .systemBlue)
    public static let environmentTest = Color(nsColor: .systemTeal)
    public static let environmentStaging = Color(nsColor: .systemOrange)
    public static let environmentProd = Color(nsColor: .systemRed)

    public static func environmentColor(for tone: EnvironmentTone) -> Color {
        switch tone {
        case .dev: environmentDev
        case .test: environmentTest
        case .staging: environmentStaging
        case .prod: environmentProd
        }
    }

    public static let warningAccent = Color(nsColor: .systemOrange)
    public static let dangerAccent = Color(nsColor: .systemRed)
    public static let successAccent = Color(nsColor: .systemGreen)

    // MARK: - Dual-Track Typography (DESIGN.md §3.2)

    public static let monoFont: Font = .system(.body, design: .monospaced)
    public static let contextCapsuleMonoFont: Font = .system(size: 11.5, weight: .medium, design: .monospaced)
    public static let sidebarSegmentFont: Font = .system(size: 12, weight: .medium)
    public static let footerLabelFont: Font = .system(size: 11.5, weight: .regular)
    public static let footerMetricFont: Font = .system(size: 11.5, weight: .regular).monospacedDigit()

    public static func tabTitleFont(isActive: Bool) -> Font {
        .system(size: 12, weight: isActive ? .medium : .regular)
    }

    @MainActor public static func gridCellNSFont(size: CGFloat = 12) -> NSFont {
        NSFont.monospacedSystemFont(ofSize: size, weight: .regular)
    }

    @MainActor public static func gridSentinelNSFont(size: CGFloat = 11.5) -> NSFont {
        NSFont.monospacedSystemFont(ofSize: size, weight: .regular)
    }

    @MainActor public static let gridHeaderNSFont: NSFont = .systemFont(ofSize: 12, weight: .semibold)
    @MainActor public static let gridRowNumberNSFont: NSFont = .monospacedSystemFont(ofSize: 11, weight: .regular)
    @MainActor public static let gridRowNumberSelectedNSFont: NSFont = .monospacedSystemFont(
        ofSize: 11,
        weight: .medium
    )
    @MainActor public static let sidebarIdentifierNSFont: NSFont = .monospacedSystemFont(ofSize: 12, weight: .regular)
    @MainActor public static let sidebarSectionNSFont: NSFont = .systemFont(ofSize: 11.5, weight: .semibold)

    @MainActor public static let monoCellNSFont: NSFont = gridCellNSFont()
    @MainActor public static let italicNullNSFont: NSFont = gridSentinelNSFont()

    @MainActor public static func sqlEditorNSFont(size: CGFloat = 13) -> NSFont {
        NSFont.monospacedSystemFont(ofSize: size, weight: .regular)
    }

    @MainActor public static func sqlGutterNSFont(size: CGFloat = 11, isCurrentLine: Bool = false) -> NSFont {
        NSFont.monospacedSystemFont(ofSize: size, weight: isCurrentLine ? .medium : .regular)
    }

    @MainActor public static let gridLineNSColor = NSColor(name: nil) { appearance in
        let match = appearance.bestMatch(from: [
            .accessibilityHighContrastDarkAqua,
            .accessibilityHighContrastAqua,
            .darkAqua,
            .aqua,
        ])
        switch match {
        case .accessibilityHighContrastDarkAqua:
            return NSColor(white: 1.0, alpha: 0.16)
        case .accessibilityHighContrastAqua:
            return NSColor(white: 0.0, alpha: 0.16)
        case .darkAqua:
            return NSColor(white: 1.0, alpha: 0.06)
        default:
            return NSColor(white: 0.0, alpha: 0.06)
        }
    }

    @MainActor public static let sqlGutterBackgroundNSColor: NSColor = .quaternarySystemFill

    @MainActor public static let gridSelectedRowActiveNSColor = NSColor(name: nil) { appearance in
        let match = appearance.bestMatch(from: [
            .accessibilityHighContrastDarkAqua,
            .accessibilityHighContrastAqua,
            .darkAqua,
            .aqua,
        ])
        switch match {
        case .accessibilityHighContrastDarkAqua:
            return NSColor.controlAccentColor.withAlphaComponent(0.24)
        case .accessibilityHighContrastAqua:
            return NSColor.controlAccentColor.withAlphaComponent(0.18)
        case .darkAqua:
            return NSColor.controlAccentColor.withAlphaComponent(0.16)
        default:
            return NSColor.controlAccentColor.withAlphaComponent(0.10)
        }
    }

    @MainActor public static let gridSelectedRowInactiveNSColor: NSColor =
        .unemphasizedSelectedContentBackgroundColor.withAlphaComponent(0.55)

    @MainActor public static let gridSelectedCellActiveNSColor = NSColor(name: nil) { appearance in
        let match = appearance.bestMatch(from: [
            .accessibilityHighContrastDarkAqua,
            .accessibilityHighContrastAqua,
            .darkAqua,
            .aqua,
        ])
        switch match {
        case .accessibilityHighContrastDarkAqua:
            return NSColor.controlAccentColor.withAlphaComponent(0.32)
        case .accessibilityHighContrastAqua:
            return NSColor.controlAccentColor.withAlphaComponent(0.24)
        case .darkAqua:
            return NSColor.controlAccentColor.withAlphaComponent(0.24)
        default:
            return NSColor.controlAccentColor.withAlphaComponent(0.16)
        }
    }

    @MainActor public static let gridSelectedCellInactiveNSColor: NSColor =
        .unemphasizedSelectedContentBackgroundColor.withAlphaComponent(0.35)

    @MainActor public static let gridSelectedCellBorderNSColor: NSColor = .controlAccentColor
    @MainActor public static let gridSelectedCellInactiveBorderNSColor: NSColor =
        .controlAccentColor.withAlphaComponent(0.40)

    @MainActor public static let sqlPlainNSColor: NSColor = .labelColor
    @MainActor public static let sqlKeywordNSColor: NSColor = .systemBlue
    @MainActor public static let sqlStringNSColor: NSColor = .systemRed
    @MainActor public static let sqlDollarStringNSColor: NSColor = .systemPink
    @MainActor public static let sqlIdentifierNSColor: NSColor = .systemTeal
    @MainActor public static let sqlCommentNSColor: NSColor = .secondaryLabelColor
    @MainActor public static let sqlNumberNSColor: NSColor = .systemPurple
    @MainActor public static let sqlErrorNSColor: NSColor = .systemOrange
}
