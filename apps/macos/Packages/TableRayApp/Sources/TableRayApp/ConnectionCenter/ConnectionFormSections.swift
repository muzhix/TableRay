import AppKit
import SwiftUI

/// Shared horizontal-label metrics for `ConnectionFormView` so all rows align cleanly.
enum ConnectionFormLayout {
    static let primaryLabelWidth: CGFloat = 76
    static let inlineLabelWidth: CGFloat = 56
    static let labelSpacing: CGFloat = 10
    static let rowSpacing: CGFloat = 10
    static let secondaryFieldWidth: CGFloat = 148
    static let portFieldWidth: CGFloat = 88
    static let controlLeadingInset: CGFloat = primaryLabelWidth + labelSpacing
}

/// Sticky top header for the modal `ConnectionFormView` sheet displaying connection identity,
/// read-only engine badge, optional Step-1 back navigation, and live ternary badges.
struct ConnectionFormHeader: View {
    let isCreatingNew: Bool
    let configRevision: UInt64?
    let draft: AppProfileDraft
    let onChangeEngine: (() -> Void)?

    var body: some View {
        let trimmedName = draft.name.trimmingCharacters(in: .whitespacesAndNewlines)
        let titleText = if isCreatingNew {
            trimmedName.isEmpty ? "新建连接配置" : "新建连接 · \(trimmedName)"
        } else {
            trimmedName.isEmpty ? "编辑连接配置" : "编辑连接 · \(trimmedName)"
        }

        HStack(alignment: .center, spacing: SemanticTokens.spacingMD) {
            VStack(alignment: .leading, spacing: SemanticTokens.spacingXS) {
                HStack(spacing: SemanticTokens.spacingSM) {
                    if let onChangeEngine {
                        Button(action: onChangeEngine) {
                            HStack(spacing: 4) {
                                Image(systemName: "chevron.left")
                                    .font(.system(size: 10.5, weight: .semibold))
                                Text("更换引擎")
                                    .font(.caption.weight(.medium))
                            }
                            .foregroundStyle(SemanticTokens.primaryText)
                            .padding(.horizontal, 8)
                            .padding(.vertical, 4)
                            .background(SemanticTokens.controlSurface, in: RoundedRectangle(cornerRadius: 6))
                            .overlay(
                                RoundedRectangle(cornerRadius: 6)
                                    .strokeBorder(SemanticTokens.borderSubtle, lineWidth: 0.75)
                            )
                        }
                        .buttonStyle(.plain)
                        .help("返回数据库引擎选择页")
                        .accessibilityIdentifier("connectionForm.changeEngineButton")
                    }

                    Text(verbatim: titleText)
                        .font(.title3.weight(.semibold))
                        .lineLimit(1)

                    EngineIdentityPill(
                        engineKind: draft.engineKind,
                        endpointKind: draft.endpoint.kind
                    )

                    if isCreatingNew {
                        Text("新连接草稿")
                            .font(.caption2.weight(.medium))
                            .foregroundStyle(SemanticTokens.secondaryText)
                            .padding(.horizontal, 6)
                            .padding(.vertical, 2)
                            .background(SemanticTokens.controlBackground, in: Capsule())
                    } else if let rev = configRevision {
                        Text(verbatim: "r\(rev)")
                            .font(.caption2.monospacedDigit())
                            .foregroundStyle(SemanticTokens.secondaryText)
                            .padding(.horizontal, 6)
                            .padding(.vertical, 2)
                            .background(SemanticTokens.controlBackground, in: Capsule())
                    }
                }

                HStack(spacing: SemanticTokens.spacingSM) {
                    EnvironmentBadge(
                        tag: draft.environmentTag,
                        safetyProfile: draft.safetyProfile,
                        isDemoData: false
                    )
                    if draft.endpoint.kind != .localFile {
                        let posture = AppChannelPosture.evaluate(
                            tlsPolicy: draft.tlsPolicy,
                            sshPolicy: draft.sshPolicy,
                            isLocalHost: draft.endpoint.isLocalHost
                        )
                        if posture.isWarningOrInfoPill {
                            ConnectionChannelBadge(
                                tlsPolicy: draft.tlsPolicy,
                                sshPolicy: draft.sshPolicy,
                                isLocalHost: draft.endpoint.isLocalHost,
                                compact: false,
                                pillStyle: true
                            )
                        }
                    }
                }
            }

            Spacer(minLength: SemanticTokens.spacingSM)
        }
        .padding(.horizontal, 20)
        .padding(.vertical, SemanticTokens.spacingMD)
        .background(SemanticTokens.windowBackground)
    }
}

/// Compact macOS-native grouped card container without redundant header chrome.
struct ConnectionFormGroup<Content: View>: View {
    @ViewBuilder let content: () -> Content

    var body: some View {
        VStack(alignment: .leading, spacing: ConnectionFormLayout.rowSpacing) {
            content()
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 14)
        .background(SemanticTokens.controlBackground, in: RoundedRectangle(cornerRadius: 10))
        .overlay(
            RoundedRectangle(cornerRadius: 10)
                .strokeBorder(SemanticTokens.separator.opacity(0.6), lineWidth: 1)
        )
    }
}

/// Compact horizontal form row with right-aligned label column and aligned control track.
struct ConnectionFormRow<Content: View>: View {
    let title: String
    let isRequired: Bool
    let isError: Bool
    let alignment: VerticalAlignment
    @ViewBuilder let content: () -> Content

    init(
        _ title: String,
        isRequired: Bool = false,
        isError: Bool = false,
        alignment: VerticalAlignment = .center,
        @ViewBuilder content: @escaping () -> Content
    ) {
        self.title = title
        self.isRequired = isRequired
        self.isError = isError
        self.alignment = alignment
        self.content = content
    }

    var body: some View {
        HStack(alignment: alignment, spacing: ConnectionFormLayout.labelSpacing) {
            ConnectionFormFieldLabel(
                title,
                isRequired: isRequired,
                isError: isError,
                width: ConnectionFormLayout.primaryLabelWidth
            )
            content()
        }
    }
}

/// Right-aligned field label shared by primary and inline secondary columns.
struct ConnectionFormFieldLabel: View {
    let title: String
    let isRequired: Bool
    let isError: Bool
    let width: CGFloat?

    init(
        _ title: String,
        isRequired: Bool = false,
        isError: Bool = false,
        width: CGFloat? = nil
    ) {
        self.title = title
        self.isRequired = isRequired
        self.isError = isError
        self.width = width
    }

    var body: some View {
        HStack(spacing: 2) {
            Text(title)
                .font(.system(size: 12.5))
                .foregroundStyle(isError ? SemanticTokens.dangerAccent : SemanticTokens.secondaryText)
                .lineLimit(1)
            if isRequired {
                Text("*")
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(SemanticTokens.dangerAccent)
            }
        }
        .frame(width: width, alignment: .trailing)
    }
}

/// Diagnostic feedback card displayed after running `testConnection`.
struct ConnectionTestResultBanner: View {
    let result: AppConnectionTestResult

    private var effectiveTier: AppSupportTier {
        if let tier = result.supportTier {
            return tier
        }
        return result.baselineVerified ? .tier1Verified : .tier2CompatibleDegraded
    }

    private struct BannerPalette {
        let accent: Color
        let fill: Color
        let border: Color
    }

    private var bannerColors: BannerPalette {
        if !result.isOk {
            return BannerPalette(
                accent: SemanticTokens.dangerAccent,
                fill: SemanticTokens.bannerDangerSurface,
                border: SemanticTokens.bannerDangerBorder
            )
        }
        switch effectiveTier {
        case .tier1Verified:
            return BannerPalette(
                accent: SemanticTokens.successAccent,
                fill: SemanticTokens.bannerSuccessSurface,
                border: SemanticTokens.bannerSuccessBorder
            )
        case .tier2CompatibleDegraded, .tier3ReadOnlyFallback:
            return BannerPalette(
                accent: SemanticTokens.warningAccent,
                fill: SemanticTokens.bannerWarningSurface,
                border: SemanticTokens.bannerWarningBorder
            )
        }
    }

    private var versionBadgeText: String? {
        guard let version = result.serverVersion, !version.isEmpty else { return nil }
        if let flavor = result.serverFlavorLabel, !flavor.isEmpty {
            return "\(flavor) \(version)"
        }
        return version
    }

    var body: some View {
        let palette = bannerColors
        VStack(alignment: .leading, spacing: SemanticTokens.spacingSM) {
            HStack(spacing: SemanticTokens.spacingSM) {
                Image(systemName: result.isOk ? "checkmark.circle.fill" : "xmark.octagon.fill")
                    .foregroundStyle(palette.accent)
                Text(result.isOk ? "连通性校验通过" : (result.failureKind?.rawValue ?? "连接失败"))
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(SemanticTokens.primaryText)
                if result.isOk {
                    HStack(spacing: 4) {
                        Image(systemName: effectiveTier.symbolName)
                            .font(.system(size: 10, weight: .semibold))
                        Text(effectiveTier.badgeLabel)
                            .font(.caption2.weight(.semibold))
                    }
                    .foregroundStyle(palette.accent)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(SemanticTokens.embeddedNeutralChipSurface, in: Capsule())
                }
                Spacer()
                if let badgeText = versionBadgeText {
                    Text(verbatim: badgeText)
                        .font(.caption.monospacedDigit())
                        .foregroundStyle(SemanticTokens.secondaryText)
                        .padding(.horizontal, 6)
                        .padding(.vertical, 2)
                        .background(SemanticTokens.elevatedCardSurface, in: Capsule())
                        .overlay(
                            Capsule().strokeBorder(SemanticTokens.borderSubtle, lineWidth: 0.75)
                        )
                }
            }

            Text(result.summary)
                .font(.caption)
                .foregroundStyle(SemanticTokens.primaryText)

            if result.isOk, !result.degradedReasons.isEmpty {
                VStack(alignment: .leading, spacing: 3) {
                    ForEach(result.degradedReasons, id: \.self) { reason in
                        HStack(alignment: .top, spacing: 5) {
                            Image(systemName: effectiveTier.symbolName)
                                .font(.system(size: 10))
                                .foregroundStyle(SemanticTokens.warningAccent)
                                .padding(.top, 2)
                            Text(reason)
                                .font(.caption)
                                .foregroundStyle(SemanticTokens.secondaryText)
                        }
                    }
                }
                .padding(.vertical, 2)
            }

            if result.isOk {
                HStack(spacing: SemanticTokens.spacingMD) {
                    Label(
                        result.tlsActive ? "TLS 已加密" : "明文通道",
                        systemImage: result.tlsActive ? "lock.fill" : "lock.open.fill"
                    )
                    if let sessionTz = result.sessionTz {
                        Label("会话时区：\(sessionTz)", systemImage: "clock")
                    }
                }
                .font(.caption2)
                .foregroundStyle(SemanticTokens.secondaryText)
            }

            Text("建议操作：\(result.nextAction)")
                .font(.caption)
                .foregroundStyle(SemanticTokens.secondaryText)
        }
        .padding(SemanticTokens.spacingMD)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(palette.fill, in: RoundedRectangle(cornerRadius: 10))
        .overlay(
            RoundedRectangle(cornerRadius: 10)
                .strokeBorder(palette.border, lineWidth: 1)
        )
    }
}

/// Shared Keychain storage indicator pill aligned with the secondary field track.
struct ConnectionKeychainPill: View {
    let hasStoredSecret: Bool

    var body: some View {
        HStack(spacing: 5) {
            Image(systemName: hasStoredSecret ? "key.fill" : "lock.shield")
                .font(.caption)
                .foregroundStyle(hasStoredSecret ? SemanticTokens.successAccent : SemanticTokens.secondaryText)
            Text(hasStoredSecret ? "已存于 Keychain" : "独占存 Keychain")
                .font(.caption)
                .foregroundStyle(hasStoredSecret ? SemanticTokens.primaryText : SemanticTokens.secondaryText)
                .lineLimit(1)
        }
        .padding(.horizontal, 10)
        .frame(width: ConnectionFormLayout.secondaryFieldWidth, height: 22)
        .background(SemanticTokens.subtleSurface, in: RoundedRectangle(cornerRadius: 5))
        .overlay(
            RoundedRectangle(cornerRadius: 5)
                .strokeBorder(SemanticTokens.separator.opacity(0.45), lineWidth: 0.75)
        )
    }
}
