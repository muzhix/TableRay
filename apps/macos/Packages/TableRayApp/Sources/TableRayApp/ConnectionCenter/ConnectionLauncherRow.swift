import SwiftUI

/// Rich launcher card row for a persisted `AppConnectionProfile` with ternary environment badge,
/// connectivity probe status dot (green = passed, red/orange = failed), active workspace indicator,
/// clear selection highlight, and comfortably sized right-side action buttons.
struct ConnectionLauncherRow: View {
    let profile: AppConnectionProfile
    let isSelected: Bool
    let isOpenInWorkspace: Bool
    let probeStatus: ConnectionProbeStatus?
    let onTapCard: () -> Void
    let onOpenWorkspace: () -> Void
    let onDisconnect: () -> Void
    let onEdit: () -> Void

    @State private var isHovering = false
    @State private var isHoveringDisconnect = false

    var body: some View {
        let envColor = SemanticTokens.environmentColor(for: profile.environmentTag.tone)
        let endpoint = ConnectionFormHelper.formatProfileEndpoint(profile)

        HStack(spacing: SemanticTokens.spacingMD) {
            EngineIconBadge(engineKind: profile.engineKind, size: 30)

            VStack(alignment: .leading, spacing: 5) {
                titleLine(envColor: envColor)
                endpointLine(endpoint: endpoint)
            }
            .frame(maxWidth: .infinity, alignment: .leading)

            trailingActions
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 11)
        .background(cardBackground, in: RoundedRectangle(cornerRadius: 10))
        .overlay(
            RoundedRectangle(cornerRadius: 10)
                .strokeBorder(cardBorderColor, lineWidth: isSelected ? 1.25 : 0.75)
        )
        .contentShape(RoundedRectangle(cornerRadius: 10))
        .onTapGesture(perform: onTapCard)
        .onHover { hovering in
            isHovering = hovering
        }
    }

    private func titleLine(envColor: Color) -> some View {
        HStack(spacing: SemanticTokens.spacingSM) {
            probeStatusIndicator

            Text(verbatim: profile.name)
                .font(.system(size: 13.5, weight: .semibold))
                .foregroundStyle(SemanticTokens.primaryText)
                .lineLimit(1)

            environmentBadgePill(envColor: envColor)

            if profile.safetyProfile != .standard {
                HStack(spacing: 3) {
                    Image(systemName: profile.safetyProfile == .readOnlyGuard ? "lock.fill" : "shield.fill")
                        .font(.system(size: 9.5, weight: .semibold))
                    Text(profile.safetyProfile.rawValue)
                        .font(.system(size: 10.5, weight: .medium))
                }
                .foregroundStyle(
                    profile.safetyProfile == .protected
                        ? SemanticTokens.warningAccent
                        : SemanticTokens.secondaryText
                )
                .padding(.horizontal, 6)
                .padding(.vertical, 2)
                .background(SemanticTokens.neutralChipSurface, in: Capsule())
            }

            if isOpenInWorkspace {
                HStack(spacing: 4) {
                    Circle()
                        .fill(SemanticTokens.successAccent)
                        .frame(width: 6, height: 6)
                    Text("已打开")
                        .font(.system(size: 10.5, weight: .medium))
                        .foregroundStyle(SemanticTokens.successAccent)
                }
                .padding(.horizontal, 6)
                .padding(.vertical, 2)
                .background(SemanticTokens.semanticChipFill(.systemGreen), in: Capsule())
            } else if let probeStatus {
                probeBadgeIfNeeded(probeStatus)
            }
        }
    }

    private func environmentBadgePill(envColor: Color) -> some View {
        HStack(spacing: 4) {
            Image(systemName: profile.environmentTag.symbolName)
                .font(.system(size: 9.5, weight: .semibold))
            Text(profile.environmentTag.name)
                .font(.system(size: 11, weight: .medium))
        }
        .foregroundStyle(envColor)
        .padding(.horizontal, 6)
        .padding(.vertical, 2)
        .background(SemanticTokens.environmentTintFill(for: profile.environmentTag.tone), in: Capsule())
        .overlay(
            Capsule()
                .strokeBorder(
                    SemanticTokens.environmentTintBorder(for: profile.environmentTag.tone),
                    lineWidth: 0.5
                )
        )
    }

    private func endpointLine(endpoint: String) -> some View {
        HStack(spacing: SemanticTokens.spacingSM) {
            Text(verbatim: endpoint)
                .font(.system(size: 11.5, design: .monospaced))
                .foregroundStyle(SemanticTokens.secondaryText)
                .lineLimit(1)

            if let defaultDb = profile.defaultDatabase, !defaultDb.isEmpty {
                Text(verbatim: "· \(defaultDb)")
                    .font(.system(size: 11.5, design: .monospaced))
                    .foregroundStyle(SemanticTokens.secondaryText)
                    .lineLimit(1)
            }

            tlsSummaryBadge

            Text(verbatim: "r\(profile.configRevision)")
                .font(.system(size: 10.5, design: .monospaced))
                .foregroundStyle(SemanticTokens.tertiaryText)
        }
    }

    @ViewBuilder
    private var probeStatusIndicator: some View {
        switch probeStatus {
        case .testing:
            ProgressView()
                .controlSize(.mini)
                .frame(width: 10, height: 10)
                .help("正在校验连接连通性…")
        case let .succeeded(version):
            Circle()
                .fill(SemanticTokens.successAccent)
                .frame(width: 8, height: 8)
                .overlay(
                    Circle()
                        .strokeBorder(SemanticTokens.successAccent.opacity(0.35), lineWidth: 2)
                        .frame(width: 12, height: 12)
                )
                .help(version.map { "连通性校验通过（\($0)）" } ?? "连通性校验通过")
                .accessibilityLabel("连通性校验通过")
        case let .failed(kind, summary):
            let dotColor = (kind == .permission)
                ? SemanticTokens.warningAccent
                : SemanticTokens.dangerAccent
            Circle()
                .fill(dotColor)
                .frame(width: 8, height: 8)
                .overlay(
                    Circle()
                        .strokeBorder(dotColor.opacity(0.35), lineWidth: 2)
                        .frame(width: 12, height: 12)
                )
                .help("\(kind?.rawValue ?? "连接失败")：\(summary)")
                .accessibilityLabel(kind?.rawValue ?? "连通性校验失败")
        case nil:
            EmptyView()
        }
    }

    @ViewBuilder
    private func probeBadgeIfNeeded(_ status: ConnectionProbeStatus) -> some View {
        switch status {
        case let .succeeded(version):
            if let version {
                Text(verbatim: version)
                    .font(.system(size: 10.5, design: .monospaced))
                    .foregroundStyle(SemanticTokens.successAccent)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 1.5)
                    .background(SemanticTokens.semanticChipFill(.systemGreen), in: Capsule())
            }
        case let .failed(kind, summary):
            let nsColor: NSColor = (kind == .permission) ? .systemOrange : .systemRed
            let color = (kind == .permission) ? SemanticTokens.warningAccent : SemanticTokens.dangerAccent
            Text(kind?.rawValue ?? "校验失败")
                .font(.system(size: 10.5, weight: .medium))
                .foregroundStyle(color)
                .padding(.horizontal, 6)
                .padding(.vertical, 1.5)
                .background(SemanticTokens.semanticChipFill(nsColor), in: Capsule())
                .help(summary)
        case .testing:
            Text("校验中…")
                .font(.system(size: 10.5))
                .foregroundStyle(SemanticTokens.secondaryText)
        }
    }

    private var cardBackground: Color {
        if isSelected {
            return SemanticTokens.selectionTintFill
        }
        if isHovering {
            return SemanticTokens.elevatedCardHoverSurface
        }
        return SemanticTokens.elevatedCardSurface
    }

    private var cardBorderColor: Color {
        if isSelected {
            return SemanticTokens.selectionTintBorder
        }
        if isHovering {
            return SemanticTokens.borderDefault
        }
        return SemanticTokens.borderSubtle
    }
}

private extension ConnectionLauncherRow {
    var trailingActions: some View {
        HStack(spacing: 8) {
            if isOpenInWorkspace {
                Button(action: onDisconnect) {
                    Image(systemName: "xmark.circle")
                        .font(.system(size: 13, weight: .medium))
                        .foregroundStyle(
                            isHoveringDisconnect ? SemanticTokens.dangerAccent : SemanticTokens.secondaryText
                        )
                        .frame(width: 30, height: 28)
                        .background(
                            isHoveringDisconnect
                                ? SemanticTokens.footerActionTintFill(.systemRed)
                                : SemanticTokens.controlSurface,
                            in: RoundedRectangle(cornerRadius: 7)
                        )
                        .overlay(
                            RoundedRectangle(cornerRadius: 7)
                                .strokeBorder(
                                    isHoveringDisconnect
                                        ? SemanticTokens.footerActionTintBorder(.systemRed)
                                        : SemanticTokens.borderSubtle,
                                    lineWidth: 0.75
                                )
                        )
                }
                .buttonStyle(.plain)
                .onHover { isHoveringDisconnect = $0 }
                .help("断开并关闭工作窗口")
                .accessibilityLabel("断开并关闭工作窗口")
            }

            Button(action: onEdit) {
                Image(systemName: "pencil")
                    .font(.system(size: 13, weight: .medium))
                    .foregroundStyle(SemanticTokens.secondaryText)
                    .frame(width: 30, height: 28)
                    .background(SemanticTokens.controlSurface, in: RoundedRectangle(cornerRadius: 7))
                    .overlay(
                        RoundedRectangle(cornerRadius: 7)
                            .strokeBorder(SemanticTokens.borderSubtle, lineWidth: 0.75)
                    )
            }
            .buttonStyle(.plain)
            .help("编辑配置 (⌘E)")
            .accessibilityLabel("编辑配置")

            Button(action: onOpenWorkspace) {
                HStack(spacing: 4) {
                    Text(isOpenInWorkspace ? "切换" : "连接")
                        .font(.system(size: 12, weight: .medium))
                    Image(systemName: "arrow.up.right")
                        .font(.system(size: 10.5, weight: .semibold))
                }
                .foregroundStyle(
                    isSelected || isHovering ? SemanticTokens.onAccentForeground : SemanticTokens.primaryText
                )
                .padding(.horizontal, 11)
                .frame(height: 28)
                .background(
                    isSelected || isHovering ? SemanticTokens.interactiveAccent : SemanticTokens.controlSurface,
                    in: RoundedRectangle(cornerRadius: 7)
                )
                .overlay(
                    RoundedRectangle(cornerRadius: 7)
                        .strokeBorder(
                            isSelected || isHovering ? Color.clear : SemanticTokens.borderSubtle,
                            lineWidth: 0.75
                        )
                )
            }
            .buttonStyle(.plain)
            .help(isOpenInWorkspace ? "切换到已打开的工作窗口 (↵)" : "打开工作窗口 (↵)")
        }
        .opacity(isSelected || isHovering ? 1.0 : 0.88)
    }

    @ViewBuilder
    var tlsSummaryBadge: some View {
        if profile.endpoint.kind != .localFile {
            ConnectionChannelBadge(
                tlsPolicy: profile.tlsPolicy,
                sshPolicy: profile.sshPolicy,
                isLocalHost: profile.isLocalHost,
                compact: false,
                pillStyle: false
            )
        }
    }
}
