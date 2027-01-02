import SwiftUI

/// Attaches M3 edit/review/conflict and export/task/verification sheets plus close-protection alerts
/// to `ConnectedWorkspaceView` while keeping each SwiftUI view file concise under SwiftLint strict rules.
struct WorkspaceM3EditSheetsModifier: ViewModifier {
    @Bindable var controller: ConnectedWorkspaceController

    func body(content: Content) -> some View {
        content
            .sheet(item: $controller.activeCellEdit) { target in
                CellEditSheet(
                    columnInfo: target.columnInfo,
                    isInsertRow: target.insertedRowKey != nil,
                    initialValue: target.initialValue,
                    onCancel: { controller.activeCellEdit = nil },
                    onSave: { controller.applyCellDraftEdit(target, newValue: $0) }
                )
            }
            .sheet(item: pastePreviewBinding) { analysis in
                PastePreviewSheet(
                    analysis: analysis,
                    onCancel: { controller.pendingPastePreview = nil },
                    onConfirm: {
                        if let pending = controller.pendingPastePreview {
                            controller.applyPasteAnalysis(tabId: pending.tabId, analysis: pending.analysis)
                        }
                    }
                )
            }
            .sheet(item: reviewPlanBinding) { plan in
                EditReviewSheet(
                    profile: controller.profile,
                    plan: plan,
                    blockingObjectVerification: blockingObjectVerification(for: plan.target),
                    openDatabaseVerifications: openDatabaseVerifications(for: plan.target),
                    isApplying: controller.isApplyingRowPlan,
                    errorMessage: controller.activeReviewError,
                    onCancel: { controller.activeReviewPlan = nil },
                    onOpenVerificationProbe: { openProbe($0) },
                    onCommit: { approval in
                        guard let tabId = controller.activeReviewPlan?.tabId else { return }
                        Task { await controller.commitPreparedPlan(tabId: tabId, plan: plan, approval: approval) }
                    }
                )
            }
            .sheet(item: $controller.activeConflictPresentation) { conflict in
                ConflictResolutionSheet(
                    tableName: conflict.tableName,
                    conflicts: conflict.conflicts,
                    onReturnToEdit: { controller.activeConflictPresentation = nil },
                    onDiscardAndRefresh: {
                        let tabId = conflict.tabId
                        controller.activeConflictPresentation = nil
                        controller.tabRegistry.updateTableTab(id: tabId) { $0.editDraft.clearAll() }
                        Task { await controller.reloadTableTab(id: tabId) }
                    }
                )
            }
    }

    private func openProbe(_ item: AppVerificationItem) {
        controller.activeReviewPlan = nil
        controller.activeProbeVerification = item
        controller.activeProbeResult = nil
        controller.activeProbeError = nil
    }

    private var pastePreviewBinding: Binding<PastePreviewAnalysis?> {
        Binding(
            get: { controller.pendingPastePreview?.analysis },
            set: { if $0 == nil { controller.pendingPastePreview = nil } }
        )
    }

    private var reviewPlanBinding: Binding<AppRowChangePlan?> {
        Binding(
            get: { controller.activeReviewPlan?.plan },
            set: { if $0 == nil { controller.activeReviewPlan = nil } }
        )
    }

    private func blockingObjectVerification(for target: AppObjectIdentity) -> AppVerificationItem? {
        controller.openVerifications.first { item in
            if case let .object(blocked) = item.scope {
                return blocked.connectionId == target.connectionId
                    && blocked.database == target.database
                    && blocked.schema == target.schema
                    && blocked.objectName == target.objectName
            }
            return false
        }
    }

    private func openDatabaseVerifications(for target: AppObjectIdentity) -> [AppVerificationItem] {
        controller.openVerifications.filter { item in
            if case let .database(connId, database) = item.scope {
                return connId == target.connectionId && database == target.database
            }
            return false
        }
    }
}

struct WorkspaceM3TransferSheetsModifier: ViewModifier {
    @Bindable var controller: ConnectedWorkspaceController

    func body(content: Content) -> some View {
        content
            .sheet(item: $controller.activeExportPresentation) { exportSheet($0) }
            .sheet(isPresented: $controller.isTaskCenterPresented) { taskCenterSheet }
            .sheet(item: $controller.activeProbeVerification) { probeSheet($0) }
            .sheet(item: $controller.activeTablePropertiesPresentation) { tablePropertiesSheet($0) }
    }

    private func tablePropertiesSheet(_ presentation: ActiveTablePropertiesPresentation) -> some View {
        TablePropertiesEditSheet(
            snapshot: presentation.snapshot,
            profile: controller.profile,
            capabilityMatrix: controller.capabilityMatrix,
            isApplying: controller.isApplyingTableProperties,
            applyError: controller.tablePropertiesApplyError,
            onPreviewPlan: { alterTable in
                controller.previewTablePropertiesDdl(snapshot: presentation.snapshot, alterTable: alterTable)
            },
            onApply: { alterTable, confirmText, riskConfirmed in
                Task {
                    await controller.applyTablePropertiesAlter(
                        snapshot: presentation.snapshot,
                        alterTable: alterTable,
                        protectedConfirmationText: confirmText,
                        riskConfirmed: riskConfirmed
                    )
                }
            },
            onClose: {
                controller.activeTablePropertiesPresentation = nil
                controller.tablePropertiesApplyError = nil
            }
        )
    }

    private func exportSheet(_ exportCtx: ActiveExportPresentation) -> some View {
        ExportSheetView(
            engine: controller.engine,
            targetLabel: exportCtx.targetLabel,
            engineKind: exportCtx.engineKind,
            environmentTag: controller.profile.environmentTag,
            safetyProfile: controller.profile.safetyProfile,
            availableColumns: exportCtx.loadedColumns,
            selectionRowCount: exportCtx.selectionRows.count,
            unloadedCellCount: exportCtx.selectionUnloadedLocators.count,
            loadedRowCount: exportCtx.loadedRows.count,
            isLoadedTruncated: exportCtx.isLoadedTruncated,
            fullQueryDisplaySql: exportCtx.fullConfirmedSql,
            supportsFullExport: exportCtx.fullBrowseSpec != nil || exportCtx.fullConfirmedSql != nil,
            multiTables: exportCtx.multiTables,
            initialFormatIsSql: exportCtx.initialFormatIsSql,
            onCancel: { controller.activeExportPresentation = nil },
            onStartExport: { request in
                controller.startExportJob(
                    presentation: exportCtx,
                    request: request
                )
            }
        )
    }

    private var taskCenterSheet: some View {
        TaskCenterView(
            openVerifications: controller.openVerifications,
            tasks: controller.taskJobs,
            receiptsByTaskId: controller.taskReceipts,
            onRefresh: { controller.refreshTasksAndAttention() },
            onInspectVerification: { item in
                controller.isTaskCenterPresented = false
                controller.activeProbeVerification = item
                controller.activeProbeResult = nil
                controller.activeProbeError = nil
            },
            onCancelTask: { controller.cancelBackgroundTask(taskId: $0) },
            onLoadReceipts: { controller.loadReceipts(for: $0) },
            onOpenSqlFile: { path in
                Task { await controller.openExportedSqlFileInTab(path: path) }
            },
            onClose: { controller.isTaskCenterPresented = false }
        )
    }

    private func probeSheet(_ item: AppVerificationItem) -> some View {
        VerificationProbeSheet(
            item: item,
            probeResult: controller.activeProbeResult,
            isProbing: controller.isProbingVerification,
            probeError: controller.activeProbeError,
            onRunProbe: { Task { await controller.runVerificationProbe(verificationId: item.verificationId) } },
            onConfirmReadbackClear: {
                controller.confirmVerificationReadback(verificationId: item.verificationId, note: $0)
            },
            onManualClear: { reason in
                controller.clearVerificationManually(verificationId: item.verificationId, reason: reason)
                controller.activeProbeVerification = nil
            },
            onCancel: { controller.activeProbeVerification = nil }
        )
    }
}

extension ConnectedWorkspaceView {
    @ViewBuilder
    var activeRightInspector: some View {
        if case let .table(state) = controller.activeTab, state.subViewMode != .data {
            let tabId = "table:\(state.id)"
            let selection = selectedSchemaColumns(in: state)
            TableSchemaInspectorView(
                snapshot: state.schemaSnapshot,
                draft: state.schemaDraft,
                canEdit: controller.capabilityMatrix?.singleTableDdl.allowsDdlDraft
                    ?? (controller.profile.safetyProfile != .readOnlyGuard),
                selectedColumn: selection.existing,
                selectedAddedColumn: selection.added,
                selectedIndex: selectedSchemaIndex(in: state),
                onMutateDraft: { controller.mutateSchemaDraft(tabId: tabId, $0) },
                onEditTableProperties: {
                    Task { await controller.openTablePropertiesSheet(for: state.target) }
                },
                onClose: { controller.isInspectorOpen = false }
            )
        } else {
            ConnectedRowInspectorView(controller: controller)
        }
    }

    private func selectedSchemaColumns(
        in state: TableTabDocumentState
    ) -> (existing: AppColumnSchemaSpec?, added: AppDraftAddColumn?) {
        guard state.subViewMode == .structure,
              let snapshot = state.schemaSnapshot,
              let row = state.selectedStructureRowIndex,
              row >= 0
        else { return (nil, nil) }
        let query = state.structureFilterText.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let visible = snapshot.columns.filter { col in
            if query.isEmpty { return true }
            let alter = state.schemaDraft.alterColumns.first { $0.originalName == col.name }
            return (alter?.newName ?? col.name).lowercased().contains(query)
                || (alter?.dataType ?? col.dataType).lowercased().contains(query)
                || (alter?.comment ?? col.comment ?? "").lowercased().contains(query)
        }
        if row < visible.count {
            return (visible[row], nil)
        }
        let addedIdx = row - visible.count
        if addedIdx >= 0, addedIdx < state.schemaDraft.addColumns.count {
            return (nil, state.schemaDraft.addColumns[addedIdx])
        }
        return (nil, nil)
    }

    private func selectedSchemaIndex(in state: TableTabDocumentState) -> AppIndexSchemaSpec? {
        guard state.subViewMode == .indexes,
              let snapshot = state.schemaSnapshot,
              let row = state.selectedIndexRowIndex
        else { return nil }
        let query = state.indexFilterText.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let visible = snapshot.indexes.filter { idx in
            if query.isEmpty { return true }
            return idx.name.lowercased().contains(query)
                || idx.keyParts.contains { ($0.columnName ?? $0.expression ?? "").lowercased().contains(query) }
        }
        guard row >= 0, row < visible.count else { return nil }
        return visible[row]
    }

    var closeAlertBinding: Binding<Bool> {
        Binding(
            get: { controller.pendingCloseDecision != nil },
            set: { if !$0 { controller.pendingCloseDecision = nil } }
        )
    }

    var closeAlertTitle: String {
        switch controller.pendingCloseDecision?.decision {
        case .requireTransactionRollback: "当前查询会话存在未提交事务"
        case .requireUnsavedSqlDecision: "本地 SQL 文件有未保存修改"
        case .requireEditDraftDecision: "当前表存在未提交本地暂存修改"
        case .requireSchemaDraftDecision: "当前表存在未提交的结构设计草稿"
        default: "确认关闭"
        }
    }

    var closeAlertMessage: String {
        switch controller.pendingCloseDecision?.decision {
        case let .requireTransactionRollback(title, txState):
            "标签「\(title)」处于「\(txState.rawValue)」状态。为确保安全，TableRay 绝不在关闭时静默提交。"
        case let .requireUnsavedSqlDecision(title):
            "标签「\(title)」包含未保存到磁盘的本地 SQL 文本。"
        case let .requireEditDraftDecision(title, count):
            "表「\(title)」有 \(count) 行本地暂存修改尚未提交。TableRay 绝不静默丢弃或静默提交。"
        case let .requireSchemaDraftDecision(title, summary):
            "表「\(title)」存在未提交的结构草稿（\(summary)）。TableRay 绝不静默丢弃或静默执行 DDL。"
        default:
            ""
        }
    }

    @ViewBuilder
    var closeAlertActions: some View {
        if let pending = controller.pendingCloseDecision, let tabId = pending.tabId {
            switch pending.decision {
            case .requireTransactionRollback:
                Button("回滚并关闭", role: .destructive) {
                    Task { await controller.closeSqlTabImmediately(id: tabId, rollbackFirst: true) }
                }
                Button("取消关闭", role: .cancel) { controller.pendingCloseDecision = nil }
            case .requireUnsavedSqlDecision:
                Button("保存为文件") {
                    controller.saveSqlTabToLocalFile(tabId: tabId)
                    Task { await controller.closeSqlTabImmediately(id: tabId, rollbackFirst: false) }
                }
                Button("不保存关闭", role: .destructive) {
                    Task { await controller.closeSqlTabImmediately(id: tabId, rollbackFirst: false) }
                }
                Button("取消", role: .cancel) { controller.pendingCloseDecision = nil }
            case .requireEditDraftDecision:
                Button("返回审查") {
                    controller.pendingCloseDecision = nil
                    Task { await controller.prepareEditReview(tabId: tabId) }
                }
                Button("放弃本地暂存并关闭", role: .destructive) {
                    controller.tabRegistry.removeTab(id: tabId)
                    controller.pendingCloseDecision = nil
                }
                Button("取消", role: .cancel) { controller.pendingCloseDecision = nil }
            case .requireSchemaDraftDecision:
                Button("返回审查") {
                    controller.pendingCloseDecision = nil
                    controller.tabRegistry.selectTab(id: tabId)
                    controller.tabRegistry.updateTableTab(id: tabId) { tab in
                        if tab.subViewMode == .data {
                            tab.subViewMode = .structure
                        }
                        tab.isDdlPreviewPopoverOpen = true
                    }
                    controller.refreshDdlPreview(tabId: tabId)
                }
                Button("放弃结构草稿并关闭", role: .destructive) {
                    controller.tabRegistry.removeTab(id: tabId)
                    controller.pendingCloseDecision = nil
                }
                Button("取消", role: .cancel) { controller.pendingCloseDecision = nil }
            case .allowImmediateClose:
                EmptyView()
            }
        }
    }

    var schemaRefreshAlertBinding: Binding<Bool> {
        Binding(
            get: { controller.pendingSchemaRefreshTabId != nil },
            set: { if !$0 { controller.pendingSchemaRefreshTabId = nil } }
        )
    }

    var schemaRefreshAlertMessage: String {
        guard let tabId = controller.pendingSchemaRefreshTabId,
              let item = controller.tabRegistry.tabs.first(where: { $0.id == tabId }),
              case let .table(state) = item
        else { return "" }
        return "\(state.schemaDraft.summaryText)。刷新结构快照将放弃这些本地结构草稿，不会写入数据库。"
    }

    @ViewBuilder
    var schemaRefreshAlertActions: some View {
        Button("保留当前草稿", role: .cancel) {
            controller.pendingSchemaRefreshTabId = nil
        }
        Button("放弃草稿并刷新", role: .destructive) {
            guard let tabId = controller.pendingSchemaRefreshTabId else { return }
            controller.pendingSchemaRefreshTabId = nil
            controller.discardSchemaDraft(tabId: tabId)
            Task { await controller.loadTableSchemaSnapshot(tabId: tabId, forceRefresh: true) }
        }
    }
}

extension View {
    func withM3WorkspaceSheets(controller: ConnectedWorkspaceController) -> some View {
        modifier(WorkspaceM3EditSheetsModifier(controller: controller))
            .modifier(WorkspaceM3TransferSheetsModifier(controller: controller))
            .modifier(WorkspaceM4SheetsModifier(controller: controller))
    }
}
