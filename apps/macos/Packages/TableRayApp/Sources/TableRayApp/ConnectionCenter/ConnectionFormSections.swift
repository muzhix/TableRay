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

/// Sticky top header for the modal `ConnectionFormView` sheet displaying connection identity and live ternary badges.
struct ConnectionFormHeader: View {
    let isCreatingNew: Bool
    let configRevision: UInt64?
    let draft: AppProfileDraft

    var body: some View {
        let trimmedName = draft.name.trimmingCharacters(in: .whitespacesAndNewlines)
        let titleText = if isCreatingNew {
            trimmedName.isEmpty ? "新建连接配置" : "新建连接 · \(trimmedName)"
        } else {
            trimmedName.isEmpty ? "编辑连接配置" : "编辑连接 · \(trimmedName)"
        }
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
