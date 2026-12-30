import Foundation

/// Active export sheet context bound to either a Table tab or a SQL tab.
public struct ActiveExportPresentation: Identifiable, Sendable, Equatable {
    public let id = UUID()
    public let tabId: String
    public let targetLabel: String
    public let isTableTab: Bool
    public let selectionColumns: [AppColumnMeta]
    public let selectionRows: [AppTypedRow]
    public let loadedColumns: [AppColumnMeta]
    public let loadedRows: [AppTypedRow]
    public let isLoadedTruncated: Bool
    public let fullBrowseSpec: AppBrowseSpec?
    public let fullConfirmedSql: String?
    public let databaseName: String
    public let schemaName: String?
}

/// Task Center, readback verification probe, and CSV/JSON streaming export actions on `ConnectedWorkspaceController`.
public extension ConnectedWorkspaceController {
    func refreshTasksAndAttention() {
        taskJobs = (try? engine.listTaskJobs(limit: 100)) ?? []
        openVerifications = (try? engine.listOpenVerifications()) ?? []
        if let summary = try? engine.attentionSummary() {
            attentionSummary = summary
            let anyRunning = sqlTabs.contains { $0.isRunning } || summary.runningTaskCount > 0
            StatusBarController.shared.updateActivity(
                hasRunningWork: anyRunning,
                hasPendingVerification: summary.openVerificationCount > 0 || summary.failedAttentionCount > 0
            )
        }
    }

    func loadReceipts(for taskId: String) {
        if let list = try? engine.listTaskReceipts(taskId: taskId) {
            taskReceipts[taskId] = list
        }
    }

    func cancelBackgroundTask(taskId: String) {
        _ = engine.cancelTask(taskId: taskId)
        refreshTasksAndAttention()
    }

    func runVerificationProbe(verificationId: String) async {
        isProbingVerification = true
        activeProbeError = nil
        defer { isProbingVerification = false }
        do {
            activeProbeResult = try await engine.probeVerification(
                verificationId: verificationId,
                password: password,
                sshPassword: sshPassword
            )
        } catch {
            activeProbeError = error.localizedDescription
        }
    }

    func confirmVerificationReadback(verificationId: String, note: String) {
        do {
            _ = try engine.resolveVerificationByReadback(verificationId: verificationId, note: note)
            activeProbeVerification = nil
            activeProbeResult = nil
            refreshTasksAndAttention()
            statusMessage = "已完成只读核验并解除门控。"
        } catch {
            activeProbeError = error.localizedDescription
        }
    }

    func openExportSheetForActiveTab() {
        guard let active = activeTab else { return }
        switch active {
        case let .table(state):
            activeExportPresentation = makeTableExportPresentation(state: state)
        case let .sql(state):
            activeExportPresentation = makeSqlExportPresentation(state: state)
        }
    }

    func startExportJob(
        presentation: ActiveExportPresentation,
        scopeChoice: ExportScopeChoice,
        format: AppExportFormat,
        destinationURL: URL
    ) {
        activeExportPresentation = nil
        guard let scope = buildExportScope(presentation: presentation, scopeChoice: scopeChoice) else {
            return
        }
        let spec = AppExportSpec(scope: scope, format: format, targetLabel: presentation.targetLabel)
        let needsCred = scopeChoice == .fullQuery
        Task {
            do {
                let outcome = try await engine.startExport(
                    spec: spec,
                    targetPath: destinationURL.path,
                    password: needsCred ? password : nil,
                    sshPassword: needsCred ? sshPassword : nil
                )
                refreshTasksAndAttention()
                if outcome.cancelled {
                    statusMessage = "导出已取消，临时文件已安全清理。"
                } else {
                    statusMessage = "已导出 \(outcome.rowsWritten) 行至 \(destinationURL.lastPathComponent)"
                }
            } catch {
                refreshTasksAndAttention()
                statusMessage = "导出失败：\(error.localizedDescription)"
            }
        }
    }

    private func makeTableExportPresentation(state: TableTabDocumentState) -> ActiveExportPresentation {
        var selectedRows: [AppTypedRow] = []
        if let idx = state.selectedRowIndex, idx >= 0, idx < state.rows.count {
            selectedRows = [state.rows[idx]]
        }
        let browseSpec = AppBrowseSpec(
            target: state.target,
            filters: state.filters,
            sorts: state.sorts,
            pageSize: state.pageSize,
            pageOffset: 0
        )
        return ActiveExportPresentation(
            tabId: "table:\(state.id)",
            targetLabel: "\(state.target.database).\(state.target.objectName)",
            isTableTab: true,
            selectionColumns: state.columns,
            selectionRows: selectedRows,
            loadedColumns: state.columns,
            loadedRows: state.rows,
            isLoadedTruncated: state.hasNext,
            fullBrowseSpec: browseSpec,
            fullConfirmedSql: nil,
            databaseName: state.target.database,
            schemaName: state.target.schema
        )
    }

    private func makeSqlExportPresentation(state: SqlTabDocumentState) -> ActiveExportPresentation {
        let activeSet = state.lastReport?.resultSets.first { $0.resultSetIndex == state.activeResultSetIndex }
            ?? state.lastReport?.resultSets.first
        let cols = activeSet?.columns ?? []
        let rows = activeSet?.rows ?? []
        var selectedRows: [AppTypedRow] = []
        if let idx = state.selectedResultRowIndex, idx >= 0, idx < rows.count {
            selectedRows = [rows[idx]]
        }
        let trimmedSql = state.sqlText.trimmingCharacters(in: .whitespacesAndNewlines)
        return ActiveExportPresentation(
            tabId: "sql:\(state.id.uuidString)",
            targetLabel: state.title,
            isTableTab: false,
            selectionColumns: cols,
            selectionRows: selectedRows,
            loadedColumns: cols,
            loadedRows: rows,
            isLoadedTruncated: activeSet?.truncated ?? false,
            fullBrowseSpec: nil,
            fullConfirmedSql: trimmedSql.isEmpty ? nil : state.sqlText,
            databaseName: state.databaseName,
            schemaName: state.searchPath
        )
    }

    private func buildExportScope(
        presentation: ActiveExportPresentation,
        scopeChoice: ExportScopeChoice
    ) -> AppExportScope? {
        switch scopeChoice {
        case .selection:
            return .selection(
                columns: presentation.selectionColumns,
                rows: presentation.selectionRows,
                unloadedLocators: []
            )
        case .loadedBuffer:
            return .loadedBuffer(
                columns: presentation.loadedColumns,
                rows: presentation.loadedRows,
                isTruncated: presentation.isLoadedTruncated
            )
        case .fullQuery:
            if let browseSpec = presentation.fullBrowseSpec {
                return .fullTableBrowse(
                    connectionId: profile.connectionId,
                    configRevision: profile.configRevision,
                    browseSpec: browseSpec
                )
            }
            if let sql = presentation.fullConfirmedSql {
                return .fullConfirmedQuery(
                    connectionId: profile.connectionId,
                    configRevision: profile.configRevision,
                    database: presentation.databaseName,
                    schema: presentation.schemaName,
                    confirmedSql: sql
                )
            }
            return nil
        }
    }
}
