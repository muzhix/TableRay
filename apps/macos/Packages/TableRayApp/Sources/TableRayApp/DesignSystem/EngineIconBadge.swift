import AppKit
import SwiftUI

/// Appearance-adaptive vector badge representing each supported database `AppEngineKind`.
///
/// Strictly uses macOS semantic colors via `SemanticTokens` so icons remain legible across
/// Light, Dark, and Increase Contrast appearances (`DESIGN.md §2.2 & §3.1`).
public struct EngineIconBadge: View {
    public let engineKind: AppEngineKind
    public let size: CGFloat
    public let isEnabled: Bool

    public init(engineKind: AppEngineKind, size: CGFloat = 34, isEnabled: Bool = true) {
        self.engineKind = engineKind
        self.size = size
        self.isEnabled = isEnabled
    }

    public var body: some View {
        let style = Self.visualStyle(for: engineKind)
        let cornerRadius = max(6, size * 0.24)
        ZStack {
            RoundedRectangle(cornerRadius: cornerRadius)
                .fill(isEnabled ? SemanticTokens.semanticChipFill(style.nsColor) : SemanticTokens.neutralChipSurface)
                .overlay(
                    RoundedRectangle(cornerRadius: cornerRadius)
                        .strokeBorder(
                            isEnabled
                                ? SemanticTokens.footerActionTintBorder(style.nsColor)
                                : SemanticTokens.borderSubtle,
                            lineWidth: 0.75
                        )
                )

            Image(systemName: style.symbolName)
                .font(.system(size: size * 0.46, weight: .semibold))
                .foregroundStyle(isEnabled ? Color(nsColor: style.nsColor) : SemanticTokens.tertiaryText)
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }

    public struct VisualStyle: Sendable {
        public let symbolName: String
        public let nsColor: NSColor
    }

    public static func visualStyle(for engineKind: AppEngineKind) -> VisualStyle {
        switch engineKind {
        case .mysql:
            VisualStyle(symbolName: "cylinder.split.1x2.fill", nsColor: .systemBlue)
        case .postgres:
            VisualStyle(symbolName: "server.rack", nsColor: .systemIndigo)
        case .mariadb:
            VisualStyle(symbolName: "cylinder.fill", nsColor: .systemTeal)
        case .mssql:
            VisualStyle(symbolName: "square.stack.3d.up.fill", nsColor: .systemRed)
        case .cockroachdb:
            VisualStyle(symbolName: "network", nsColor: .systemPurple)
        case .sqlite:
            VisualStyle(symbolName: "doc.text.fill", nsColor: .systemCyan)
        case .duckdb:
            VisualStyle(symbolName: "chart.bar.doc.horizontal.fill", nsColor: .systemOrange)
        case .libsql:
            VisualStyle(symbolName: "bolt.horizontal.circle.fill", nsColor: .systemMint)
        case .clickhouse:
            VisualStyle(symbolName: "chart.bar.xaxis", nsColor: .systemYellow)
        case .redshift:
            VisualStyle(symbolName: "cloud.fill", nsColor: .systemPink)
        }
    }
}

/// Compact read-only identity badge displayed in Step 2 (`ConnectionFormHeader`) and profile summaries.
public struct EngineIdentityPill: View {
    public let engineKind: AppEngineKind
    public let endpointKind: AppEndpointKind

    public init(engineKind: AppEngineKind, endpointKind: AppEndpointKind) {
        self.engineKind = engineKind
        self.endpointKind = endpointKind
    }

    public var body: some View {
        HStack(spacing: 6) {
            EngineIconBadge(engineKind: engineKind, size: 18)
            Text(verbatim: engineKind.rawValue)
                .font(.caption.weight(.semibold))
                .foregroundStyle(SemanticTokens.primaryText)
            Text(verbatim: "·")
                .font(.caption)
                .foregroundStyle(SemanticTokens.tertiaryText)
            Text(verbatim: endpointKind.shortBadge)
                .font(.caption2.weight(.medium))
                .foregroundStyle(SemanticTokens.secondaryText)
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 3)
        .background(SemanticTokens.elevatedCardSurface, in: Capsule())
        .overlay(
            Capsule()
                .strokeBorder(SemanticTokens.borderSubtle, lineWidth: 0.75)
        )
    }
}
