import SwiftUI

/// Left navigation sidebar for `ConnectionCenterView`: unified soft surface, scope filters,
/// custom groups, and compact icon-only offline quick tools bar at the bottom.
struct ConnectionCenterSidebarView: View {
    let profiles: [AppConnectionProfile]
    let recentProfileCount: Int
    let groupNames: [String]
    @Binding var selectedScope: ConnectionHubFilter
    let onOpenSettings: () -> Void
    let onImportProfiles: () -> Void
    let onExportProfiles: () -> Void

    @State private var hoveredToolHelp: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            brandHeader

            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    sidebarSection(title: "视图") {
                        scopeButton(
                            title: "全部连接",
                            symbol: "tray.full",
                            count: profiles.count,
                            scope: .all
                        )
                        scopeButton(
                            title: "最近使用",
                            symbol: "clock",
                            count: recentProfileCount,
                            scope: .recent
                        )
                    }

                    sidebarSection(title: "分组") {
                        ForEach(groupNames, id: \.self) { group in
                            let count = profiles.filter {
                                ConnectionFormHelper.normalizedGroupName(for: $0) == group
                            }.count
                            scopeButton(
                                title: group,
                                symbol: "folder",
                                count: count,
                                scope: .group(group)
                            )
                        }
                    }
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 8)
            }

            Divider()
                .opacity(0.6)

            bottomIconBar
        }
        .frame(maxHeight: .infinity)
        .background(SemanticTokens.subtleSurface)
    }

    private var brandHeader: some View {
        HStack(spacing: 8) {
            TableRayArtworkView(size: 18)
            Text("TableRay")
                .font(.system(size: 13.5, weight: .semibold))
                .foregroundStyle(SemanticTokens.primaryText)
            Spacer()
        }
        .padding(.horizontal, 14)
        .padding(.top, 10)
        .padding(.bottom, 8)
    }

    private func sidebarSection(
        title: String,
        @ViewBuilder content: () -> some View
    ) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(title)
                .font(.system(size: 11, weight: .semibold))
                .foregroundStyle(SemanticTokens.tertiaryText)
                .padding(.horizontal, 8)
                .padding(.bottom, 3)
            content()
        }
    }

    private func scopeButton(
        title: String,
        symbol: String,
        count: Int,
        scope: ConnectionHubFilter
    ) -> some View {
        let isSelected = selectedScope == scope
        return Button {
            selectedScope = scope
        } label: {
            HStack(spacing: 7) {
                Image(systemName: symbol)
                    .font(.system(size: 12, weight: isSelected ? .semibold : .regular))
                    .foregroundStyle(isSelected ? Color.accentColor : SemanticTokens.secondaryText)
                    .frame(width: 16)
                Text(verbatim: title)
                    .font(.system(size: 12.5, weight: isSelected ? .medium : .regular))
                    .foregroundStyle(SemanticTokens.primaryText)
                    .lineLimit(1)
                Spacer()
                Text(verbatim: "\(count)")
                    .font(.system(size: 11).monospacedDigit())
                    .foregroundStyle(isSelected ? Color.accentColor : SemanticTokens.tertiaryText)
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 6)
            .background(
                isSelected ? SemanticTokens.selectionTintFill : Color.clear,
                in: RoundedRectangle(cornerRadius: 7)
            )
            .contentShape(RoundedRectangle(cornerRadius: 7))
        }
        .buttonStyle(.plain)
    }

    private var bottomIconBar: some View {
        HStack(spacing: 4) {
            iconOnlyToolButton(symbol: "gearshape", help: "设置… (⌘,)", action: onOpenSettings)
            Divider()
                .frame(height: 14)
                .opacity(0.6)
                .padding(.horizontal, 2)
            iconOnlyToolButton(symbol: "square.and.arrow.down", help: "导入无密码连接清单", action: onImportProfiles)
            iconOnlyToolButton(symbol: "square.and.arrow.up", help: "导出无密码连接清单", action: onExportProfiles)
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 10)
        .frame(height: 44)
        .overlay(alignment: .topLeading) {
            if let hoveredToolHelp {
                Text(hoveredToolHelp)
                    .font(.system(size: 11, weight: .medium))
                    .foregroundStyle(SemanticTokens.primaryText)
                    .lineLimit(1)
                    .fixedSize()
                    .padding(.horizontal, 8)
                    .padding(.vertical, 4)
                    .background(SemanticTokens.floatingOverlaySurface, in: RoundedRectangle(cornerRadius: 6))
                    .overlay(
                        RoundedRectangle(cornerRadius: 6)
                            .strokeBorder(SemanticTokens.borderDefault, lineWidth: 0.75)
                    )
                    .shadow(color: SemanticTokens.floatingShadowColor, radius: 5, y: 2)
                    .padding(.leading, 10)
                    .offset(y: -30)
                    .allowsHitTesting(false)
                    .transition(.opacity)
            }
        }
        .animation(AppMotion.animation(.easeOut(duration: 0.12)), value: hoveredToolHelp)
    }

    private func iconOnlyToolButton(symbol: String, help: String, action: @escaping () -> Void) -> some View {
        SidebarIconHoverButton(
            symbol: symbol,
            helpText: help,
            onHoverChanged: { isHovering in
                if isHovering {
                    hoveredToolHelp = help
                } else if hoveredToolHelp == help {
                    hoveredToolHelp = nil
                }
            },
            action: action
        )
    }
}

private struct SidebarIconHoverButton: View {
    let symbol: String
    let helpText: String
    let onHoverChanged: (Bool) -> Void
    let action: () -> Void

    @State private var isHovering = false

    var body: some View {
        Button(action: action) {
            Image(systemName: symbol)
                .font(.system(size: 13.5, weight: .regular))
                .foregroundStyle(isHovering ? SemanticTokens.primaryText : SemanticTokens.secondaryText)
                .frame(width: 30, height: 28)
                .background(
                    isHovering ? SemanticTokens.primaryText.opacity(0.08) : Color.clear,
                    in: RoundedRectangle(cornerRadius: 6)
                )
                .contentShape(RoundedRectangle(cornerRadius: 6))
        }
        .buttonStyle(.plain)
        .accessibilityLabel(helpText)
        .onHover { hovering in
            isHovering = hovering
            onHoverChanged(hovering)
        }
    }
}

/// Focused bottom summary & action bar for the selected connection profile in `ConnectionCenterView`.
struct ConnectionCenterFooterBar: View {
    let selectedProfile: AppConnectionProfile?
    let isSelectedOpen: Bool
    let isTesting: Bool
    let feedback: ConnectionFeedbackBanner?
    let onTest: () -> Void
    let onEdit: () -> Void
    let onDisconnect: () -> Void
    let onOpenWorkspace: () -> Void

    var body: some View {
        HStack(spacing: SemanticTokens.spacingSM) {
            statusCluster
                .frame(maxWidth: .infinity, alignment: .leading)

            Button(action: onTest) {
                if isTesting {
                    HStack(spacing: 5) {
                        ProgressView().controlSize(.small)
                        Text("测试中…")
                    }
                } else {
                    Text("测试连接")
                }
            }
            .controlSize(.regular)
            .disabled(selectedProfile == nil || isTesting)

            Button("编辑配置…", action: onEdit)
                .controlSize(.regular)
                .disabled(selectedProfile == nil)

            if isSelectedOpen {
                Button("断开连接", action: onDisconnect)
                    .controlSize(.regular)
                    .disabled(selectedProfile == nil)
            }

            Button(isSelectedOpen ? "切换到工作窗口" : "打开工作窗口", action: onOpenWorkspace)
                .buttonStyle(.borderedProminent)
                .controlSize(.regular)
                .disabled(selectedProfile == nil)
        }
        .padding(.horizontal, 16)
        .frame(height: 44)
        .background(SemanticTokens.windowBackground)
    }

    @ViewBuilder
    private var statusCluster: some View {
        if let feedback {
            HStack(spacing: 6) {
                feedbackIndicator(for: feedback.tone)
                Text(feedback.message)
                    .font(.system(size: 12))
                    .foregroundStyle(feedbackTextColor(for: feedback.tone))
                    .lineLimit(1)
                    .truncationMode(.tail)
            }
        } else if let selectedProfile {
            HStack(spacing: 6) {
                Image(systemName: selectedProfile.environmentTag.symbolName)
                    .font(.system(size: 10))
                    .foregroundStyle(SemanticTokens.environmentColor(for: selectedProfile.environmentTag.tone))
                Text(verbatim: summaryText(for: selectedProfile))
                    .font(.system(size: 12))
                    .foregroundStyle(SemanticTokens.secondaryText)
                    .lineLimit(1)
                    .truncationMode(.tail)
            }
        } else {
            Text("单击选中连接，双击或按回车打开工作窗口 · ⌘E 编辑")
                .font(.system(size: 12))
                .foregroundStyle(SemanticTokens.tertiaryText)
                .lineLimit(1)
        }
    }

    @ViewBuilder
    private func feedbackIndicator(for tone: ConnectionFeedbackTone) -> some View {
        switch tone {
        case .testing:
            ProgressView()
                .controlSize(.mini)
                .frame(width: 10, height: 10)
        case .success:
            Circle()
                .fill(SemanticTokens.successAccent)
                .frame(width: 8, height: 8)
        case .warning:
            Circle()
                .fill(SemanticTokens.warningAccent)
                .frame(width: 8, height: 8)
        case .error:
            Circle()
                .fill(SemanticTokens.dangerAccent)
                .frame(width: 8, height: 8)
        case .neutral:
            EmptyView()
        }
    }

    private func feedbackTextColor(for tone: ConnectionFeedbackTone) -> Color {
        switch tone {
        case .error:
            SemanticTokens.dangerAccent
        case .warning:
            SemanticTokens.warningAccent
        case .success, .testing, .neutral:
            SemanticTokens.secondaryText
        }
    }

    private func summaryText(for profile: AppConnectionProfile) -> String {
        let dbSummary = (profile.defaultDatabase?.isEmpty == false)
            ? "默认库 \(profile.defaultDatabase ?? "")"
            : "默认库未指定"
        return "\(profile.name) · \(profile.environmentTag.name) · \(profile.safetyProfile.rawValue) · \(dbSummary)"
    }
}
