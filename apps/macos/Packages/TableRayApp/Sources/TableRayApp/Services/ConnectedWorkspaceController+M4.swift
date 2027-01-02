import Foundation

/// Presentation context for `CreateTableSheet` anchored to a database/schema node (`M4-08`).
public struct ActiveCreateTablePresentation: Identifiable, Sendable {
    public let id = UUID()
    public let database: String
    public let schema: String?

    public init(database: String, schema: String?) {
        self.database = database
        self.schema = schema
    }
}

/// Presentation context for `ImportWizardSheet` anchored to a specific table (`M4-08`).
public struct ActiveImportPresentation: Identifiable, Sendable {
    public let id = UUID()
    public let target: AppObjectIdentity
    public let targetColumns: [String]

    public init(target: AppObjectIdentity, targetColumns: [String]) {
        self.target = target
        self.targetColumns = targetColumns
    }
}

/// Live local metadata snapshot passed to `SqlCompletionEngine` with zero blocking I/O.
public struct SqlCompletionMetadata: Sendable, Equatable {
    public let schemas: [String]
    public let tables: [String]
    public let columnsByTable: [String: [String]]

    public init(schemas: [String], tables: [String], columnsByTable: [String: [String]]) {
        self.schemas = schemas
        self.tables = tables
        self.columnsByTable = columnsByTable
    }
}

/// M4 workspace wiring: CreateTable, CSV Import Wizard, ScriptRun, and local SQL completion metadata.
public extension ConnectedWorkspaceController {
    // MARK: - CreateTable (`M4-03` / `M4-08`)

    func openCreateTableSheet(database: String? = nil, schema: String? = nil) {
        let resolvedDb = database ?? activeDatabaseName ?? profile.defaultDatabase ?? ""
        guard !resolvedDb.isEmpty else {
            statusMessage = "请先在左侧选择目标数据库后再新建表。"
            return
        }
        let resolvedSchema: String? = if profile.engineKind.usesSchemaNamespace {
            schema ?? profile.engineKind.defaultSchemaName
        } else {
            nil
        }
        activeCreateTablePresentation = ActiveCreateTablePresentation(
            database: resolvedDb,
            schema: resolvedSchema
        )
    }

    func previewCreateTablePlan(draft: AppCreateTableDraft) -> Result<AppSingleTableDdlPlan, Error> {
        Result { try engine.previewCreateTablePlan(draft: draft) }
    }

    func applyCreateTable(
        draft: AppCreateTableDraft,
        protectedConfirmationText: String?
    ) async -> Result<Void, Error> {
        do {
            let plan = try engine.prepareCreateTablePlan(draft: draft)
            let approval = AppWriteApproval(
                expectedConfigRevision: profile.configRevision,
                protectedConfirmationText: protectedConfirmationText,
                acknowledgedDbVerifications: [],
                riskConfirmed: true
            )
            let outcome = try await engine.applySingleTableDdlPlan(
                planId: plan.planId,
                approval: approval,
                password: password,
                sshPassword: sshPassword
            )
            refreshTasksAndAttention()
            switch outcome {
            case let .succeeded(_, _, refreshedSnapshot):
                statusMessage = "已创建新表「\(refreshedSnapshot.identity.objectName)」并刷新对象树。"
                await loadLazyRootTree()
                let summary = AppObjectSummary(
                    identity: refreshedSnapshot.identity,
                    estimatedRows: 0,
                    comment: refreshedSnapshot.comment,
                    isAccessible: true
                )
                await openTable(summary)
                return .success(())
            case let .drifted(_, reason):
                return .failure(AppEngineError(category: .conflict, uiDetail: reason, nextAction: "请检查表名后重试。"))
            case let .failed(_, _, _, summary):
                return .failure(AppEngineError(category: .constraint, uiDetail: summary, nextAction: "请核对列定义后重试。"))
            case let .pendingVerification(_, verificationId, summary):
                refreshVerificationsAndMenuBar()
                statusMessage = "连接已断开，建表结果待核实（\(verificationId)）：\(summary)"
                return .failure(
                    AppEngineError(
                        category: .unknownCommit,
                        uiDetail: "连接已断开，建表结果待核实（\(verificationId)）。",
                        nextAction: "请先完成核验，绝不重复提交。"
                    )
                )
            }
        } catch {
            return .failure(error)
        }
    }

    // MARK: - CSV Import Wizard (`M4-04` / `M4-08`)

    func openImportWizardSheet(for target: AppObjectIdentity) async {
        let existingTabId = "table:\(target.id)"
        var columns: [String] = []
        if let item = tabRegistry.tabs.first(where: { $0.id == existingTabId }), case let .table(state) = item {
            if !state.columns.isEmpty {
                columns = state.columns.map(\.name)
            } else if let snap = state.schemaSnapshot {
                columns = snap.columns.map(\.name)
            }
        }
        if columns.isEmpty, let metaId = metadataSessionId ?? browseSessionId {
            if let keyInfo = try? await engine.describeTableKeys(sessionId: metaId, target: target) {
                columns = keyInfo.columns.map(\.name)
            } else if let snap = try? await engine.captureTableSchema(sessionId: metaId, target: target) {
                columns = snap.columns.map(\.name)
            }
        }
        guard !columns.isEmpty else {
            statusMessage = "无法读取目标表「\(target.objectName)」列元数据，请先刷新表结构。"
            return
        }
        activeImportPresentation = ActiveImportPresentation(target: target, targetColumns: columns)
    }

    func previewCsvImport(spec: AppImportSpec) async -> Result<AppImportPrecheckReport, Error> {
        guard let metaId = metadataSessionId ?? browseSessionId else {
            return .failure(
                AppEngineError(
                    category: .network,
                    uiDetail: "当前连接尚未建立元数据会话，无法预检 CSV。",
                    nextAction: "请等待连接就绪或重新打开工作窗口。"
                )
            )
        }
        do {
            let report = try await engine.previewCsvImport(sessionId: metaId, spec: spec)
            return .success(report)
        } catch {
            return .failure(error)
        }
    }

    func startCsvImport(
        spec: AppImportSpec,
        protectedConfirmationText: String?
    ) async -> Result<AppImportOutcome, Error> {
        let approval = AppWriteApproval(
            expectedConfigRevision: profile.configRevision,
            protectedConfirmationText: protectedConfirmationText,
            acknowledgedDbVerifications: [],
            riskConfirmed: true
        )
        do {
            let outcome = try await engine.startCsvImport(
                spec: spec,
                approval: approval,
                passwordOrToken: password,
                sshPassword: sshPassword
            )
            activeImportTaskId = nil
            refreshTasksAndAttention()
            refreshVerificationsAndMenuBar()
            let existingTabId = "table:\(spec.target.id)"
            if tabRegistry.tabs.contains(where: { $0.id == existingTabId }) {
                await reloadTableTab(id: existingTabId)
            }
            return .success(outcome)
        } catch {
            activeImportTaskId = nil
            refreshTasksAndAttention()
            return .failure(error)
        }
    }

    func cancelActiveImportTask() {
        refreshTasksAndAttention()
        if let runningImport = taskJobs.first(where: { $0.taskKind == .importData && $0.status == .running }) {
            _ = engine.cancelTask(taskId: runningImport.taskId)
            refreshTasksAndAttention()
        }
    }

    func exportImportRemainingCsv(
        taskId: String,
        outputPath: String
    ) -> Result<AppRemainingCsvExportOutcome, Error> {
        Result { try engine.exportImportRemainingCsv(taskId: taskId, outputPath: outputPath) }
    }

    // MARK: - ScriptRun (`M4-05` / `M4-09`)

    func runSqlTabAsScript(tabId: String) async {
        guard let item = tabRegistry.tabs.first(where: { $0.id == tabId }),
              case let .sql(state) = item,
              let sessionId = state.sessionId
        else { return }

        tabRegistry.updateSqlTab(id: tabId) { $0.isRunning = true }
        StatusBarController.shared.updateActivity(
            hasRunningWork: true,
            hasPendingVerification: !openVerifications.isEmpty
        )

        do {
            let report = try await engine.executeScriptRun(
                sessionId: sessionId,
                connectionId: profile.connectionId,
                engineKind: profile.engineKind,
                fullSql: state.sqlText,
                rowCap: 10000
            )
            tabRegistry.updateSqlTab(id: tabId) { tab in
                tab.isRunning = false
                tab.lastScriptReport = report
                tab.showingScriptReport = true
                tab.isResultPaneExpanded = true
                tab.transactionState = report.finalTransactionState
                tab.disconnectedTransactionLost = report.unknownAfterDisconnect
                tab.statusMessage = report.failed?.errorMessage
            }
            refreshTasksAndAttention()
            refreshVerificationsAndMenuBar()
            refreshQueryHistory()
            if report.failed == nil, !report.unknownAfterDisconnect, report.finalTransactionState == .autoCommit {
                await refreshOpenTableSchemasAfterSqlDdl(databaseName: state.databaseName, executedSql: state.sqlText)
            }
        } catch {
            tabRegistry.updateSqlTab(id: tabId) { tab in
                tab.isRunning = false
                tab.statusMessage = error.localizedDescription
            }
            refreshTasksAndAttention()
            refreshVerificationsAndMenuBar()
        }
    }

    func openVerificationProbeById(_ verificationId: String) {
        refreshVerificationsAndMenuBar()
        if let found = openVerifications.first(where: { $0.verificationId == verificationId }) {
            activeProbeVerification = found
            activeProbeResult = nil
            activeProbeError = nil
        }
    }

    // MARK: - Local SQL Completion Metadata (`M4-09`)

    func completionMetadata() -> SqlCompletionMetadata {
        var schemaSet = Set<String>()
        var tableSet = Set<String>()
        var columnsByTable: [String: [String]] = [:]

        for obj in loadedObjectsCatalog {
            if let schema = obj.identity.schema, !schema.isEmpty {
                schemaSet.insert(schema)
            }
            if obj.identity.objectType == .table || obj.identity.objectType == .view {
                tableSet.insert(obj.identity.objectName)
            }
        }

        for tab in tabRegistry.tabs {
            if case let .table(tableTab) = tab {
                let name = tableTab.target.objectName
                tableSet.insert(name)
                if let schema = tableTab.target.schema, !schema.isEmpty {
                    schemaSet.insert(schema)
                }
                let cols: [String] = if let snap = tableTab.schemaSnapshot, !snap.columns.isEmpty {
                    snap.columns.map(\.name)
                } else {
                    tableTab.columns.map(\.name)
                }
                if !cols.isEmpty {
                    columnsByTable[name] = cols
                }
            }
        }

        return SqlCompletionMetadata(
            schemas: Array(schemaSet).sorted(),
            tables: Array(tableSet).sorted(),
            columnsByTable: columnsByTable
        )
    }
}
