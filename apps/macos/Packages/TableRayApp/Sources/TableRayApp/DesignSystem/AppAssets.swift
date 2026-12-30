import AppKit
import SwiftUI

/// Menu bar icon priority state (`Attention > Busy > Idle`, DESIGN.md §7).
public enum MenuBarStatusState: String, Sendable, CaseIterable {
    case idle
    case busy
    case attention
}

/// Exclusive `Bundle.main` asset loader for `icon/TableRayUI.xcassets` with safe SF Symbol fallback.
public enum AppAssets {
    public static func hasBundledArtwork(bundle: Bundle = .main) -> Bool {
        bundle.image(forResource: NSImage.Name("TableRayArtwork")) != nil
    }

    public static func artworkImage(bundle: Bundle = .main) -> NSImage {
        if let image = bundle.image(forResource: NSImage.Name("TableRayArtwork")) {
            return image
        }
        return NSImage(systemSymbolName: "tablecells.fill", accessibilityDescription: "TableRay")
            ?? NSImage(size: NSSize(width: 64, height: 64))
    }

    public static func menuBarTemplateImage(
        for state: MenuBarStatusState,
        bundle: Bundle = .main
    ) -> NSImage {
        let resourceName: String
        let fallbackSymbol: String
        let accessibilityLabel: String

        switch state {
        case .idle:
            resourceName = "TableRayMenuTemplate"
            fallbackSymbol = "tablecells"
            accessibilityLabel = "TableRay"
        case .busy:
            resourceName = "TableRayBusyTemplate"
            fallbackSymbol = "tablecells.badge.ellipsis"
            accessibilityLabel = "TableRay · 任务运行中"
        case .attention:
            resourceName = "TableRayAttentionTemplate"
            fallbackSymbol = "exclamationmark.triangle.fill"
            accessibilityLabel = "TableRay · 有结果待核实"
        }

        let image: NSImage = if let loaded = bundle.image(forResource: NSImage.Name(resourceName))?.copy() as? NSImage {
            loaded
        } else {
            NSImage(
                systemSymbolName: fallbackSymbol,
                accessibilityDescription: accessibilityLabel
            ) ?? NSImage(size: NSSize(width: 18, height: 18))
        }
        image.size = NSSize(width: 18, height: 18)
        image.isTemplate = true
        image.accessibilityDescription = accessibilityLabel
        return image
    }
}

/// Appearance-reactive SwiftUI brand artwork view that switches `TableRayArtwork`
/// Light/Dark assets instantaneously when `colorScheme` or `NSApp.appearance` changes (`DESIGN.md §2.2`).
public struct TableRayArtworkView: View {
    public let size: CGFloat
    public let bundle: Bundle

    @Environment(\.colorScheme) private var colorScheme

    public init(size: CGFloat, bundle: Bundle = .main) {
        self.size = size
        self.bundle = bundle
    }

    public var body: some View {
        Group {
            if AppAssets.hasBundledArtwork(bundle: bundle) {
                Image("TableRayArtwork", bundle: bundle)
                    .resizable()
                    .scaledToFit()
                    .id(colorScheme)
            } else {
                Image(systemName: "tablecells.fill")
                    .resizable()
                    .scaledToFit()
                    .foregroundStyle(SemanticTokens.primaryText)
            }
        }
        .frame(width: size, height: size)
        .accessibilityLabel("TableRay 标志")
    }
}
