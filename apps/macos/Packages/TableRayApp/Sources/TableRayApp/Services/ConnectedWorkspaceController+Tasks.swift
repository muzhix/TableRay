import AppKit
import Foundation

/// Active export sheet context bound to a Table tab, SQL tab, Object Browser table, or Multi-Table scope.
public struct ActiveExportPresentation: Identifiable, Sendable, Equatable {
    public let id = UUID()
    public let tabId: String
    public let targetLabel: String
    public let engineKind: AppEngineKind
    public let isTableTab: Bool
    public let sourceIdentity: AppObjectIdentity?
    public let selectionColumns: [AppColumnMeta]
    public let selectionRows: [AppTypedRow]
    public let selectionUnloadedLocators: [AppUnloadedCellLocator]
    public let loadedColumns: [AppColumnMeta]
    public let loadedRows: [AppTypedRow]
    public let isLoadedTruncated: Bool
    public let fullBrowseSpec: AppBrowseSpec?
    public let fullConfirmedSql: String?
    public let databaseName: String
    public let schemaName: String?
    public let multiTables: [AppObjectIdentity]
    public let initialFormatIsSql: Bool
}

/// Task Center, readback verification probe, and active-tab export submission on `ConnectedWorkspaceController`.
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
        request: ExportSubmissionRequest
    ) {
        activeExportPresentation = nil
        guard let scope = buildExportScope(presentation: presentation, request: request) else {
            return
        }
        let spec = AppExportSpec(scope: scope, format: request.format, targetLabel: presentation.targetLabel)
        let needsCred = request.scopeChoice == .fullQuery
            || request.scopeChoice == .multiTable
            || (request.scopeChoice == .selection && !presentation.selectionUnloadedLocators.isEmpty)
        runExportTaskInBackground(spec: spec, destinationURL: request.destinationURL, needsCred: needsCred)
    }

    func openExportedSqlFileInTab(path: String) async {
        let url = URL(fileURLWithPath: path)
        guard FileManager.default.fileExists(atPath: path) else {
            statusMessage = "导出文件不存在或已被移动：\(url.lastPathComponent)"
            return
        }
        let maxEditableBytes: UInt64 = 10 * 1024 * 1024
        let fileSize = (try? FileManager.default.attributesOfItem(atPath: path)[.size] as? UInt64) ?? 0
        if fileSize > maxEditableBytes {
            statusMessage = "SQL 文件超过 10 MiB，请在 Finder 中使用专用编辑器查看。"
            NSWorkspace.shared.activateFileViewerSelecting([url])
            return
        }
        isTaskCenterPresented = false
        _ = await openSqlTabFromLocalFile(url: url)
    }

    internal func runExportTaskInBackground(
        spec: AppExportSpec,
        destinationURL: URL,
        needsCred: Bool
    ) {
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
                    let uncoveredHint = outcome.uncoveredSummary.isEmpty
                        ? ""
                        : "（含 \(outcome.uncoveredSummary.count) 项未覆盖结构说明）"
                    statusMessage = "已导出 \(outcome.rowsWritten) 行至 \(destinationURL.lastPathComponent)\(uncoveredHint)"
                }
            } catch {
                refreshTasksAndAttention()
                statusMessage = "导出失败：\(error.localizedDescription)"
            }
        }
    }

    internal func formatExportObjectLabel(_ identity: AppObjectIdentity) -> String {
        if let schema = identity.schema, !schema.isEmpty {
            return "\(identity.database).\(schema).\(identity.objectName)"
        }
        return "\(identity.database).\(identity.objectName)"
    }

    private func makeTableExportPresentation(state: TableTabDocumentState) -> ActiveExportPresentation {
        let rowIndices = resolvedExistingSelectedIndices(
            selectedSet: state.selectedRowIndexes,
            primaryIndex: state.selectedRowIndex,
            rowCount: state.rows.count
        )
        let selectedRows = rowIndices.map { state.rows[$0] }
        let locators = buildUnloadedLocators(state: state, selectedRows: selectedRows)
        let browseSpec = AppBrowseSpec(
            target: state.target,
            filters: state.filters,
            sorts: state.sorts,
            pageSize: state.pageSize,
            pageOffset: 0
        )
        return ActiveExportPresentation(
            tabId: "table:\(state.id)",
            targetLabel: formatExportObjectLabel(state.target),
            engineKind: profile.engineKind,
            isTableTab: true,
            sourceIdentity: state.target,
            selectionColumns: state.columns,
            selectionRows: selectedRows,
            selectionUnloadedLocators: locators,
            loadedColumns: state.columns,
            loadedRows: state.rows,
            isLoadedTruncated: state.hasNext,
            fullBrowseSpec: browseSpec,
            fullConfirmedSql: nil,
            databaseName: state.target.database,
            schemaName: state.target.schema,
            multiTables: [],
            initialFormatIsSql: false
        )
    }

    private func makeSqlExportPresentation(state: SqlTabDocumentState) -> ActiveExportPresentation {
        let activeSet = state.lastReport?.resultSets.first { $0.resultSetIndex == state.activeResultSetIndex }
            ?? state.lastReport?.resultSets.first
        let cols = activeSet?.columns ?? []
        let rows = activeSet?.rows ?? []
        let rowIndices = resolvedExistingSelectedIndices(
            selectedSet: state.selectedResultRowIndexes,
            primaryIndex: state.selectedResultRowIndex,
            rowCount: rows.count
        )
        let selectedRows = rowIndices.map { rows[$0] }
        let trimmedSql = state.sqlText.trimmingCharacters(in: .whitespacesAndNewlines)
        return ActiveExportPresentation(
            tabId: "sql:\(state.id.uuidString)",
            targetLabel: state.title,
            engineKind: profile.engineKind,
            isTableTab: false,
            sourceIdentity: nil,
            selectionColumns: cols,
            selectionRows: selectedRows,
            selectionUnloadedLocators: [],
            loadedColumns: cols,
            loadedRows: rows,
            isLoadedTruncated: activeSet?.truncated ?? false,
            fullBrowseSpec: nil,
            fullConfirmedSql: trimmedSql.isEmpty ? nil : state.sqlText,
            databaseName: state.databaseName,
            schemaName: state.searchPath,
            multiTables: [],
            initialFormatIsSql: false
        )
    }

    private func resolvedExistingSelectedIndices(
        selectedSet: Set<Int>,
        primaryIndex: Int?,
        rowCount: Int
    ) -> [Int] {
        let valid = selectedSet.filter { $0 >= 0 && $0 < rowCount }.sorted()
        if !valid.isEmpty { return valid }
        if let idx = primaryIndex, idx >= 0, idx < rowCount { return [idx] }
        return []
    }

    private func buildUnloadedLocators(
        state: TableTabDocumentState,
        selectedRows: [AppTypedRow]
    ) -> [AppUnloadedCellLocator] {
        guard !state.pkColumns.isEmpty else { return [] }
        let colByName = Dictionary(uniqueKeysWithValues: state.columns.map { ($0.name, Int($0.ordinal)) })
        var locators: [AppUnloadedCellLocator] = []
        for (outIdx, row) in selectedRows.enumerated() {
            var pkValues: [AppNamedTypedValue] = []
            for pkName in state.pkColumns {
                guard let ord = colByName[pkName], ord < row.values.count else {
                    pkValues = []
                    break
                }
                pkValues.append(AppNamedTypedValue(columnName: pkName, value: row.values[ord]))
            }
            guard !pkValues.isEmpty else { continue }
            let rowId = AppRowIdentity(target: state.target, pkValues: pkValues)
            for col in state.columns {
                let ord = Int(col.ordinal)
                guard ord < row.values.count else { continue }
                if case .unloaded = row.values[ord] {
                    locators.append(
                        AppUnloadedCellLocator(
                            rowIndex: UInt32(outIdx),
                            columnOrdinal: col.ordinal,
                            columnName: col.name,
                            rowIdentity: rowId
                        )
                    )
                }
            }
        }
        return locators
    }

    private func buildExportScope(
        presentation: ActiveExportPresentation,
        request: ExportSubmissionRequest
    ) -> AppExportScope? {
        switch request.scopeChoice {
        case .selection:
            return .selection(
                connectionId: profile.connectionId,
                configRevision: profile.configRevision,
                sourceIdentity: presentation.sourceIdentity,
                columns: presentation.selectionColumns,
                rows: presentation.selectionRows,
                unloadedLocators: presentation.selectionUnloadedLocators,
                selectedColumns: request.selectedColumns
            )
        case .loadedBuffer:
            return .loadedBuffer(
                sourceIdentity: presentation.sourceIdentity,
                columns: presentation.loadedColumns,
                rows: presentation.loadedRows,
                isTruncated: presentation.isLoadedTruncated,
                selectedColumns: request.selectedColumns
            )
        case .fullQuery:
            return buildFullQueryScope(presentation: presentation, request: request)
        case .multiTable:
            let items = request.selectedMultiTables.map { AppTableExportItem(target: $0) }
            guard !items.isEmpty else { return nil }
            return .multiTable(
                connectionId: profile.connectionId,
                configRevision: profile.configRevision,
                tables: items,
                consistentSnapshot: request.consistentSnapshot,
                continueOnTableError: request.continueOnTableError
            )
        }
    }

    private func buildFullQueryScope(
        presentation: ActiveExportPresentation,
        request: ExportSubmissionRequest
    ) -> AppExportScope? {
        if let browseSpec = presentation.fullBrowseSpec {
            return .fullTableBrowse(
                connectionId: profile.connectionId,
                configRevision: profile.configRevision,
                browseSpec: browseSpec,
                selectedColumns: request.selectedColumns,
                consistentSnapshot: request.consistentSnapshot
            )
        }
        if let sql = presentation.fullConfirmedSql {
            return .fullConfirmedQuery(
                connectionId: profile.connectionId,
                configRevision: profile.configRevision,
                database: presentation.databaseName,
                schema: presentation.schemaName,
                confirmedSql: sql,
                selectedColumns: request.selectedColumns
            )
        }
        return nil
    }
}
