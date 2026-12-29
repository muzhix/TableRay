import Foundation

/// Presentation wrapper for `TablePropertiesEditSheet` (identifiable by target identity).
public struct ActiveTablePropertiesPresentation: Identifiable, Sendable {
    public let id: String
    public var snapshot: AppTableSchemaSnapshot

    public init(snapshot: AppTableSchemaSnapshot) {
        id = snapshot.identity.id
        self.snapshot = snapshot
    }
}

/// Single-table schema snapshot loading, local `SchemaDraft` management, real-time DDL preview,
/// table-properties sheet actions, and whitelist DDL execution (`docs/schema-designer-design.md`).
public extension ConnectedWorkspaceController {
    func openTableInStructureMode(_ summary: AppObjectSummary) async {
        let (tabId, alreadyOpen) = tabRegistry.openOrFocusTable(summary.identity)
        tabRegistry.updateTableTab(id: tabId) { $0.subViewMode = .structure }
        if !alreadyOpen {
            await reloadTableTab(id: tabId)
        }
        await loadTableSchemaSnapshot(tabId: tabId)
    }

    func openTablePropertiesSheet(for target: AppObjectIdentity) async {
        tablePropertiesApplyError = nil
        let existingTabId = "table:\(target.id)"
        let openItem = tabRegistry.tabs.first { $0.id == existingTabId }
        if case let .table(state) = openItem, let snapshot = state.schemaSnapshot {
            activeTablePropertiesPresentation = ActiveTablePropertiesPresentation(snapshot: snapshot)
            return
        }
        guard let metaId = metadataSessionId ?? browseSessionId else {
            statusMessage = "当前连接尚未建立元数据会话，无法读取表属性。"
            return
        }
        do {
            let snap = try await engine.captureTableSchema(sessionId: metaId, target: target)
            if tabRegistry.tabs.contains(where: { $0.id == existingTabId }) {
                tabRegistry.updateTableTab(id: existingTabId) { $0.schemaSnapshot = snap }
            }
            activeTablePropertiesPresentation = ActiveTablePropertiesPresentation(snapshot: snap)
        } catch {
            statusMessage = "读取表「\(target.objectName)」属性失败：\(error.localizedDescription)"
        }
    }

    func previewTablePropertiesDdl(
        snapshot: AppTableSchemaSnapshot,
        alterTable: AppDraftAlterTable
    ) -> Result<AppSingleTableDdlPlan, Error> {
        var draft = TableSchemaDraftState()
        draft.alterTable = alterTable
        return Result {
            try engine.previewSingleTableDdlPlan(snapshot: snapshot, draft: draft)
        }
    }

    func applyTablePropertiesAlter(
        snapshot: AppTableSchemaSnapshot,
        alterTable: AppDraftAlterTable,
        protectedConfirmationText: String? = nil
    ) async {
        isApplyingTableProperties = true
        tablePropertiesApplyError = nil
        var draft = TableSchemaDraftState()
        draft.alterTable = alterTable
        do {
            let frozenPlan = try engine.prepareSingleTableDdlPlan(snapshot: snapshot, draft: draft)
            let approval = AppWriteApproval(
                expectedConfigRevision: profile.configRevision,
                protectedConfirmationText: protectedConfirmationText,
                acknowledgedDbVerifications: []
            )
            let outcome = try await engine.applySingleTableDdlPlan(
                planId: frozenPlan.planId,
                approval: approval,
                password: password
            )
            handleTablePropertiesOutcome(target: snapshot.identity, outcome: outcome)
        } catch {
            isApplyingTableProperties = false
            tablePropertiesApplyError = error.localizedDescription
        }
    }

    private func handleTablePropertiesOutcome(target: AppObjectIdentity, outcome: AppDdlApplyOutcome) {
        isApplyingTableProperties = false
        let existingTabId = "table:\(target.id)"
        switch outcome {
        case let .succeeded(_, _, refreshedSnapshot):
            activeTablePropertiesPresentation = nil
            tablePropertiesApplyError = nil
            if tabRegistry.tabs.contains(where: { $0.id == existingTabId }) {
                tabRegistry.updateTableTab(id: existingTabId) { $0.schemaSnapshot = refreshedSnapshot }
            }
            statusMessage = "表「\(target.objectName)」属性已更新并完成快照核验。"
            refreshTasksAndAttention()
        case let .drifted(latestSnapshot, reason):
            activeTablePropertiesPresentation = ActiveTablePropertiesPresentation(snapshot: latestSnapshot)
            if tabRegistry.tabs.contains(where: { $0.id == existingTabId }) {
                tabRegistry.updateTableTab(id: existingTabId) { $0.schemaSnapshot = latestSnapshot }
            }
            tablePropertiesApplyError = reason
        case let .failed(_, _, stepIdx, errorSummary):
            tablePropertiesApplyError = "第 \(stepIdx + 1) 步 DDL 执行失败：\(errorSummary)"
            refreshTasksAndAttention()
        case let .pendingVerification(_, verificationId, summary):
            activeTablePropertiesPresentation = nil
            statusMessage = "连接已断开，表属性变更待核实（\(verificationId)）：\(summary)"
            refreshVerificationsAndMenuBar()
            refreshTasksAndAttention()
        }
    }

    func openSqlScriptInNewTab(_ sql: String, target: AppObjectIdentity) async {
        await openNewSqlTab(database: target.database, schema: target.schema)
        if let activeId = tabRegistry.activeTabId {
            tabRegistry.updateSqlTab(id: activeId) { $0.sqlText = sql }
        }
    }

    func loadTableSchemaSnapshot(tabId: String, forceRefresh: Bool = false) async {
        guard let metaId = metadataSessionId ?? browseSessionId,
              let item = tabRegistry.tabs.first(where: { $0.id == tabId }),
              case let .table(state) = item
        else { return }

        if !forceRefresh, state.schemaSnapshot != nil {
            return
        }

        tabRegistry.updateTableTab(id: tabId) { tab in
            tab.isLoadingSchema = true
            tab.schemaLoadError = nil
        }

        do {
            let snap = try await engine.captureTableSchema(sessionId: metaId, target: state.target)
            tabRegistry.updateTableTab(id: tabId) { tab in
                tab.schemaSnapshot = snap
                tab.isLoadingSchema = false
                tab.schemaLoadError = nil
            }
            refreshDdlPreview(tabId: tabId)
        } catch {
            tabRegistry.updateTableTab(id: tabId) { tab in
                tab.isLoadingSchema = false
                tab.schemaLoadError = error.localizedDescription
            }
        }
    }

    func mutateSchemaDraft(tabId: String, _ mutate: (inout TableSchemaDraftState) -> Void) {
        tabRegistry.updateTableTab(id: tabId) { tab in
            tab.schemaUndoStack.append(tab.schemaDraft)
            if tab.schemaUndoStack.count > 50 {
                tab.schemaUndoStack.removeFirst()
            }
            mutate(&tab.schemaDraft)
        }
        refreshDdlPreview(tabId: tabId)
    }

    func undoSchemaDraft(tabId: String) {
        tabRegistry.updateTableTab(id: tabId) { tab in
            guard let prev = tab.schemaUndoStack.popLast() else { return }
            tab.schemaDraft = prev
            if !tab.schemaDraft.hasChanges {
                tab.ddlPreviewPlan = nil
                tab.ddlPreviewError = nil
                tab.isDdlPreviewDrawerOpen = false
            }
        }
        refreshDdlPreview(tabId: tabId)
    }

    func discardSchemaDraft(tabId: String) {
        tabRegistry.updateTableTab(id: tabId) { tab in
            tab.schemaDraft.clear()
            tab.schemaUndoStack.removeAll()
            tab.ddlPreviewPlan = nil
            tab.ddlPreviewError = nil
            tab.isDdlPreviewDrawerOpen = false
        }
    }

    func refreshDdlPreview(tabId: String) {
        guard let item = tabRegistry.tabs.first(where: { $0.id == tabId }),
              case let .table(state) = item,
              let snapshot = state.schemaSnapshot
        else { return }

        guard state.schemaDraft.hasChanges else {
            tabRegistry.updateTableTab(id: tabId) { tab in
                tab.ddlPreviewPlan = nil
                tab.ddlPreviewError = nil
            }
            return
        }

        do {
            let plan = try engine.previewSingleTableDdlPlan(snapshot: snapshot, draft: state.schemaDraft)
            tabRegistry.updateTableTab(id: tabId) { tab in
                tab.ddlPreviewPlan = plan
                tab.ddlPreviewError = nil
            }
        } catch {
            tabRegistry.updateTableTab(id: tabId) { tab in
                tab.ddlPreviewPlan = nil
                tab.ddlPreviewError = error.localizedDescription
            }
        }
    }

    /// Executes an approved 1.0 whitelist DDL plan with all 4 hard guardrails:
    /// 1. Data-draft mutex (refuses DDL while the same table has uncommitted `EditDraft`),
    /// 2. `SafetyProfile` & `Protected` confirmation text,
    /// 3. `VerificationItem` gates,
    /// 4. Engine-side `schema_digest` drift re-check & post-apply snapshot refresh.
    func applySingleTableDdl(
        tabId: String,
        protectedConfirmationText: String? = nil,
        acknowledgedDbVerifications: [String] = []
    ) async {
        guard let item = tabRegistry.tabs.first(where: { $0.id == tabId }),
              case let .table(state) = item,
              let snapshot = state.schemaSnapshot,
              state.schemaDraft.hasChanges
        else { return }

        if state.editDraft.hasChanges {
            tabRegistry.updateTableTab(id: tabId) { tab in
                tab.ddlApplyMessage = "当前表「数据」视图存在未提交的行编辑草稿，请先提交或放弃数据草稿后再执行结构变更。"
            }
            return
        }

        tabRegistry.updateTableTab(id: tabId) { tab in
            tab.isApplyingDdl = true
            tab.ddlApplyMessage = nil
        }

        do {
            let frozenPlan = try engine.prepareSingleTableDdlPlan(
                snapshot: snapshot,
                draft: state.schemaDraft
            )
            let approval = AppWriteApproval(
                expectedConfigRevision: profile.configRevision,
                protectedConfirmationText: protectedConfirmationText,
                acknowledgedDbVerifications: acknowledgedDbVerifications
            )
            let outcome = try await engine.applySingleTableDdlPlan(
                planId: frozenPlan.planId,
                approval: approval,
                password: password
            )
            handleDdlApplyOutcome(tabId: tabId, outcome: outcome)
        } catch {
            tabRegistry.updateTableTab(id: tabId) { tab in
                tab.isApplyingDdl = false
                tab.ddlApplyMessage = error.localizedDescription
            }
        }
    }

    private func handleDdlApplyOutcome(tabId: String, outcome: AppDdlApplyOutcome) {
        switch outcome {
        case let .succeeded(_, _, refreshedSnapshot):
            tabRegistry.updateTableTab(id: tabId) { tab in
                tab.isApplyingDdl = false
                tab.schemaSnapshot = refreshedSnapshot
                tab.schemaDraft.clear()
                tab.schemaUndoStack.removeAll()
                tab.ddlPreviewPlan = nil
                tab.ddlPreviewError = nil
                tab.isDdlPreviewDrawerOpen = false
                tab.ddlApplyMessage = nil
            }
            statusMessage = "结构变更已提交并完成快照核验。"
            refreshTasksAndAttention()
            Task { await reloadTableTab(id: tabId) }

        case let .drifted(latestSnapshot, reason):
            tabRegistry.updateTableTab(id: tabId) { tab in
                tab.isApplyingDdl = false
                tab.schemaSnapshot = latestSnapshot
                tab.ddlApplyMessage = reason
            }
            refreshDdlPreview(tabId: tabId)

        case let .failed(_, _, stepIdx, errorSummary):
            tabRegistry.updateTableTab(id: tabId) { tab in
                tab.isApplyingDdl = false
                tab.ddlApplyMessage = "第 \(stepIdx + 1) 步 DDL 执行失败：\(errorSummary)"
            }
            refreshTasksAndAttention()

        case let .pendingVerification(_, verificationId, summary):
            tabRegistry.updateTableTab(id: tabId) { tab in
                tab.isApplyingDdl = false
                tab.ddlApplyMessage = "连接已断开，DDL 提交结果待核实（\(verificationId)）：\(summary)"
            }
            refreshVerificationsAndMenuBar()
            refreshTasksAndAttention()
        }
    }
}
