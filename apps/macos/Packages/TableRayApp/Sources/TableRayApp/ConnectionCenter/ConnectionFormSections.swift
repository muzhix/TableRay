import AppKit
import SwiftUI

/// Sticky top header displaying connection identity, live ternary badges, and navigation back to Welcome.
struct ConnectionFormHeader: View {
    let isCreatingNew: Bool
    let configRevision: UInt64?
    let draft: AppProfileDraft
    let showCancelNew: Bool
    let onCancelNew: () -> Void
    let onReturnToWelcome: () -> Void

    var body: some View {
        let trimmedName = draft.name.trimmingCharacters(in: .whitespacesAndNewlines)
        let titleText = trimmedName.isEmpty ? (isCreatingNew ? "新建连接配置" : "未命名连接") : trimmedName
        let tlsWarn = previewTlsWarning

        HStack(alignment: .center, spacing: SemanticTokens.spacingMD) {
            VStack(alignment: .leading, spacing: SemanticTokens.spacingXS) {
                HStack(spacing: SemanticTokens.spacingSM) {
                    Text(verbatim: titleText)
                        .font(.title3.weight(.semibold))
                        .lineLimit(1)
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
                    if let tlsWarn {
                        tlsWarningPill(tlsWarn)
                    }
                }
            }

            Spacer(minLength: SemanticTokens.spacingSM)

            HStack(spacing: SemanticTokens.spacingSM) {
                if showCancelNew {
                    Button("取消新建", action: onCancelNew)
                        .controlSize(.regular)
                }
                Button(action: onReturnToWelcome) {
                    Label(
                        isCreatingNew && !showCancelNew ? "返回欢迎页" : "欢迎页",
                        systemImage: isCreatingNew && !showCancelNew ? "chevron.left" : "house"
                    )
                }
                .controlSize(.regular)
            }
        }
        .padding(.horizontal, 20)
        .padding(.vertical, SemanticTokens.spacingMD)
        .background(SemanticTokens.windowBackground)
    }

    private var previewTlsWarning: (label: String, isDanger: Bool)? {
        switch draft.tlsPolicy {
        case .verifyFull, .verifyCa:
            nil
        case .requiredNoVerify:
            ("证书未校验", false)
        case .disabled:
            ConnectionFormHelper.isLocalHost(draft.host) ? nil : ("明文传输", true)
        }
    }

    private func tlsWarningPill(_ warn: (label: String, isDanger: Bool)) -> some View {
        let color = warn.isDanger ? SemanticTokens.dangerAccent : SemanticTokens.warningAccent
        return HStack(spacing: SemanticTokens.spacingXS) {
            Image(systemName: warn.isDanger ? "lock.open.fill" : "exclamationmark.triangle.fill")
                .font(.caption2)
            Text(warn.label)
                .font(.caption.weight(.medium))
        }
        .foregroundStyle(color)
        .padding(.horizontal, 7)
        .padding(.vertical, 3)
        .background(color.opacity(0.14), in: Capsule())
    }
}

/// Grouped macOS settings-style card used inside `ConnectionFormView`.
struct ConnectionFormCard<Content: View>: View {
    let title: String
    let subtitle: String?
    let systemImage: String
    @ViewBuilder let content: () -> Content

    init(
        title: String,
        subtitle: String? = nil,
        systemImage: String,
        @ViewBuilder content: @escaping () -> Content
    ) {
        self.title = title
        self.subtitle = subtitle
        self.systemImage = systemImage
        self.content = content
    }

    var body: some View {
        VStack(alignment: .leading, spacing: SemanticTokens.spacingMD) {
            HStack(alignment: .firstTextBaseline, spacing: SemanticTokens.spacingSM) {
                Image(systemName: systemImage)
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(SemanticTokens.secondaryText)
                Text(title)
                    .font(.subheadline.weight(.semibold))
                if let subtitle {
                    Text(subtitle)
                        .font(.caption)
                        .foregroundStyle(SemanticTokens.tertiaryText)
                }
                Spacer(minLength: 0)
            }

            Divider()

            VStack(alignment: .leading, spacing: SemanticTokens.spacingMD) {
                content()
            }
        }
        .padding(SemanticTokens.spacingLG)
        .background(SemanticTokens.controlBackground, in: RoundedRectangle(cornerRadius: 10))
        .overlay(
            RoundedRectangle(cornerRadius: 10)
                .strokeBorder(SemanticTokens.separator.opacity(0.65), lineWidth: 1)
        )
    }
}

/// Always-visible vertical label + input control wrapper so entered values remain self-explanatory.
struct ConnectionLabeledField<Content: View>: View {
    let title: String
    let isRequired: Bool
    let caption: String?
    let isError: Bool
    @ViewBuilder let content: () -> Content

    init(
        _ title: String,
        isRequired: Bool = false,
        caption: String? = nil,
        isError: Bool = false,
        @ViewBuilder content: @escaping () -> Content
    ) {
        self.title = title
        self.isRequired = isRequired
        self.caption = caption
        self.isError = isError
        self.content = content
    }

    var body: some View {
        VStack(alignment: .leading, spacing: SemanticTokens.spacingXS) {
            HStack(spacing: 3) {
                Text(title)
                    .font(.caption.weight(.medium))
                    .foregroundStyle(isError ? SemanticTokens.dangerAccent : SemanticTokens.secondaryText)
                if isRequired {
                    Text("*")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(SemanticTokens.dangerAccent)
                }
            }
            content()
            if let caption {
                Text(caption)
                    .font(.caption2)
                    .foregroundStyle(isError ? SemanticTokens.dangerAccent : SemanticTokens.tertiaryText)
            }
        }
    }
}

/// Diagnostic feedback card displayed after running `testConnection`.
struct ConnectionTestResultBanner: View {
    let result: AppConnectionTestResult

    var body: some View {
        let accent = result.isOk ? SemanticTokens.successAccent : SemanticTokens.dangerAccent
        VStack(alignment: .leading, spacing: SemanticTokens.spacingSM) {
            HStack(spacing: SemanticTokens.spacingSM) {
                Image(systemName: result.isOk ? "checkmark.circle.fill" : "xmark.octagon.fill")
                    .foregroundStyle(accent)
                Text(result.isOk ? "连通性校验通过" : (result.failureKind?.rawValue ?? "连接失败"))
                    .font(.subheadline.weight(.semibold))
                Spacer()
                if let version = result.serverVersion {
                    Text(verbatim: version)
                        .font(.caption.monospacedDigit())
                        .foregroundStyle(SemanticTokens.secondaryText)
                        .padding(.horizontal, 6)
                        .padding(.vertical, 2)
                        .background(SemanticTokens.windowBackground, in: Capsule())
                }
            }

            Text(result.summary)
                .font(.caption)
                .foregroundStyle(SemanticTokens.primaryText)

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
        .background(accent.opacity(0.08), in: RoundedRectangle(cornerRadius: 10))
        .overlay(
            RoundedRectangle(cornerRadius: 10)
                .strokeBorder(accent.opacity(0.35), lineWidth: 1)
        )
    }
}

/// Sidebar row for a persisted `AppConnectionProfile`, formatted without locale port commas.
struct ConnectionProfileSidebarRow: View {
    let profile: AppConnectionProfile

    var body: some View {
        let envColor = SemanticTokens.environmentColor(for: profile.environmentTag.tone)
        let endpoint = ConnectionFormHelper.formatEndpoint(
            dialect: profile.dialect,
            host: profile.host,
            port: profile.port
        )
        VStack(alignment: .leading, spacing: 3) {
            HStack(spacing: SemanticTokens.spacingXS) {
                Image(systemName: profile.environmentTag.symbolName)
                    .font(.caption2)
                    .foregroundStyle(envColor)
                Text(verbatim: profile.name)
                    .font(.subheadline.weight(.medium))
                    .lineLimit(1)
                if profile.safetyProfile != .standard {
                    Image(systemName: profile.safetyProfile == .readOnlyGuard ? "lock.fill" : "shield.fill")
                        .font(.caption2)
                        .foregroundStyle(
                            profile.safetyProfile == .protected
                                ? SemanticTokens.warningAccent
                                : SemanticTokens.secondaryText
                        )
                }
                Spacer(minLength: SemanticTokens.spacingXS)
                Text(verbatim: "r\(profile.configRevision)")
                    .font(.caption2.monospacedDigit())
                    .foregroundStyle(SemanticTokens.tertiaryText)
            }
            HStack(spacing: SemanticTokens.spacingXS) {
                Text(verbatim: endpoint)
                    .font(.caption2.monospacedDigit())
                    .foregroundStyle(SemanticTokens.secondaryText)
                    .lineLimit(1)
                if let warn = profile.tlsWarningLabel {
                    Text(warn)
                        .font(.caption2)
                        .foregroundStyle(SemanticTokens.warningAccent)
                }
            }
        }
        .padding(.vertical, 3)
    }
}
