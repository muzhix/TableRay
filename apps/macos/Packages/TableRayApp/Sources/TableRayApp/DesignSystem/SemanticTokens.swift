import AppKit
import SwiftUI

/// Centralized macOS semantic color and layout tokens (DESIGN.md §3).
public enum SemanticTokens {
    public static let spacingXS: CGFloat = 4
    public static let spacingSM: CGFloat = 8
    public static let spacingMD: CGFloat = 12
    public static let spacingLG: CGFloat = 16

    public static let comfortableRowHeight: CGFloat = 28
    public static let compactRowHeight: CGFloat = 23
    public static let defaultSidebarWidth: CGFloat = 224
    public static let defaultInspectorWidth: CGFloat = 320

    public static let windowBackground = Color(nsColor: .windowBackgroundColor)
    public static let controlBackground = Color(nsColor: .controlBackgroundColor)
    public static let separator = Color(nsColor: .separatorColor)
    public static let primaryText = Color(nsColor: .labelColor)
    public static let secondaryText = Color(nsColor: .secondaryLabelColor)
    public static let tertiaryText = Color(nsColor: .tertiaryLabelColor)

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

    public static let monoFont: Font = .system(.body, design: .monospaced)
    @MainActor public static let monoCellNSFont: NSFont = .monospacedDigitSystemFont(
        ofSize: 12.5,
        weight: .regular
    )
    @MainActor public static let italicNullNSFont: NSFont = {
        let base = NSFont.systemFont(ofSize: 12, weight: .medium)
        return NSFontManager.shared.convert(base, toHaveTrait: .italicFontMask)
    }()

    @MainActor public static func sqlEditorNSFont(size: CGFloat = 13) -> NSFont {
        NSFont.monospacedSystemFont(ofSize: size, weight: .regular)
    }

    @MainActor public static let sqlPlainNSColor: NSColor = .labelColor
    @MainActor public static let sqlKeywordNSColor: NSColor = .systemBlue
    @MainActor public static let sqlStringNSColor: NSColor = .systemRed
    @MainActor public static let sqlDollarStringNSColor: NSColor = .systemPink
    @MainActor public static let sqlIdentifierNSColor: NSColor = .systemTeal
    @MainActor public static let sqlCommentNSColor: NSColor = .secondaryLabelColor
    @MainActor public static let sqlNumberNSColor: NSColor = .systemPurple
    @MainActor public static let sqlErrorNSColor: NSColor = .systemOrange
}
