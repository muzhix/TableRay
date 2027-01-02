import SwiftUI

/// SQL query tab combining `S6` TextKit 2 editor with read-only line-number gutter,
/// unified bottom action/status bar, progressive collapsible multi-resultset pane (`⌘J`),
/// four-state transaction controls, and clickable `(line, col)` error jump (`T03`).
public struct SqlTabWorkspaceView: View {
    @Bindable public var controller: ConnectedWorkspaceController
    public let tabId: String

    @State var fontSizeOverride: CGFloat?
    @State var jumpCounter: UInt64 = 0
    @State var preferences = AppRuntime.shared.preferences

    var effectiveFontSize: CGFloat {
        fontSizeOverride ?? preferences.sqlDefaultFontSize
    }

    public init(controller: ConnectedWorkspaceController, tabId: String) {
        self.controller = controller
        self.tabId = tabId
    }

    private var state: SqlTabDocumentState? {
        guard let item = controller.tabRegistry.tabs.first(where: { $0.id == tabId }),
              case let .sql(sqlState) = item
        else { return nil }
        return sqlState
    }

    private func hasAnyResult(state: SqlTabDocumentState) -> Bool {
        state.lastReport != nil || state.lastScriptReport != nil
    }

    public var body: some View {
        if let state {
            VStack(spacing: 0) {
                tier3ReadOnlyFallbackBannerIfNeeded
                transactionOrDisconnectBanner(state: state)
                if state.isResultPaneExpanded, hasAnyResult(state: state) {
                    VSplitView {
                        editorSection(state: state)
                            .frame(minHeight: 160, maxHeight: .infinity)
                        combinedResultArea(state: state)
                            .frame(minHeight: 150, maxHeight: .infinity)
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                } else {
                    editorSection(state: state)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            }
            .background(hiddenResultToggleShortcut(state: state))
        }
    }

    private func hiddenResultToggleShortcut(state: SqlTabDocumentState) -> some View {
        Button("") {
            guard hasAnyResult(state: state) else { return }
            controller.tabRegistry.updateSqlTab(id: tabId) { $0.isResultPaneExpanded.toggle() }
        }
        .keyboardShortcut("j", modifiers: .command)
        .frame(width: 0, height: 0)
        .opacity(0)
        .accessibilityHidden(true)
    }

    private func editorSection(state: SqlTabDocumentState) -> some View {
        VStack(spacing: 0) {
            editorPane(state: state)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            Divider()
            editorBottomBar(state: state)
        }
    }

    private func editorBottomBar(state: SqlTabDocumentState) -> some View {
        let cursor = SqlCursorMetrics.position(in: state.sqlText, selectionUTF16: state.selectionUTF16Range)
        return HStack(spacing: SemanticTokens.spacingSM) {
            fontSizeMenu
            Text(verbatim: cursor.statusSummary)
                .font(.system(size: 11, design: .monospaced))
                .foregroundStyle(SemanticTokens.secondaryText)
            if state.lastReport == nil, let status = state.statusMessage, !status.isEmpty {
                Divider().frame(height: 12)
                Text(status).font(.caption).foregroundStyle(SemanticTokens.warningAccent).lineLimit(1)
            }
            Spacer()
            transactionControls(state: state)
            resultToggleButton(state: state)
            SqlFavoriteButton(controller: controller, tabId: tabId, state: state)
            SqlLocalSaveButton { controller.saveSqlTabToLocalFile(tabId: tabId) }
            runActionControls(state: state)
        }
        .padding(.horizontal, SemanticTokens.spacingSM)
        .frame(height: 30)
        .background(SemanticTokens.subtleSurface)
    }

    private var fontSizeMenu: some View {
        Menu {
            ForEach(AppPreferenceDefaults.allowedSqlFontSizes, id: \.self) { size in
                Button {
                    fontSizeOverride = size
                } label: {
                    HStack {
                        Text("字号 \(Int(size)) pt")
                        if effectiveFontSize == size {
                            Image(systemName: "checkmark")
                        }
                    }
                }
            }
            if fontSizeOverride != nil {
                Divider()
                Button("跟随默认设置（\(Int(preferences.sqlDefaultFontSize)) pt）") {
                    fontSizeOverride = nil
                }
            }
        } label: {
            Image(systemName: "slider.horizontal.3")
                .font(.system(size: 11))
                .foregroundStyle(SemanticTokens.secondaryText)
        }
        .menuStyle(.borderlessButton)
        .menuIndicator(.hidden)
        .frame(width: 20)
        .help("调整 SQL 编辑器字号")
    }

    @ViewBuilder
    private func resultToggleButton(state: SqlTabDocumentState) -> some View {
        if hasAnyResult(state: state) {
            Button {
                controller.tabRegistry.updateSqlTab(id: tabId) { $0.isResultPaneExpanded.toggle() }
            } label: {
                Image(
                    systemName: state.isResultPaneExpanded
                        ? "rectangle.bottomhalf.inset.filled"
                        : "rectangle.bottomhalf.filled"
                )
                .font(.system(size: 11.5))
            }
            .buttonStyle(.plain)
            .foregroundStyle(SemanticTokens.secondaryText)
            .help(state.isResultPaneExpanded ? "收起结果区 (⌘J)" : "展开结果区 (⌘J)")
        }
    }

    private func runActionControls(state: SqlTabDocumentState) -> some View {
        HStack(spacing: 2) {
            Button {
                Task { await controller.runSqlTab(tabId: tabId) }
            } label: {
                if state.isRunning {
                    ProgressView().controlSize(.mini)
                } else {
                    Label(runButtonTitle, systemImage: runButtonSymbol)
                }
            }
            .buttonStyle(.borderedProminent)
            .tint(controller.profile.safetyProfile == .protected ? SemanticTokens.warningAccent : nil)
            .controlSize(.small)
            .disabled(state.isRunning || state.disconnectedTransactionLost)

            Menu {
                Button("运行当前语句或选区 (⌘Return)") {
                    Task { await controller.runSqlTab(tabId: tabId) }
                }
                Button("运行整份脚本 · 三段报告 (⌘⇧Return)") {
                    Task { await controller.runSqlTabAsScript(tabId: tabId) }
                }
                Divider()
                Button("按多结果集运行全部语句") {
                    Task { await controller.runSqlTab(tabId: tabId, explicitScope: .allStatements) }
                }
            } label: {
                Image(systemName: "chevron.down")
                    .font(.system(size: 9.5, weight: .semibold))
                    .frame(width: 16, height: 20)
            }
            .menuStyle(.borderlessButton)
            .menuIndicator(.hidden)
            .disabled(state.isRunning || state.disconnectedTransactionLost)
            .help("更多运行范围与整份脚本模式")
        }
    }

    private var runButtonTitle: String {
        switch controller.profile.safetyProfile {
        case .standard: "运行 ⌘↵"
        case .protected: "受保护运行 ⌘↵"
        case .readOnlyGuard: "只读运行 ⌘↵"
        }
    }

    private var runButtonSymbol: String {
        switch controller.profile.safetyProfile {
        case .standard: "play.fill"
        case .protected: "shield.fill"
        case .readOnlyGuard: "lock.fill"
        }
    }

    @ViewBuilder
    private var tier3ReadOnlyFallbackBannerIfNeeded: some View {
        if controller.capabilityMatrix?.supportTier == .tier3ReadOnlyFallback {
            HStack(spacing: SemanticTokens.spacingSM) {
                Image(systemName: "eye.fill")
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundStyle(SemanticTokens.warningAccent)
                Text("只读兜底：图形写入已禁用，手写 SQL 需自行确认兼容性")
                    .font(.caption.weight(.medium))
                    .foregroundStyle(SemanticTokens.primaryText)
                Spacer()
            }
            .padding(.horizontal, SemanticTokens.spacingMD)
            .padding(.vertical, 5)
            .background(SemanticTokens.bannerWarningSurface)
            Rectangle()
                .fill(SemanticTokens.bannerWarningBorder)
                .frame(height: 0.75)
        }
    }

    private func editorPane(state: SqlTabDocumentState) -> some View {
        let binding = Binding<String>(
            get: { state.sqlText },
            set: { newText in
                controller.tabRegistry.updateSqlTab(id: tabId) { $0.sqlText = newText }
            }
        )
        return SqlEditorViewRepresentable(
            text: binding,
            tabId: tabId,
            dialect: controller.profile.engineKind,
            fontSize: effectiveFontSize,
            jumpTarget: state.jumpTarget,
            completionMetadataProvider: { controller.completionMetadata() },
            onSelectionChange: { range in
                controller.tabRegistry.updateSqlTab(id: tabId) { $0.selectionUTF16Range = range }
            },
            onRunShortcut: {
                Task { await controller.runSqlTab(tabId: tabId) }
            },
            onRunScriptShortcut: {
                Task { await controller.runSqlTabAsScript(tabId: tabId) }
            },
            onCancelShortcut: {},
            onEscapeShortcut: {
                if controller.isInspectorOpen {
                    controller.isInspectorOpen = false
                }
            }
        )
    }
}
