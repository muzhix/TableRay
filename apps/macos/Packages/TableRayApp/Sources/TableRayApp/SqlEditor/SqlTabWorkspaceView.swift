import SwiftUI

/// SQL query tab combining `S6` TextKit 2 editor with read-only line-number gutter,
/// unified bottom action/status bar, progressive collapsible multi-resultset pane (`⌘J`),
/// four-state transaction controls, and clickable `(line, col)` error jump (`T03`).
public struct SqlTabWorkspaceView: View {
    @Bindable public var controller: ConnectedWorkspaceController
    public let tabId: String

    @State private var fontSize: CGFloat = 13
    @State private var jumpCounter: UInt64 = 0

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

    public var body: some View {
        if let state {
            VStack(spacing: 0) {
                transactionOrDisconnectBanner(state: state)
                if state.isResultPaneExpanded, let report = state.lastReport {
                    VSplitView {
                        editorSection(state: state)
                            .frame(minHeight: 160, maxHeight: .infinity)
                        resultPane(state: state, report: report)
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
            guard state.lastReport != nil else { return }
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
            ForEach([11, 12, 13, 14, 16], id: \.self) { size in
                Button("字号 \(String(size)) pt") { fontSize = CGFloat(size) }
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
        if state.lastReport != nil {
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
                Button("运行全部语句") {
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
            .help("更多运行范围选项")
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
    private func transactionControls(state: SqlTabDocumentState) -> some View {
        if state.transactionState.isActiveOrAborted {
            HStack(spacing: SemanticTokens.spacingXS) {
                Circle()
                    .fill(
                        state.transactionState == .inTransactionAborted
                            ? SemanticTokens.dangerAccent
                            : SemanticTokens.warningAccent
                    )
                    .frame(width: 6, height: 6)
                Text(state.transactionState.rawValue)
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(
                        state.transactionState == .inTransactionAborted
                            ? SemanticTokens.dangerAccent
                            : SemanticTokens.warningAccent
                    )
                if state.transactionState == .inTransaction {
                    Button("提交") {
                        Task { await controller.commitSqlTabTransaction(tabId: tabId) }
                    }
                    .controlSize(.mini)
                }
                Button("回滚") {
                    Task { await controller.rollbackSqlTabTransaction(tabId: tabId) }
                }
                .controlSize(.mini)
            }
            .padding(.horizontal, 6)
            .padding(.vertical, 2)
            .background(SemanticTokens.controlBackground, in: Capsule())
        }
    }

    @ViewBuilder
    private func transactionOrDisconnectBanner(state: SqlTabDocumentState) -> some View {
        if state.transactionState == .inTransactionAborted {
            HStack(spacing: SemanticTokens.spacingSM) {
                Image(systemName: "exclamationmark.octagon.fill").foregroundStyle(SemanticTokens.dangerAccent)
                Text("当前查询会话事务已中止（需先回滚才能继续执行）").font(.caption.weight(.semibold))
                Spacer()
                Button("一键回滚事务") { Task { await controller.rollbackSqlTabTransaction(tabId: tabId) } }
                    .buttonStyle(.borderedProminent)
                    .tint(SemanticTokens.dangerAccent)
                    .controlSize(.small)
            }
            .padding(.horizontal, SemanticTokens.spacingMD)
            .padding(.vertical, 6)
            .background(SemanticTokens.controlBackground)
            Divider()
        } else if state.disconnectedTransactionLost {
            HStack(spacing: SemanticTokens.spacingSM) {
                Image(systemName: "bolt.slash.fill").foregroundStyle(SemanticTokens.dangerAccent)
                Text("原连接已断开（TransactionLost），服务端通常已回滚未提交事务，TableRay 绝不自动重连掩盖。").font(.caption)
                Spacer()
            }
            .padding(.horizontal, SemanticTokens.spacingMD)
            .padding(.vertical, 6)
            .background(SemanticTokens.controlBackground)
            Divider()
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
            dialect: controller.profile.dialect,
            fontSize: fontSize,
            jumpTarget: state.jumpTarget,
            onSelectionChange: { range in
                controller.tabRegistry.updateSqlTab(id: tabId) { $0.selectionUTF16Range = range }
            },
            onRunShortcut: {
                Task { await controller.runSqlTab(tabId: tabId) }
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

private extension SqlTabWorkspaceView {
    func resultPane(
        state: SqlTabDocumentState,
        report: AppMultiResultExecutionReport
    ) -> some View {
        VStack(spacing: 0) {
            resultTabStrip(state: state, report: report)
            Divider()
            if let errMsg = report.errorMessage {
                errorBanner(report: report, message: errMsg)
                Divider()
            }
            activeResultBody(state: state, report: report)
        }
    }

    func resultTabStrip(
        state: SqlTabDocumentState,
        report: AppMultiResultExecutionReport
    ) -> some View {
        HStack(spacing: 6) {
            ForEach(report.resultSets) { resultSet in
                let isSelected = state.activeResultSetIndex == resultSet.resultSetIndex
                Button {
                    controller.tabRegistry.updateSqlTab(id: tabId) {
                        $0.activeResultSetIndex = resultSet.resultSetIndex
                        $0.selectedResultRowIndex = resultSet.rows.isEmpty ? nil : 0
                    }
                } label: {
                    Text("结果 \(String(resultSet.resultSetIndex + 1))（\(String(resultSet.rows.count)) 行）")
                        .font(.system(size: 11.5, weight: isSelected ? .semibold : .regular))
                        .padding(.horizontal, 8)
                        .frame(height: 20)
                        .foregroundStyle(isSelected ? Color.white : SemanticTokens.secondaryText)
                        .background(
                            isSelected ? SemanticTokens.environmentDev : SemanticTokens.controlBackground,
                            in: RoundedRectangle(cornerRadius: 4)
                        )
                }
                .buttonStyle(.plain)
            }
            Spacer()
            Text(verbatim: "耗时 \(String(report.durationMs)) ms")
                .font(SemanticTokens.footerMetricFont)
                .foregroundStyle(SemanticTokens.secondaryText)
            Button {
                controller.tabRegistry.updateSqlTab(id: tabId) { $0.isResultPaneExpanded = false }
            } label: {
                Image(systemName: "chevron.down")
                    .font(.system(size: 10.5, weight: .semibold))
                    .foregroundStyle(SemanticTokens.secondaryText)
                    .frame(width: 20, height: 20)
            }
            .buttonStyle(.plain)
            .help("收起结果区 (⌘J)")
        }
        .padding(.horizontal, SemanticTokens.spacingSM)
        .frame(height: 28)
        .background(SemanticTokens.subtleSurface)
    }

    func errorBanner(report: AppMultiResultExecutionReport, message: String) -> some View {
        HStack(spacing: SemanticTokens.spacingSM) {
            Image(systemName: "xmark.circle.fill")
                .foregroundStyle(SemanticTokens.dangerAccent)
            VStack(alignment: .leading, spacing: 2) {
                Text(message)
                    .font(.caption.weight(.medium))
                if let action = report.errorNextAction {
                    Text(action)
                        .font(.caption2)
                        .foregroundStyle(SemanticTokens.secondaryText)
                }
            }
            Spacer()
            if let line = report.failedLine, let col = report.failedColumn {
                Button("定位第 \(String(line)) 行第 \(String(col)) 列") {
                    jumpCounter &+= 1
                    let target = SqlJumpTarget(line: Int(line), column: Int(col), token: jumpCounter)
                    controller.tabRegistry.updateSqlTab(id: tabId) { $0.jumpTarget = target }
                }
                .controlSize(.small)
            }
        }
        .padding(.horizontal, SemanticTokens.spacingMD)
        .padding(.vertical, 6)
        .background(SemanticTokens.controlBackground)
    }

    @ViewBuilder
    func activeResultBody(
        state: SqlTabDocumentState,
        report: AppMultiResultExecutionReport
    ) -> some View {
        let activeSet = report.resultSets.first { $0.resultSetIndex == state.activeResultSetIndex }
            ?? report.resultSets.first
        if let activeSet {
            if activeSet.columns.isEmpty {
                VStack(spacing: SemanticTokens.spacingXS) {
                    Text("语句已执行完成（影响 \(String(activeSet.rowsAffected ?? 0)) 行）")
                        .font(.callout)
                    ForEach(activeSet.warnings) { warning in
                        Text("[\(warning.level)] \(warning.message)")
                            .font(.caption)
                            .foregroundStyle(SemanticTokens.warningAccent)
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                GridTableViewRepresentable(
                    columns: activeSet.columns,
                    rows: activeSet.rows,
                    selectedRowIndex: state.selectedResultRowIndex,
                    selectedColumnIndex: state.selectedResultColumnIndex,
                    focusRestoreToken: 0,
                    showRowNumbers: true,
                    onSelectCell: { row, col in
                        controller.tabRegistry.updateSqlTab(id: tabId) {
                            $0.selectedResultRowIndex = row
                            $0.selectedResultColumnIndex = col
                        }
                    },
                    onSpacePressed: { controller.isInspectorOpen.toggle() },
                    onEscapePressed: { controller.isInspectorOpen = false }
                )
            }
        } else {
            Text("无结果集返回")
                .font(.caption)
                .foregroundStyle(SemanticTokens.secondaryText)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }
}
