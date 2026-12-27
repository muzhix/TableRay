import SwiftUI

/// SQL query tab combining `S6` TextKit 2 editor, multi-resultset pane, four-state transaction controls,
/// PG `InTransactionAborted` banner, and clickable `(line, col)` error jump (`T03`).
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
                sqlToolbar(state: state)
                transactionOrDisconnectBanner(state: state)
                Divider()
                VSplitView {
                    editorPane(state: state)
                        .frame(minHeight: 160)
                    resultPane(state: state)
                        .frame(minHeight: 180)
                }
            }
        }
    }

    private func sqlToolbar(state: SqlTabDocumentState) -> some View {
        HStack(spacing: SemanticTokens.spacingSM) {
            Label(contextSummary(state: state), systemImage: "cylinder")
                .font(.caption.monospaced())
                .foregroundStyle(SemanticTokens.secondaryText)

            Spacer()

            transactionControls(state: state)
            SqlLocalSaveButton {
                controller.saveSqlTabToLocalFile(tabId: tabId)
            }
            Button {
                Task { await controller.runSqlTab(tabId: tabId) }
            } label: {
                if state.isRunning {
                    ProgressView().controlSize(.small)
                } else {
                    Label(runButtonTitle, systemImage: runButtonSymbol)
                }
            }
            .buttonStyle(.borderedProminent)
            .tint(controller.profile.safetyProfile == .protected ? SemanticTokens.warningAccent : nil)
            .controlSize(.small)
            .disabled(state.isRunning || state.disconnectedTransactionLost)
        }
        .padding(.horizontal, SemanticTokens.spacingMD)
        .padding(.vertical, 6)
    }

    private var runButtonTitle: String {
        switch controller.profile.safetyProfile {
        case .standard: "运行 (⌘Return)"
        case .protected: "受保护运行 (⌘Return)"
        case .readOnlyGuard: "只读运行 (⌘Return)"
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
                    .controlSize(.small)
                }
                Button("回滚") {
                    Task { await controller.rollbackSqlTabTransaction(tabId: tabId) }
                }
                .controlSize(.small)
            }
        }
    }

    @ViewBuilder
    private func transactionOrDisconnectBanner(state: SqlTabDocumentState) -> some View {
        if state.transactionState == .inTransactionAborted {
            HStack(spacing: SemanticTokens.spacingSM) {
                Image(systemName: "exclamationmark.octagon.fill")
                    .foregroundStyle(SemanticTokens.dangerAccent)
                Text("当前查询会话事务已中止（需先回滚才能继续执行）")
                    .font(.caption.weight(.semibold))
                Spacer()
                Button("一键回滚事务") {
                    Task { await controller.rollbackSqlTabTransaction(tabId: tabId) }
                }
                .buttonStyle(.borderedProminent)
                .tint(SemanticTokens.dangerAccent)
                .controlSize(.small)
            }
            .padding(.horizontal, SemanticTokens.spacingMD)
            .padding(.vertical, 6)
            .background(SemanticTokens.controlBackground)
        } else if state.disconnectedTransactionLost {
            HStack(spacing: SemanticTokens.spacingSM) {
                Image(systemName: "bolt.slash.fill")
                    .foregroundStyle(SemanticTokens.dangerAccent)
                Text("原连接已断开（TransactionLost），服务端通常已回滚未提交事务，TableRay 绝不自动重连掩盖。")
                    .font(.caption)
                Spacer()
            }
            .padding(.horizontal, SemanticTokens.spacingMD)
            .padding(.vertical, 6)
            .background(SemanticTokens.controlBackground)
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
            onEscapeShortcut: {}
        )
    }

    @ViewBuilder
    private func resultPane(state: SqlTabDocumentState) -> some View {
        if let report = state.lastReport {
            VStack(spacing: 0) {
                resultTabStrip(state: state, report: report)
                Divider()
                if let errMsg = report.errorMessage {
                    errorBanner(report: report, message: errMsg)
                    Divider()
                }
                activeResultBody(state: state, report: report)
            }
        } else {
            VStack(spacing: SemanticTokens.spacingXS) {
                Text("按 ⌘Return 运行选区或光标所在当前语句")
                    .font(.callout)
                    .foregroundStyle(SemanticTokens.secondaryText)
                if let msg = state.statusMessage {
                    Text(msg)
                        .font(.caption)
                        .foregroundStyle(SemanticTokens.warningAccent)
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    private func resultTabStrip(
        state: SqlTabDocumentState,
        report: AppMultiResultExecutionReport
    ) -> some View {
        HStack(spacing: SemanticTokens.spacingSM) {
            ForEach(report.resultSets) { resultSet in
                Button {
                    controller.tabRegistry.updateSqlTab(id: tabId) {
                        $0.activeResultSetIndex = resultSet.resultSetIndex
                    }
                } label: {
                    Text("结果 \(resultSet.resultSetIndex + 1)（\(resultSet.rows.count) 行）")
                        .font(.caption)
                }
                .buttonStyle(.bordered)
                .controlSize(.small)
                .tint(state.activeResultSetIndex == resultSet.resultSetIndex ? .accentColor : nil)
            }
            Spacer()
            Text("耗时 \(report.durationMs) ms")
                .font(.caption.monospacedDigit())
                .foregroundStyle(SemanticTokens.secondaryText)
        }
        .padding(.horizontal, SemanticTokens.spacingMD)
        .padding(.vertical, 5)
    }

    private func errorBanner(report: AppMultiResultExecutionReport, message: String) -> some View {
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
                Button("定位第 \(line) 行第 \(col) 列") {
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
}

private extension SqlTabWorkspaceView {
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
                    Text("语句已执行完成（影响 \(activeSet.rowsAffected ?? 0) 行）")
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
                    selectedRowIndex: activeSet.rows.isEmpty ? nil : 0,
                    focusRestoreToken: 0,
                    onSelectCell: { _, _ in },
                    onSpacePressed: {},
                    onEscapePressed: {}
                )
            }
        } else {
            Text("无结果集返回")
                .font(.caption)
                .foregroundStyle(SemanticTokens.secondaryText)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    func contextSummary(state: SqlTabDocumentState) -> String {
        if let searchPath = state.searchPath, !searchPath.isEmpty {
            return "\(state.databaseName) · search_path=\(searchPath)"
        }
        return state.databaseName.isEmpty ? "默认会话" : state.databaseName
    }
}
