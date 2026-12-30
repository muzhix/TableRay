import AppKit
import SwiftUI

/// Canonical transport channel posture combining 4-tier TLS and OpenSSH tunnel state
/// (`blueprint.md §4.2`, `DESIGN.md §3.1`). Single source of truth across Connection Center,
/// form headers, launcher cards, workspace toolbar, and details popover.
public enum AppChannelPosture: Equatable, Sendable {
    case verifiedTls
    case unverifiedTls
    case sshEncryptedInnerPlaintext
    case remotePlaintext
    case localPlaintext

    public static func evaluate(
        tlsPolicy: AppTlsPolicy,
        sshPolicy: AppSshPolicy,
        isLocalHost: Bool
    ) -> AppChannelPosture {
        switch tlsPolicy {
        case .verifyFull, .verifyCa:
            .verifiedTls
        case .requiredNoVerify:
            .unverifiedTls
        case .disabled:
            if sshPolicy.isEnabled {
                .sshEncryptedInnerPlaintext
            } else if isLocalHost {
                .localPlaintext
            } else {
                .remotePlaintext
            }
        }
    }

    public var label: String? {
        switch self {
        case .verifiedTls: "TLS"
        case .unverifiedTls: "证书未校验"
        case .sshEncryptedInnerPlaintext: "SSH 隧道加密，隧道内明文"
        case .remotePlaintext: "明文传输"
        case .localPlaintext: nil
        }
    }

    public var compactLabel: String? {
        switch self {
        case .verifiedTls: "TLS"
        case .unverifiedTls: "证书未校验"
        case .sshEncryptedInnerPlaintext: "SSH 隧道"
        case .remotePlaintext: "明文传输"
        case .localPlaintext: nil
        }
    }

    public var symbolName: String? {
        switch self {
        case .verifiedTls: "lock.fill"
        case .unverifiedTls: "exclamationmark.triangle.fill"
        case .sshEncryptedInnerPlaintext: "network.badge.shield.half.filled"
        case .remotePlaintext: "lock.open.fill"
        case .localPlaintext: nil
        }
    }

    public var color: Color {
        switch self {
        case .verifiedTls: SemanticTokens.secondaryText
        case .unverifiedTls: SemanticTokens.warningAccent
        case .sshEncryptedInnerPlaintext: SemanticTokens.environmentTest
        case .remotePlaintext: SemanticTokens.dangerAccent
        case .localPlaintext: SemanticTokens.tertiaryText
        }
    }

    public var isWarningOrInfoPill: Bool {
        switch self {
        case .unverifiedTls, .sshEncryptedInnerPlaintext, .remotePlaintext: true
        case .verifiedTls, .localPlaintext: false
        }
    }
}

/// Unified ternary badge (symbol + label + semantic color) for TLS / SSH transport posture.
public struct ConnectionChannelBadge: View {
    public let posture: AppChannelPosture
    public let compact: Bool
    public let pillStyle: Bool

    public init(
        tlsPolicy: AppTlsPolicy,
        sshPolicy: AppSshPolicy,
        isLocalHost: Bool,
        compact: Bool = false,
        pillStyle: Bool = false
    ) {
        posture = AppChannelPosture.evaluate(
            tlsPolicy: tlsPolicy,
            sshPolicy: sshPolicy,
            isLocalHost: isLocalHost
        )
        self.compact = compact
        self.pillStyle = pillStyle
    }

    public var body: some View {
        if let text = compact ? posture.compactLabel : posture.label, let symbol = posture.symbolName {
            HStack(spacing: 3) {
                Image(systemName: symbol)
                    .font(.system(size: pillStyle ? 10 : 9.5, weight: .semibold))
                Text(text)
                    .font(
                        posture == .verifiedTls
                            ? .system(size: 10.5, weight: .medium, design: .monospaced)
                            : .system(size: pillStyle ? 11 : 10.5, weight: .medium)
                    )
                    .lineLimit(1)
            }
            .foregroundStyle(posture.color)
            .padding(.horizontal, pillStyle ? 7 : 0)
            .padding(.vertical, pillStyle ? 3 : 0)
            .background(
                pillStyle ? posture.color.opacity(0.14) : Color.clear,
                in: Capsule()
            )
            .help(posture.label ?? "")
        }
    }
}

/// Unified macOS native three-zone modal sheet scaffold:
/// sticky top `subtleSurface` header + top-aligned scrollable content + sticky bottom `subtleSurface` footer.
/// Eliminates vertical-centering dead whitespace and keeps all dialogs visually cohesive.
public struct AppModalSheetScaffold<
    HeaderTrailing: View,
    BodyContent: View,
    FooterLeading: View,
    FooterTrailing: View
>: View {
    public let title: String
    public let subtitle: String?
    public let systemImage: String
    public let iconColor: Color
    @ViewBuilder public let headerTrailing: () -> HeaderTrailing
    @ViewBuilder public let content: () -> BodyContent
    @ViewBuilder public let footerLeading: () -> FooterLeading
    @ViewBuilder public let footerTrailing: () -> FooterTrailing

    public init(
        title: String,
        subtitle: String? = nil,
        systemImage: String,
        iconColor: Color = SemanticTokens.environmentDev,
        @ViewBuilder headerTrailing: @escaping () -> HeaderTrailing = { EmptyView() },
        @ViewBuilder content: @escaping () -> BodyContent,
        @ViewBuilder footerLeading: @escaping () -> FooterLeading = { EmptyView() },
        @ViewBuilder footerTrailing: @escaping () -> FooterTrailing
    ) {
        self.title = title
        self.subtitle = subtitle
        self.systemImage = systemImage
        self.iconColor = iconColor
        self.headerTrailing = headerTrailing
        self.content = content
        self.footerLeading = footerLeading
        self.footerTrailing = footerTrailing
    }

    public var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: SemanticTokens.spacingSM) {
                Image(systemName: systemImage)
                    .font(.system(size: 14, weight: .semibold))
                    .foregroundStyle(iconColor)
                    .frame(width: 20)
                VStack(alignment: .leading, spacing: 1) {
                    Text(title)
                        .font(.system(size: 13.5, weight: .semibold))
                        .foregroundStyle(SemanticTokens.primaryText)
                    if let subtitle, !subtitle.isEmpty {
                        Text(verbatim: subtitle)
                            .font(.system(size: 11, design: .monospaced))
                            .foregroundStyle(SemanticTokens.secondaryText)
                            .lineLimit(1)
                            .truncationMode(.middle)
                    }
                }
                Spacer(minLength: SemanticTokens.spacingSM)
                headerTrailing()
            }
            .padding(.horizontal, 18)
            .padding(.vertical, 11)
            .background(SemanticTokens.subtleSurface)

            Divider()

            ScrollView {
                VStack(alignment: .leading, spacing: SemanticTokens.spacingMD) {
                    content()
                }
                .frame(maxWidth: .infinity, alignment: .topLeading)
                .padding(.horizontal, 18)
                .padding(.vertical, 14)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            .background(SemanticTokens.windowBackground)

            Divider()

            HStack(spacing: SemanticTokens.spacingSM) {
                footerLeading()
                Spacer(minLength: SemanticTokens.spacingSM)
                footerTrailing()
            }
            .padding(.horizontal, 18)
            .padding(.vertical, 10)
            .background(SemanticTokens.subtleSurface)
        }
        .background(SemanticTokens.windowBackground)
    }
}

/// Bordered macOS grouped card with crisp contrast in both Light and Dark appearances.
public struct AppFormGroupCard<Trailing: View, Content: View>: View {
    public let title: String?
    public let subtitle: String?
    @ViewBuilder public let trailing: () -> Trailing
    @ViewBuilder public let content: () -> Content

    public init(
        title: String? = nil,
        subtitle: String? = nil,
        @ViewBuilder trailing: @escaping () -> Trailing = { EmptyView() },
        @ViewBuilder content: @escaping () -> Content
    ) {
        self.title = title
        self.subtitle = subtitle
        self.trailing = trailing
        self.content = content
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            if title != nil || subtitle != nil {
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    if let title {
                        Text(title)
                            .font(.system(size: 11.5, weight: .semibold))
                            .foregroundStyle(SemanticTokens.secondaryText)
                    }
                    if let subtitle {
                        Text(subtitle)
                            .font(.system(size: 10.5))
                            .foregroundStyle(SemanticTokens.tertiaryText)
                            .lineLimit(1)
                    }
                    Spacer(minLength: 0)
                    trailing()
                }
                .padding(.horizontal, 2)
            }

            VStack(alignment: .leading, spacing: 10) {
                content()
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 12)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(SemanticTokens.controlBackground, in: RoundedRectangle(cornerRadius: 10))
            .overlay(
                RoundedRectangle(cornerRadius: 10)
                    .strokeBorder(SemanticTokens.separator.opacity(0.6), lineWidth: 0.75)
            )
        }
    }
}

/// Right-aligned fixed-width label row ensuring every form control track aligns vertically.
public struct AppFormRow<Content: View>: View {
    public let label: String
    public let labelWidth: CGFloat
    public let isRequired: Bool
    public let alignment: VerticalAlignment
    @ViewBuilder public let content: () -> Content

    public init(
        _ label: String,
        labelWidth: CGFloat = 84,
        isRequired: Bool = false,
        alignment: VerticalAlignment = .center,
        @ViewBuilder content: @escaping () -> Content
    ) {
        self.label = label
        self.labelWidth = labelWidth
        self.isRequired = isRequired
        self.alignment = alignment
        self.content = content
    }

    public var body: some View {
        HStack(alignment: alignment, spacing: 10) {
            HStack(spacing: 2) {
                Text(label)
                    .font(.system(size: 12))
                    .foregroundStyle(SemanticTokens.secondaryText)
                    .lineLimit(1)
                if isRequired {
                    Text("*")
                        .font(.system(size: 11.5, weight: .semibold))
                        .foregroundStyle(SemanticTokens.dangerAccent)
                }
            }
            .frame(width: labelWidth, alignment: .trailing)

            content()
        }
    }
}

/// Bordered monospaced preview box with crisp Light/Dark surface contrast.
public struct AppCodePreviewBox: View {
    public let text: String
    public let minHeight: CGFloat
    public let maxHeight: CGFloat

    public init(text: String, minHeight: CGFloat = 78, maxHeight: CGFloat = 118) {
        self.text = text
        self.minHeight = minHeight
        self.maxHeight = maxHeight
    }

    public var body: some View {
        ScrollView([.vertical, .horizontal]) {
            Text(verbatim: text)
                .font(.system(size: 11.5, design: .monospaced))
                .foregroundStyle(SemanticTokens.primaryText)
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 10)
                .padding(.vertical, 8)
        }
        .frame(minHeight: minHeight, maxHeight: maxHeight)
        .background(SemanticTokens.textBackground, in: RoundedRectangle(cornerRadius: 7))
        .overlay(
            RoundedRectangle(cornerRadius: 7)
                .strokeBorder(SemanticTokens.separator.opacity(0.75), lineWidth: 0.75)
        )
    }
}

/// Standardized tinted callout bar for warnings, info notices, read-only guards, and errors.
public struct AppInlineCallout: View {
    public let message: String
    public let systemImage: String
    public let color: Color

    public init(_ message: String, systemImage: String, color: Color) {
        self.message = message
        self.systemImage = systemImage
        self.color = color
    }

    public var body: some View {
        HStack(alignment: .top, spacing: 7) {
            Image(systemName: systemImage)
                .font(.system(size: 11.5, weight: .semibold))
                .foregroundStyle(color)
                .padding(.top, 1)
            Text(message)
                .font(.system(size: 11.5))
                .foregroundStyle(SemanticTokens.primaryText)
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 7)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(color.opacity(0.10), in: RoundedRectangle(cornerRadius: 7))
        .overlay(
            RoundedRectangle(cornerRadius: 7)
                .strokeBorder(color.opacity(0.28), lineWidth: 0.75)
        )
    }
}
