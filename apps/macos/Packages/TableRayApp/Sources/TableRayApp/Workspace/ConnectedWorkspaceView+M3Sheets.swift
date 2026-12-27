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
    }

    private func exportSheet(_ exportCtx: ActiveExportPresentation) -> some View {
        ExportSheetView(
            engine: controller.engine,
            targetLabel: exportCtx.targetLabel,
            selectionRowCount: exportCtx.selectionRows.count,
            loadedRowCount: exportCtx.loadedRows.count,
            isLoadedTruncated: exportCtx.isLoadedTruncated,
            fullQueryDisplaySql: exportCtx.fullConfirmedSql,
            supportsFullExport: exportCtx.fullBrowseSpec != nil || exportCtx.fullConfirmedSql != nil,
            onCancel: { controller.activeExportPresentation = nil },
            onStartExport: { scopeChoice, format, url in
                controller.startExportJob(
                    presentation: exportCtx,
                    scopeChoice: scopeChoice,
                    format: format,
                    destinationURL: url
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
            case .allowImmediateClose:
                EmptyView()
            }
        }
    }
}

extension View {
    func withM3WorkspaceSheets(controller: ConnectedWorkspaceController) -> some View {
        modifier(WorkspaceM3EditSheetsModifier(controller: controller))
            .modifier(WorkspaceM3TransferSheetsModifier(controller: controller))
    }
}
