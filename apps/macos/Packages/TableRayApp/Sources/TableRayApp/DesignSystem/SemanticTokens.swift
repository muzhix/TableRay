import AppKit
import SwiftUI

/// Centralized macOS semantic color, four-tier elevation, appearance-calibrated tint curves,
/// layout, and dual-track typography tokens (`DESIGN.md §3.1–§3.3`).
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

    // MARK: - Core Semantic Surfaces & Text

    public static let windowBackground = Color(nsColor: .windowBackgroundColor)
    public static let canvasSurface = Color(nsColor: .textBackgroundColor)
    public static let sidebarBackground = Color(nsColor: .tertiarySystemFill)
    public static let chromeBarBackground = Color(
        nsColor: dynamicNSColor(
            light: .tertiarySystemFill,
            dark: NSColor(white: 0.0, alpha: 0.18),
            highContrastLight: .tertiarySystemFill,
            highContrastDark: NSColor(white: 0.0, alpha: 0.28)
        )
    )
    public static let subtleSurface = Color(nsColor: .quaternarySystemFill)
    public static let textBackground = Color(nsColor: .textBackgroundColor)
    public static let controlBackground = Color(nsColor: .controlBackgroundColor)
    public static let separator = Color(nsColor: .separatorColor)
    public static let primaryText = Color(nsColor: .labelColor)
    public static let secondaryText = Color(nsColor: .secondaryLabelColor)
    public static let tertiaryText = Color(nsColor: .tertiaryLabelColor)
    public static let quaternaryFill = Color(nsColor: .quaternaryLabelColor)

    // MARK: - Four-Tier Elevation Surfaces (DESIGN.md §3.1.2)

    /// L2 elevated card / active tab / active segment surface: crisp white in Light,
    /// stepped-up luminance translucent gray in Dark (prevents sunken dark-hole cards).
    public static let elevatedCardSurface = Color(
        nsColor: dynamicNSColor(
            light: .textBackgroundColor,
            dark: NSColor(white: 1.0, alpha: 0.09),
            highContrastLight: .textBackgroundColor,
            highContrastDark: NSColor(white: 1.0, alpha: 0.13)
        )
    )

    public static let elevatedCardHoverSurface = Color(
        nsColor: dynamicNSColor(
            light: NSColor(white: 0.0, alpha: 0.035),
            dark: NSColor(white: 1.0, alpha: 0.13),
            highContrastLight: NSColor(white: 0.0, alpha: 0.06),
            highContrastDark: NSColor(white: 1.0, alpha: 0.17)
        )
    )

    /// Compact button surface sitting inside L2 cards (Edit / Disconnect / Connect idle state).
    public static let controlSurface = Color(
        nsColor: dynamicNSColor(
            light: .controlBackgroundColor,
            dark: NSColor(white: 1.0, alpha: 0.085),
            highContrastLight: .controlBackgroundColor,
            highContrastDark: NSColor(white: 1.0, alpha: 0.13)
        )
    )

    /// L3 opaque floating overlay surface (SQL completion panel, custom tooltips).
    public static let floatingOverlaySurface = Color(
        nsColor: dynamicNSColor(
            light: .controlBackgroundColor,
            dark: NSColor(srgbRed: 0.19, green: 0.19, blue: 0.20, alpha: 1.0),
            highContrastLight: .controlBackgroundColor,
            highContrastDark: NSColor(srgbRed: 0.22, green: 0.22, blue: 0.24, alpha: 1.0)
        )
    )

    public static let borderSubtle = Color(
        nsColor: dynamicNSColor(
            light: NSColor(white: 0.0, alpha: 0.08),
            dark: NSColor(white: 1.0, alpha: 0.12),
            highContrastLight: NSColor(white: 0.0, alpha: 0.24),
            highContrastDark: NSColor(white: 1.0, alpha: 0.28)
        )
    )

    public static let borderDefault = Color(
        nsColor: dynamicNSColor(
            light: NSColor(white: 0.0, alpha: 0.12),
            dark: NSColor(white: 1.0, alpha: 0.18),
            highContrastLight: NSColor(white: 0.0, alpha: 0.34),
            highContrastDark: NSColor(white: 1.0, alpha: 0.38)
        )
    )

    public static let elevatedShadowColor = Color(
        nsColor: dynamicNSColor(
            light: NSColor(white: 0.0, alpha: 0.06),
            dark: .clear,
            highContrastLight: NSColor(white: 0.0, alpha: 0.10),
            highContrastDark: .clear
        )
    )

    public static let floatingShadowColor = Color(
        nsColor: dynamicNSColor(
            light: NSColor(white: 0.0, alpha: 0.14),
            dark: NSColor(white: 0.0, alpha: 0.44),
            highContrastLight: NSColor(white: 0.0, alpha: 0.22),
            highContrastDark: NSColor(white: 0.0, alpha: 0.56)
        )
    )

    public static let previewTableAltRowSurface = Color(
        nsColor: dynamicNSColor(
            light: NSColor(white: 0.0, alpha: 0.03),
            dark: NSColor(white: 1.0, alpha: 0.04),
            highContrastLight: NSColor(white: 0.0, alpha: 0.06),
            highContrastDark: NSColor(white: 1.0, alpha: 0.08)
        )
    )

    public static let neutralChipSurface = Color(
        nsColor: dynamicNSColor(
            light: NSColor(white: 0.0, alpha: 0.06),
            dark: NSColor(white: 1.0, alpha: 0.11),
            highContrastLight: NSColor(white: 0.0, alpha: 0.12),
            highContrastDark: NSColor(white: 1.0, alpha: 0.22)
        )
    )

    public static let embeddedNeutralChipSurface = Color(
        nsColor: dynamicNSColor(
            light: NSColor(white: 1.0, alpha: 0.85),
            dark: NSColor(white: 1.0, alpha: 0.12),
            highContrastLight: NSColor(white: 1.0, alpha: 0.95),
            highContrastDark: NSColor(white: 1.0, alpha: 0.22)
        )
    )

    // MARK: - Interactive Accent & WCAG AA Button Contrast Pairs (DESIGN.md §3.1.3)

    /// Dedicated UI selection/activation accent decoupled from `environmentDev`.
    public static let interactiveAccent = Color(nsColor: .controlAccentColor)

    /// High-contrast foreground paired with `interactiveAccent` / `Color.accentColor` fills.
    public static let onAccentForeground = Color(
        nsColor: NSColor(name: nil) { appearance in
            var result: NSColor = .white
            appearance.performAsCurrentDrawingAppearance {
                if let rgb = NSColor.controlAccentColor.usingColorSpace(.sRGB) {
                    let luminance = 0.2126 * rgb.redComponent
                        + 0.7152 * rgb.greenComponent
                        + 0.0722 * rgb.blueComponent
                    result = luminance > 0.58 ? NSColor(white: 0.06, alpha: 1.0) : .white
                }
            }
            return result
        }
    )

    public static let solidWarningBackground = Color(
        nsColor: dynamicNSColor(
            light: NSColor(srgbRed: 0.70, green: 0.34, blue: 0.0, alpha: 1.0),
            dark: .systemOrange,
            highContrastLight: NSColor(srgbRed: 0.60, green: 0.27, blue: 0.0, alpha: 1.0),
            highContrastDark: .systemOrange
        )
    )

    public static let solidWarningForeground = Color(
        nsColor: dynamicNSColor(
            light: .white,
            dark: NSColor(white: 0.06, alpha: 1.0),
            highContrastLight: .white,
            highContrastDark: .black
        )
    )

    public static let solidSuccessBackground = Color(
        nsColor: dynamicNSColor(
            light: NSColor(srgbRed: 0.09, green: 0.49, blue: 0.19, alpha: 1.0),
            dark: NSColor(srgbRed: 0.10, green: 0.49, blue: 0.22, alpha: 1.0),
            highContrastLight: NSColor(srgbRed: 0.07, green: 0.41, blue: 0.15, alpha: 1.0),
            highContrastDark: NSColor(srgbRed: 0.08, green: 0.45, blue: 0.19, alpha: 1.0)
        )
    )

    public static let solidSuccessForeground = Color.white

    public static let solidDangerBackground = Color(
        nsColor: dynamicNSColor(
            light: NSColor(srgbRed: 0.80, green: 0.14, blue: 0.14, alpha: 1.0),
            dark: NSColor(srgbRed: 0.86, green: 0.20, blue: 0.18, alpha: 1.0),
            highContrastLight: NSColor(srgbRed: 0.68, green: 0.10, blue: 0.10, alpha: 1.0),
            highContrastDark: NSColor(srgbRed: 0.94, green: 0.25, blue: 0.22, alpha: 1.0)
        )
    )

    public static let solidDangerForeground = Color.white

    // MARK: - Environment & Status Accents + Calibrated Tint Curves

    public static let environmentDev = Color(nsColor: .systemBlue)
    public static let environmentTest = Color(nsColor: .systemTeal)
    public static let environmentStaging = Color(nsColor: .systemOrange)
    public static let environmentProd = Color(nsColor: .systemRed)

    public static let warningAccent = Color(nsColor: .systemOrange)
    public static let dangerAccent = Color(nsColor: .systemRed)
    public static let successAccent = Color(nsColor: .systemGreen)

    public static func environmentNSColor(for tone: EnvironmentTone) -> NSColor {
        switch tone {
        case .dev: .systemBlue
        case .test: .systemTeal
        case .staging: .systemOrange
        case .prod: .systemRed
        }
    }

    public static func environmentColor(for tone: EnvironmentTone) -> Color {
        Color(nsColor: environmentNSColor(for: tone))
    }

    public static func environmentTintFill(for tone: EnvironmentTone) -> Color {
        semanticTintColor(
            environmentNSColor(for: tone),
            light: 0.13,
            dark: 0.20,
            highContrastLight: 0.22,
            highContrastDark: 0.26
        )
    }

    public static func environmentTintBorder(for tone: EnvironmentTone) -> Color {
        semanticTintColor(
            environmentNSColor(for: tone),
            light: 0.32,
            dark: 0.45,
            highContrastLight: 0.65,
            highContrastDark: 0.70
        )
    }

    public static func semanticChipFill(_ base: NSColor) -> Color {
        semanticTintColor(base, light: 0.12, dark: 0.20, highContrastLight: 0.22, highContrastDark: 0.28)
    }

    public static func footerActionTintFill(_ base: NSColor) -> Color {
        semanticTintColor(base, light: 0.11, dark: 0.12, highContrastLight: 0.20, highContrastDark: 0.20)
    }

    public static func footerActionTintBorder(_ base: NSColor) -> Color {
        semanticTintColor(base, light: 0.18, dark: 0.22, highContrastLight: 0.45, highContrastDark: 0.42)
    }

    public static func bannerSurface(_ base: NSColor) -> Color {
        semanticTintColor(base, light: 0.10, dark: 0.18, highContrastLight: 0.18, highContrastDark: 0.24)
    }

    public static func bannerBorder(_ base: NSColor) -> Color {
        semanticTintColor(base, light: 0.28, dark: 0.40, highContrastLight: 0.55, highContrastDark: 0.62)
    }

    public static let bannerDangerSurface = bannerSurface(.systemRed)
    public static let bannerDangerBorder = bannerBorder(.systemRed)
    public static let bannerWarningSurface = bannerSurface(.systemOrange)
    public static let bannerWarningBorder = bannerBorder(.systemOrange)
    public static let bannerInfoSurface = bannerSurface(.controlAccentColor)
    public static let bannerInfoBorder = bannerBorder(.controlAccentColor)
    public static let bannerSuccessSurface = bannerSurface(.systemGreen)
    public static let bannerSuccessBorder = bannerBorder(.systemGreen)

    public static let selectionTintFill = semanticTintColor(
        .controlAccentColor,
        light: 0.09,
        dark: 0.18,
        highContrastLight: 0.16,
        highContrastDark: 0.24
    )

    public static let selectionTintBorder = semanticTintColor(
        .controlAccentColor,
        light: 0.62,
        dark: 0.78,
        highContrastLight: 0.85,
        highContrastDark: 0.92
    )
}

public extension SemanticTokens {
    // MARK: - M5 Schema Compare Diff Row Tints (DESIGN.md §3.1)

    static let diffAddedNSColor = dynamicTintNSColor(
        .systemGreen,
        light: 0.10,
        dark: 0.16,
        highContrastLight: 0.22,
        highContrastDark: 0.26
    )

    static let diffModifiedNSColor = dynamicTintNSColor(
        .systemBlue,
        light: 0.09,
        dark: 0.16,
        highContrastLight: 0.22,
        highContrastDark: 0.26
    )

    static let diffRemovedNSColor = dynamicTintNSColor(
        .systemRed,
        light: 0.10,
        dark: 0.18,
        highContrastLight: 0.24,
        highContrastDark: 0.28
    )

    static let diffRenameNSColor = dynamicTintNSColor(
        .systemOrange,
        light: 0.12,
        dark: 0.19,
        highContrastLight: 0.24,
        highContrastDark: 0.30
    )

    static let diffUncoveredNSColor = dynamicTintNSColor(
        .systemGray,
        light: 0.10,
        dark: 0.16,
        highContrastLight: 0.22,
        highContrastDark: 0.26
    )

    static let diffAddedSurface = Color(nsColor: diffAddedNSColor)
    static let diffModifiedSurface = Color(nsColor: diffModifiedNSColor)
    static let diffRemovedSurface = Color(nsColor: diffRemovedNSColor)
    static let diffRenameSurface = Color(nsColor: diffRenameNSColor)
    static let diffUncoveredSurface = Color(nsColor: diffUncoveredNSColor)
}
